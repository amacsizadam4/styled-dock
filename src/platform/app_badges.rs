//! Notification Center snapshots and app-reported unread counts.
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use windows::UI::Notifications::{
    Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
    NotificationKinds,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_BADGES_CHANGED: u32 = WM_APP + 36;

#[derive(Clone, Copy, Default)]
pub struct Badge {
    pub pending: bool,
    pub unread: u32,
}

#[derive(Clone, Default, PartialEq)]
pub struct Badges {
    pending: HashSet<String>,
    unread: HashMap<String, u32>,
}

impl Badges {
    pub fn get(&self, key: &str) -> Badge {
        Badge {
            pending: self.pending.contains(key),
            unread: self.unread.get(key).copied().unwrap_or(0),
        }
    }
}

pub struct Monitor {
    latest: Arc<Mutex<Arc<Badges>>>,
    _stop: mpsc::Sender<()>,
}

impl Monitor {
    pub fn start(hwnd: HWND, counts: Option<PathBuf>) -> Self {
        let latest = Arc::new(Mutex::new(Arc::new(Badges::default())));
        let shared = Arc::clone(&latest);
        let (stop, stopped) = mpsc::channel();
        let dock = hwnd.0 as isize;
        let _ = std::thread::Builder::new()
            .name("Styled Dock badges".into())
            .spawn(move || {
                let initialized = unsafe { RoInitialize(RO_INIT_MULTITHREADED).is_ok() };
                let mut current = Badges::default();
                loop {
                    let mut next = current.clone();
                    if initialized && let Some(pending) = pending_apps() {
                        next.pending = pending;
                    }
                    if let Some(counts) = counts.as_deref().and_then(read_unread) {
                        next.unread = counts;
                    }
                    if next != current {
                        current = next;
                        *shared.lock().unwrap() = Arc::new(current.clone());
                        let _ = unsafe {
                            PostMessageW(
                                Some(HWND(dock as *mut _)),
                                WM_BADGES_CHANGED,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                    }
                    if stopped.recv_timeout(Duration::from_secs(2))
                        != Err(mpsc::RecvTimeoutError::Timeout)
                    {
                        break;
                    }
                }
                if initialized {
                    unsafe { RoUninitialize() };
                }
            });
        Self {
            latest,
            _stop: stop,
        }
    }

    pub fn snapshot(&self) -> Arc<Badges> {
        Arc::clone(&self.latest.lock().unwrap())
    }
}

fn allowed(listener: &UserNotificationListener) -> bool {
    listener.GetAccessStatus().ok() == Some(UserNotificationListenerAccessStatus::Allowed)
}

fn pending_apps() -> Option<HashSet<String>> {
    // There is no package/event registration in the portable executable.
    // Reconcile the whole list so a dismissal clears only the last toast for an app.
    let Ok(listener) = UserNotificationListener::Current() else {
        return Some(HashSet::new());
    };
    if !allowed(&listener) {
        return Some(HashSet::new());
    }
    let notifications = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .ok()?
        .join()
        .ok()?;
    if !allowed(&listener) {
        return Some(HashSet::new());
    }
    Some(
        notifications
            .into_iter()
            .filter_map(|notification| {
                let id = notification.AppInfo().ok()?.AppUserModelId().ok()?;
                (!id.is_empty()).then(|| app_key(&id.to_string_lossy()))
            })
            .collect(),
    )
}

pub fn request_access() -> bool {
    // A system consent prompt must be requested from the UI thread.
    let Ok(listener) = UserNotificationListener::Current() else {
        return false;
    };
    if listener.GetAccessStatus().ok() != Some(UserNotificationListenerAccessStatus::Unspecified) {
        return false;
    }
    let Ok(request) = listener.RequestAccessAsync() else {
        return false;
    };
    std::thread::Builder::new()
        .name("Styled Dock notification consent".into())
        .spawn(move || {
            let _ = request.join();
        })
        .is_ok()
}

fn app_key(id: &str) -> String {
    crate::watcher::key(&format!("shell:AppsFolder\\{id}"))
}

fn read_unread(path: &Path) -> Option<HashMap<String, u32>> {
    const MAX_BYTES: u64 = 64 * 1024;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Some(HashMap::new()),
        Err(_) => return None,
    };
    let mut text = String::new();
    file.take(MAX_BYTES + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_BYTES).then_some(())?;
    parse_unread(text.trim_start_matches('\u{feff}'))
}

fn parse_unread(text: &str) -> Option<HashMap<String, u32>> {
    let values: HashMap<String, u32> = toml::from_str(text).ok()?;
    let mut counts = HashMap::with_capacity(values.len());
    for (target, count) in values {
        let key = crate::watcher::key(&target);
        if !key.starts_with("shell:appsfolder\\") && !Path::new(&key).is_absolute() {
            return None;
        }
        if counts.insert(key, count).is_some() {
            return None;
        }
    }
    counts.retain(|_, count| *count > 0);
    Some(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_and_unread_update_and_clear_independently() {
        let app = app_key("Browser.Chat.Profile2");
        let other = app_key("Browser.Chat.Profile1");
        let mut badges = Badges {
            pending: HashSet::from([app.clone()]),
            unread: parse_unread(r"'shell:AppsFolder\BROWSER.Chat.Profile2' = 42").unwrap(),
        };
        assert!(badges.get(&app).pending);
        assert_eq!(badges.get(&app).unread, 42);
        assert!(!badges.get(&other).pending);
        assert_eq!(badges.get(&other).unread, 0);
        badges.pending.clear();
        assert!(!badges.get(&app).pending);
        assert_eq!(badges.get(&app).unread, 42);
        badges.unread = parse_unread(r"'shell:AppsFolder\Browser.Chat.Profile2' = 9").unwrap();
        assert_eq!(badges.get(&app).unread, 9);
        badges.pending.insert(app.clone());
        badges.unread = parse_unread(r"'shell:AppsFolder\Browser.Chat.Profile2' = 0").unwrap();
        assert_eq!(badges.get(&app).unread, 0);
        assert!(badges.get(&app).pending);
    }

    #[test]
    fn unread_snapshot_uses_full_identity_and_rejects_invalid_values() {
        let text = r"'C:\Apps\Mail.exe' = 8";
        let counts = parse_unread(text).unwrap();
        assert_eq!(counts.get(r"c:\apps\mail.exe"), Some(&8));
        assert!(!counts.contains_key(r"c:\other\mail.exe"));
        assert!(parse_unread("Mail = 8").is_none());
        assert!(parse_unread(&text.replace("8", "-1")).is_none());
        assert!(parse_unread(&format!("{text}\n{}", text.to_lowercase())).is_none());
        assert!(parse_unread("").unwrap().is_empty());
    }
}
