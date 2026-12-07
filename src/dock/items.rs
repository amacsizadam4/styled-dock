use std::collections::HashMap;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
use windows::core::Result;

use crate::config::{self, Pin, Source};
use crate::platform::app_badges::{Badge, Badges};
use crate::watcher;

pub(crate) struct DockItem {
    pub pin: Pin,
    pub windows: Vec<HWND>,
    pub(crate) pinned: bool,
    pub(super) badge_key: String,
}

impl DockItem {
    pub(crate) fn badge(&self, badges: &Badges) -> Badge {
        badges.get(&self.badge_key)
    }

    pub(super) fn movable(&self) -> bool {
        !self.utility() || matches!(self.pin.target.as_str(), "dock:Start" | "dock:Search")
    }
    pub(crate) fn utility(&self) -> bool {
        utility(&self.pin.target)
    }
}

pub(super) fn utility(target: &str) -> bool {
    matches!(
        target,
        "dock:Start"
            | "dock:Search"
            | "dock:TaskView"
            | "shell:Downloads"
            | "shell:RecycleBinFolder"
    )
}
pub(super) fn app_divider(items: &[DockItem]) -> Option<usize> {
    let last_pin = items
        .iter()
        .rposition(|item| item.pinned && !item.utility())?;
    items
        .iter()
        .enumerate()
        .skip(last_pin + 1)
        .find_map(|(index, item)| (!item.pinned && !item.utility()).then_some(index))
}

pub(super) fn dock_system_action(target: &str) -> Option<crate::system::SystemAction> {
    match target {
        "dock:Start" => Some(crate::system::SystemAction::Start),
        "dock:Search" => Some(crate::system::SystemAction::Search),
        "dock:TaskView" => Some(crate::system::SystemAction::TaskView),
        _ => None,
    }
}

pub(super) fn dock_items(
    pins: &[Pin],
    shortcuts: &HashMap<String, String>,
    apps: Vec<watcher::App>,
    previous: &[DockItem],
    dock: config::Dock,
) -> Vec<DockItem> {
    let mut items: Vec<_> = pins
        .iter()
        .cloned()
        .map(|pin| DockItem {
            badge_key: watcher::key(shortcuts.get(&pin.target).unwrap_or(&pin.target)),
            pin,
            windows: Vec::new(),
            pinned: true,
        })
        .collect();
    for app in apps {
        let index = pins
            .iter()
            .position(|pin| {
                watcher::key(&pin.target) == watcher::key(&app.target)
                    || watcher::matches(&pin.target, &app)
            })
            .or_else(|| {
                pins.iter().position(|pin| {
                    shortcuts
                        .get(&pin.target)
                        .is_some_and(|target| watcher::matches(target, &app))
                })
            });
        if let Some(index) = index {
            items[index].badge_key = app.key;
            items[index].windows.extend(app.windows);
        } else {
            items.push(DockItem {
                badge_key: app.key,
                pin: Pin {
                    name: app.name,
                    target: app.target,
                },
                windows: app.windows,
                pinned: false,
            });
        }
    }
    // Keep the user's order through focus changes and append newly opened apps.
    items.sort_by_key(|item| {
        (
            !item.pinned,
            previous
                .iter()
                .position(|old| old.pin.target == item.pin.target)
                .unwrap_or(usize::MAX),
        )
    });
    for item in items.iter_mut().filter(|item| !item.pinned) {
        if let Some(old) = previous
            .iter()
            .find(|old| old.pin.target == item.pin.target)
        {
            item.pin.name.clone_from(&old.pin.name);
        }
    }
    for (name, target, enabled) in [
        (
            crate::i18n::text("Downloads"),
            "shell:Downloads",
            dock.show_downloads,
        ),
        (
            crate::i18n::text("Recycle Bin"),
            "shell:RecycleBinFolder",
            true,
        ),
    ] {
        if !enabled {
            continue;
        }
        items.push(DockItem {
            badge_key: String::new(),
            pin: Pin {
                name: name.into(),
                target: target.into(),
            },
            windows: Vec::new(),
            pinned: false,
        });
    }
    let mut shortcuts = vec![
        (
            crate::i18n::text("Start menu"),
            "dock:Start",
            dock.show_start,
            dock.start_position,
            usize::from(dock.search_first),
        ),
        (
            crate::i18n::text("Windows Search"),
            "dock:Search",
            dock.show_search,
            dock.search_position,
            usize::from(!dock.search_first),
        ),
        (
            crate::i18n::text("Task View"),
            "dock:TaskView",
            dock.show_task_view,
            0,
            2,
        ),
    ];
    shortcuts.sort_by_key(|item| (item.3, item.4));
    for (inserted, (name, target, _, position, _)) in
        shortcuts.into_iter().filter(|item| item.2).enumerate()
    {
        let index = position.saturating_add(inserted).min(items.len());
        items.insert(
            index,
            DockItem {
                badge_key: String::new(),
                pin: Pin {
                    name: name.into(),
                    target: target.into(),
                },
                windows: Vec::new(),
                pinned: false,
            },
        );
    }
    items
}

pub(super) fn move_item(items: &mut [DockItem], from: usize, to: usize) {
    if from < to {
        items[from..=to].rotate_left(1);
    } else {
        items[to..=from].rotate_right(1);
    }
}

pub(super) fn save_dock_pins(
    pins: &mut Vec<Pin>,
    items: &[DockItem],
    dock: &mut config::Dock,
) -> Result<()> {
    let updated: Vec<_> = items
        .iter()
        .filter(|item| item.pinned)
        .map(|item| item.pin.clone())
        .collect();
    let placement = shortcut_placement(items, *dock);
    if *pins != updated || placement != *dock {
        Source::open()?.save_order(pins, &updated, Some(placement))?;
        *pins = updated;
        *dock = placement;
    }
    Ok(())
}

pub(super) fn shortcut_placement(items: &[DockItem], dock: config::Dock) -> config::Dock {
    let mut placement = dock;
    let position = |target: &str| {
        items
            .iter()
            .position(|item| item.pin.target == target)
            .map(|index| {
                items[..index]
                    .iter()
                    .filter(|item| dock_system_action(&item.pin.target).is_none())
                    .count()
            })
    };
    if let Some(position) = position("dock:Start") {
        placement.start_position = position;
    }
    if let Some(position) = position("dock:Search") {
        placement.search_position = position;
    }
    if let (Some(start), Some(search)) = (
        items
            .iter()
            .position(|item| item.pin.target == "dock:Start"),
        items
            .iter()
            .position(|item| item.pin.target == "dock:Search"),
    ) {
        placement.search_first = search < start;
    }
    placement
}

pub(super) fn window_summary(item: &DockItem) -> String {
    let count = item.windows.len();
    if count == 0 {
        return crate::i18n::text("Click to open").into();
    }
    let minimized = item
        .windows
        .iter()
        .filter(|&&window| unsafe { IsIconic(window).as_bool() })
        .count();
    let label = if count == 1 {
        crate::i18n::text("1 window").into()
    } else {
        crate::tr!("{count} windows", count = count)
    };
    if minimized > 0 {
        crate::tr!(
            "{label} · {minimized} minimized",
            label = label,
            minimized = minimized
        )
    } else {
        label
    }
}

pub(super) fn accessible_name(item: &DockItem, badge: Badge) -> String {
    let mut name = format!("{} · {}", item.pin.name, window_summary(item));
    if badge.unread > 0 {
        name.push_str(" · ");
        name.push_str(&crate::tr!("{count} unread", count = badge.unread));
    }
    if badge.pending {
        name.push_str(" · ");
        name.push_str(crate::i18n::text("Pending notifications"));
    }
    let status = super::app_status::for_windows(&item.windows);
    if let Some(progress) = status.progress {
        use super::app_status::Progress::*;
        let message = match progress {
            Indeterminate => crate::i18n::text("Work in progress").into(),
            Normal(percent) => crate::tr!("{percent}% complete", percent = percent),
            Paused(percent) => crate::tr!("Paused at {percent}%", percent = percent),
            Error(percent) => crate::tr!("Error at {percent}%", percent = percent),
        };
        name.push_str(" · ");
        name.push_str(&message);
    }
    if let Some(overlay) = status.overlay {
        name.push_str(" · ");
        name.push_str(&crate::tr!("App overlay {symbol}", symbol = overlay));
    }
    name
}
