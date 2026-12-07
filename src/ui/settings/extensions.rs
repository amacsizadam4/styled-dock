use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED, CheckDlgButton};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, Result};

use super::{add_text, checked, control_message, set_text};
use crate::extensions::Extension;

pub(super) const ID_EXTENSIONS: i32 = 168;
pub(super) const ID_EXT_ENABLED: i32 = 169;
pub(super) const ID_EXT_CONFIGURE: i32 = 170;
pub(super) const ID_EXT_REFRESH: i32 = 171;
pub(super) const ID_EXT_STATUS: i32 = 172;

#[derive(Default)]
pub(super) struct Bindings {
    entries: Vec<Extension>,
    pending: Option<Receiver<Vec<Extension>>>,
}

impl Bindings {
    pub(super) fn scan(&mut self, hwnd: HWND, config: &Path) {
        if self.pending.is_some() {
            return;
        }
        let Some(root) = config.parent().map(Path::to_owned) else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let turkish = crate::i18n::language_code() == "tr";
        if thread::Builder::new()
            .name("extension-discovery".into())
            .spawn(move || {
                let _ = sender.send(crate::extensions::discover(&root, turkish));
            })
            .is_ok()
        {
            self.pending = Some(receiver);
            set_text(
                hwnd,
                ID_EXT_STATUS,
                crate::i18n::text("Discovering extensions…"),
            );
        }
    }

    pub(super) fn poll(&mut self, hwnd: HWND, enabled: &[String]) {
        let Some(receiver) = &self.pending else {
            return;
        };
        match receiver.try_recv() {
            Ok(entries) => {
                let previous = self.selected(hwnd).map(|entry| entry.id.clone());
                self.entries = entries;
                self.pending = None;
                // Keep missing active IDs visible so the user can disable them.
                for id in enabled {
                    if !self.entries.iter().any(|entry| entry.id == *id) {
                        self.entries.push(Extension::unavailable(id));
                    }
                }
                control_message(hwnd, ID_EXTENSIONS, LB_RESETCONTENT, 0, 0);
                for entry in &self.entries {
                    add_text(hwnd, ID_EXTENSIONS, LB_ADDSTRING, &entry.name);
                }
                let previous = previous
                    .and_then(|id| self.entries.iter().position(|entry| entry.id == id))
                    .unwrap_or(0);
                if !self.entries.is_empty() {
                    control_message(hwnd, ID_EXTENSIONS, LB_SETCURSEL, previous, 0);
                }
                self.bind(hwnd, enabled);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.bind(hwnd, enabled);
            }
        }
    }

    pub(super) fn bind(&self, hwnd: HWND, enabled: &[String]) {
        let entry = self.selected(hwnd);
        let active = entry.is_some_and(|entry| enabled.contains(&entry.id));
        let compatible = entry.is_some_and(|entry| entry.compatible);
        unsafe {
            let _ = CheckDlgButton(
                hwnd,
                ID_EXT_ENABLED,
                if active { BST_CHECKED } else { BST_UNCHECKED },
            );
            for (id, enabled) in [
                (ID_EXT_ENABLED, compatible || active),
                (ID_EXT_CONFIGURE, compatible),
            ] {
                if let Ok(control) = GetDlgItem(Some(hwnd), id) {
                    let _ = EnableWindow(control, enabled);
                }
            }
        }
        let detail = if self.pending.is_some() {
            crate::i18n::text("Discovering extensions…").into()
        } else if let Some(entry) = entry {
            let status = if compatible {
                crate::i18n::text("Applies after saving and restarting the dock.")
            } else {
                crate::i18n::text("Incompatible or incomplete extension.")
            };
            format!("{}\r\n{status}", entry.id)
        } else {
            String::new()
        };
        set_text(hwnd, ID_EXT_STATUS, &detail);
    }

    pub(super) fn toggle(&self, hwnd: HWND, enabled: &mut Vec<String>) -> Result<()> {
        if let Some(entry) = self.selected(hwnd) {
            if checked(hwnd, ID_EXT_ENABLED) && entry.compatible && !enabled.contains(&entry.id) {
                if enabled.len() >= crate::extensions::MAX_ENABLED {
                    self.bind(hwnd, enabled);
                    return Err(Error::new(
                        E_FAIL,
                        crate::i18n::text("Disable an extension before enabling another."),
                    ));
                }
                enabled.push(entry.id.clone());
            } else if !checked(hwnd, ID_EXT_ENABLED) {
                enabled.retain(|id| id != &entry.id);
            }
        }
        self.bind(hwnd, enabled);
        Ok(())
    }

    pub(super) fn configure(&self, hwnd: HWND) -> Result<()> {
        if let Some(entry) = self.selected(hwnd).filter(|entry| entry.compatible) {
            entry.open_settings().map_err(|error| {
                Error::new(
                    E_FAIL,
                    crate::tr!(
                        "Could not open extension settings.\n\n{error}",
                        error = error
                    ),
                )
            })?;
        }
        Ok(())
    }

    fn selected(&self, hwnd: HWND) -> Option<&Extension> {
        let index = control_message(hwnd, ID_EXTENSIONS, LB_GETCURSEL, 0, 0);
        self.entries.get(index as usize)
    }
}
