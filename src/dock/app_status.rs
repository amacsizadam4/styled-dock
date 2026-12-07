//! Versioned messages from cooperating desktop apps. Native Explorer taskbar
//! setters do not expose these values for readback by another application.
use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_STYLE, GetAncestor, GetWindowLongPtrW, GetWindowThreadProcessId, WS_CHILD,
};

const MESSAGE_TAG: usize = 0x5344_5031; // SDP1
const PACKET_BYTES: usize = 24;
const MAX_WINDOWS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    Indeterminate,
    Normal(u8),
    Paused(u8),
    Error(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub progress: Option<Progress>,
    pub overlay: Option<char>,
}

#[derive(Clone, Copy)]
struct WindowStatus {
    process: u32,
    thread: u32,
    sequence: u64,
    status: Status,
}

#[derive(Default)]
struct Reports {
    windows: HashMap<isize, WindowStatus>,
    sequence: u64,
}

thread_local! {
    static REPORTS: RefCell<Reports> = RefCell::default();
}

fn decode(bytes: &[u8; PACKET_BYTES]) -> Option<Status> {
    let overlay = match bytes[1] {
        0 => None,
        byte if byte.is_ascii_alphanumeric() => Some(char::from(byte)),
        _ => return None,
    };
    if bytes[2..8] != [0; 6] {
        return None;
    }
    let completed = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let total = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let percent =
        || (total != 0).then(|| (u128::from(completed.min(total)) * 100 / u128::from(total)) as u8);
    let progress = match bytes[0] {
        0 => None,
        1 => Some(Progress::Indeterminate),
        2 if total != 0 && completed >= total => None,
        2 => Some(Progress::Normal(percent()?)),
        3 => Some(Progress::Paused(percent()?)),
        4 => Some(Progress::Error(percent()?)),
        _ => return None,
    };
    Some(Status { progress, overlay })
}

/// Called only with the parameters of a synchronously delivered WM_COPYDATA.
/// Windows keeps the copied message storage valid until this callback returns.
pub(super) unsafe fn receive(sender: WPARAM, data: LPARAM) -> Option<bool> {
    let packet = unsafe { (data.0 as *const COPYDATASTRUCT).as_ref()? };
    if packet.dwData != MESSAGE_TAG {
        return None;
    }
    if packet.cbData as usize != PACKET_BYTES || packet.lpData.is_null() {
        return None;
    }
    let bytes = unsafe { &*packet.lpData.cast::<[u8; PACKET_BYTES]>() };
    let Some(status) = decode(bytes) else {
        return None;
    };
    let hwnd = HWND(sender.0 as _);
    if hwnd.is_invalid()
        || unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd
        || unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32 & WS_CHILD.0 != 0
    {
        return None;
    }
    let (process, thread) = owner(hwnd);
    if thread == 0 {
        return None;
    }
    REPORTS.with_borrow_mut(|reports| {
        let key = hwnd.0 as isize;
        if status == Status::default() {
            return Some(reports.windows.remove(&key).is_some());
        }
        if reports.windows.get(&key).is_some_and(|previous| {
            (previous.process, previous.thread) == (process, thread) && previous.status == status
        }) {
            return Some(false);
        }
        if reports.windows.len() >= MAX_WINDOWS && !reports.windows.contains_key(&key) {
            reports
                .windows
                .retain(|&key, report| live(HWND(key as _), report));
            if reports.windows.len() >= MAX_WINDOWS {
                return None;
            }
        }
        reports.sequence += 1;
        reports.windows.insert(
            key,
            WindowStatus {
                process,
                thread,
                sequence: reports.sequence,
                status,
            },
        );
        Some(true)
    })
}

fn owner(hwnd: HWND) -> (u32, u32) {
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    (process, thread)
}

fn live(hwnd: HWND, report: &WindowStatus) -> bool {
    owner(hwnd) == (report.process, report.thread)
}

pub(super) fn forget(window: LPARAM) {
    REPORTS.with_borrow_mut(|reports| reports.windows.remove(&window.0));
}

pub(super) fn retain_live() {
    REPORTS.with_borrow_mut(|reports| {
        reports
            .windows
            .retain(|&key, status| live(HWND(key as _), status))
    });
}

pub(crate) fn for_windows(windows: &[HWND]) -> Status {
    REPORTS.with_borrow(|reports| {
        let mut status = Status::default();
        let mut latest_overlay = 0;
        for &window in windows {
            let Some(report) = reports
                .windows
                .get(&(window.0 as isize))
                .filter(|report| live(window, report))
            else {
                continue;
            };
            if let Some(progress) = report.status.progress
                && status
                    .progress
                    .is_none_or(|current| priority(progress) > priority(current))
            {
                status.progress = Some(progress);
            }
            if report.status.overlay.is_some() && report.sequence > latest_overlay {
                status.overlay = report.status.overlay;
                latest_overlay = report.sequence;
            }
        }
        status
    })
}

fn priority(progress: Progress) -> (u8, u8) {
    match progress {
        Progress::Error(percent) => (4, 100 - percent),
        Progress::Paused(percent) => (3, 100 - percent),
        Progress::Normal(percent) => (2, 100 - percent),
        Progress::Indeterminate => (1, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_reports_and_clears_completed_progress_independently() {
        let mut bytes = [0; PACKET_BYTES];
        bytes[0] = 2;
        bytes[1] = b'A';
        bytes[16..].copy_from_slice(&u64::MAX.to_le_bytes());
        bytes[8..16].copy_from_slice(&(u64::MAX / 2 + 1).to_le_bytes());
        assert_eq!(
            decode(&bytes),
            Some(Status {
                progress: Some(Progress::Normal(50)),
                overlay: Some('A')
            })
        );
        bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            decode(&bytes),
            Some(Status {
                progress: None,
                overlay: Some('A')
            })
        );
        bytes[16..].fill(0);
        assert_eq!(decode(&bytes), None);
        bytes[0] = 1;
        assert_eq!(
            decode(&bytes).unwrap().progress,
            Some(Progress::Indeterminate)
        );
        bytes[1] = b'\n';
        assert_eq!(decode(&bytes), None);
    }

    #[test]
    fn groups_reports_for_live_windows_and_recovers_the_previous_overlay()
    -> windows::core::Result<()> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;

        struct Window(HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }

        let window = || unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Styled Dock progress test"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .map(Window)
        };
        let first = window()?;
        let second = window()?;
        let publish = |window: HWND, state: u8, overlay: u8| {
            let mut bytes = [0u8; PACKET_BYTES];
            bytes[0] = state;
            bytes[1] = overlay;
            bytes[8..16].copy_from_slice(&42u64.to_le_bytes());
            bytes[16..24].copy_from_slice(&100u64.to_le_bytes());
            let packet = COPYDATASTRUCT {
                dwData: MESSAGE_TAG,
                cbData: PACKET_BYTES as u32,
                lpData: bytes.as_mut_ptr().cast(),
            };
            assert_eq!(
                unsafe {
                    receive(
                        WPARAM(window.0 as usize),
                        LPARAM((&raw const packet) as isize),
                    )
                },
                Some(true)
            );
        };

        publish(first.0, 2, b'A');
        publish(second.0, 3, b'B');
        assert_eq!(
            for_windows(&[first.0, second.0]),
            Status {
                progress: Some(Progress::Paused(42)),
                overlay: Some('B'),
            }
        );
        let closed = second.0;
        drop(second);
        retain_live();
        assert_eq!(
            for_windows(&[first.0, closed]),
            Status {
                progress: Some(Progress::Normal(42)),
                overlay: Some('A'),
            }
        );
        publish(first.0, 0, 0);
        assert_eq!(for_windows(&[first.0]), Status::default());
        Ok(())
    }

    #[test]
    fn blocking_states_win_and_the_least_advanced_window_wins_ties() {
        assert!(priority(Progress::Error(99)) > priority(Progress::Paused(1)));
        assert!(priority(Progress::Paused(99)) > priority(Progress::Normal(1)));
        assert!(priority(Progress::Normal(1)) > priority(Progress::Normal(2)));
        assert!(priority(Progress::Normal(99)) > priority(Progress::Indeterminate));
    }
}
