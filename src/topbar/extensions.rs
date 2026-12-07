use windows::core::Result;

use super::{Action, BarIcon, TopBar};
use crate::extensions::{DISK_ACTIVITY_ID, Entry, NETWORK_ACTIVITY_ID, State};
use crate::popup::Popup;

pub(super) fn activity_icon(id: &str) -> Option<BarIcon> {
    match id {
        DISK_ACTIVITY_ID => Some(BarIcon::DiskActivity),
        NETWORK_ACTIVITY_ID => Some(BarIcon::NetworkActivity),
        _ => None,
    }
}

pub(super) fn activity_label(entry: &Entry) -> &str {
    match &entry.state {
        State::Ready(status) => &status.text,
        _ => "—",
    }
}

pub(super) fn accessible_activity_name(entry: &Entry) -> String {
    let status = match &entry.state {
        State::Ready(status) => status.panel.as_deref().unwrap_or(&status.text),
        _ => state_label(&entry.state),
    };
    let status = status
        .replace("↓ ", "")
        .replace("↑ ", "")
        .replace('\n', " · ");
    format!("{} · {status}", entry.name)
}

fn state_label(state: &State) -> &str {
    crate::i18n::text(match state {
        State::Waiting => "Waiting for the first sample…",
        State::Failed => "Extension unavailable. Retrying…",
        State::Incompatible => "Incompatible or incomplete extension.",
        State::Ready(status) => return &status.text,
    })
}

impl TopBar {
    pub(super) fn refresh_activities(&mut self) {
        let activities = self.extensions.activities();
        if self.activities != activities {
            self.activities = activities;
            self.invalidate();
        }
    }

    pub(super) fn activity_panel(&mut self, icon: BarIcon, anchor: i32) -> Result<Option<Action>> {
        let Some(entry) = self
            .extensions
            .activities()
            .into_iter()
            .find(|entry| activity_icon(&entry.id) == Some(icon))
        else {
            return Ok(None);
        };
        let mut menu = Popup::new(self.hwnd, 244)?;
        menu.heading(&entry.name)?;
        menu.divider()?;
        if let State::Ready(status) = &entry.state
            && let Some(panel) = &status.panel
        {
            for line in panel.lines() {
                menu.detail(line)?;
            }
        } else {
            menu.detail(state_label(&entry.state))?;
        }
        self.track_menu(&menu, anchor)?;
        Ok(None)
    }

    pub(super) fn has_other_extensions(&self) -> bool {
        self.extensions
            .entries()
            .iter()
            .any(|entry| activity_icon(&entry.id).is_none())
    }

    pub(super) fn extensions_panel(&mut self, anchor: i32) -> Result<Option<Action>> {
        let entries = self.extensions.entries();
        let mut menu = Popup::new(self.hwnd, 330)?;
        menu.heading(crate::i18n::text("Extensions"))?;
        for entry in entries
            .iter()
            .filter(|entry| activity_icon(&entry.id).is_none())
        {
            menu.divider()?;
            menu.heading(&entry.name)?;
            match &entry.state {
                State::Ready(status) => {
                    menu.detail(&status.text)?;
                    if let Some(panel) = &status.panel {
                        for line in panel.lines() {
                            menu.detail(line)?;
                        }
                    }
                }
                _ => menu.detail(state_label(&entry.state))?,
            }
        }
        menu.action(1, crate::i18n::text("Dock settings"))?;
        Ok((self.track_menu(&menu, anchor)? == 1).then_some(Action::DockSettings))
    }
}
