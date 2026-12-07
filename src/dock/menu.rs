use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

use super::items::{DockItem, window_summary};
use crate::config::DockEdge;
use crate::popup::Popup;
use crate::watcher;

pub(super) enum MenuAction {
    Extension(String),
    Jump(crate::platform::jump_list::Entry),
    CloseWindow(HWND),
    Restore,
    Launch(usize),
    Focus(usize, HWND),
    TogglePin(usize),
    Settings,
    Quit,
    Startup,
    Close(usize),
    System(crate::system::SystemAction),
}

pub(super) fn dock_menu(
    hwnd: HWND,
    mut point: POINT,
    edge: DockEdge,
    item: Option<(usize, &DockItem)>,
    can_pin: bool,
    jumps: &[crate::platform::jump_list::Entry],
    extensions: &[crate::extensions::Entry],
) -> Result<Option<MenuAction>> {
    unsafe { ClientToScreen(hwnd, &mut point).ok()? };
    let mut menu = Popup::new(hwnd, 264)?;
    if let Some((_, item)) = item {
        menu.heading(&item.pin.name)?;
        menu.detail(&window_summary(item))?;
        menu.divider()?;
        let mut section = "";
        for (index, entry) in jumps.iter().take(40).enumerate() {
            if entry.section != section {
                section = &entry.section;
                menu.heading(if entry.translate_section {
                    crate::i18n::text(section)
                } else {
                    section
                })?;
            }
            menu.action(0x6000 + index as u32, &entry.name)?;
        }
        if !jumps.is_empty() {
            menu.divider()?;
        }
        for (index, &window) in item.windows.iter().enumerate() {
            let mut title = watcher::title(window);
            if unsafe { IsIconic(window).as_bool() } {
                title.push_str(crate::i18n::text(" (minimized)"));
            }
            menu.action(index as u32 + 4, &title)?;
            menu.action(
                index as u32 + 0x8000,
                &crate::tr!("Close {name}", name = title),
            )?;
        }
        if !item.windows.is_empty() {
            menu.action(
                0x7001,
                if item.windows.len() == 1 {
                    crate::i18n::text("Close window")
                } else {
                    crate::i18n::text("Close all windows")
                },
            )?;
            menu.divider()?;
        }
        menu.action(
            1,
            if item.windows.is_empty() {
                crate::i18n::text("Open")
            } else {
                crate::i18n::text("Launch Again")
            },
        )?;
        let label = if item.pinned {
            crate::i18n::text("Unpin from Dock")
        } else {
            crate::i18n::text("Pin to Dock")
        };
        if !item.utility() {
            menu.option(2, label, item.pinned || can_pin, false)?;
        }
        menu.divider()?;
    }
    if item.is_none() {
        for (index, extension) in extensions.iter().enumerate() {
            if let Some(label) = &extension.action {
                menu.action(0x7100 + index as u32, label)?;
            }
        }
    }
    menu.action(3, crate::i18n::text("Dock Settings…"))?;
    if item.is_none() {
        menu.option(
            0x7007,
            crate::i18n::text("Launch Styled Dock at sign-in"),
            true,
            crate::startup::enabled(),
        )?;
    }
    menu.action(0x7002, crate::i18n::text("Task View"))?;
    menu.action(0x7003, crate::i18n::text("Show desktop"))?;
    menu.divider()?;
    menu.action(
        0x7005,
        crate::i18n::text("Restore Windows taskbar and quit"),
    )?;
    menu.action(0x7006, crate::i18n::text("Quit Styled Dock"))?;
    Ok(
        match (
            menu.track(
                hwnd,
                point,
                TPM_RIGHTBUTTON
                    | match edge {
                        DockEdge::Bottom => TPM_BOTTOMALIGN,
                        DockEdge::Left => TPM_LEFTALIGN | TPM_VCENTERALIGN,
                        DockEdge::Right => TPM_RIGHTALIGN | TPM_VCENTERALIGN,
                    },
            ),
            item,
        ) {
            (1, Some((index, _))) => Some(MenuAction::Launch(index)),
            (2, Some((index, _))) => Some(MenuAction::TogglePin(index)),
            (3, _) => Some(MenuAction::Settings),
            (0x7007, None) => Some(MenuAction::Startup),
            (0x7001, Some((index, _))) => Some(MenuAction::Close(index)),
            (0x7002, _) => Some(MenuAction::System(crate::system::SystemAction::TaskView)),
            (0x7003, _) => Some(MenuAction::System(crate::system::SystemAction::ShowDesktop)),
            (0x7005, _) => Some(MenuAction::Restore),
            (0x7006, _) => Some(MenuAction::Quit),
            (choice, None) if (0x7100..0x7110).contains(&choice) => extensions
                .get((choice - 0x7100) as usize)
                .map(|extension| MenuAction::Extension(extension.id.clone())),
            (choice, _) if (0x6000..0x6028).contains(&choice) => jumps
                .get((choice - 0x6000) as usize)
                .cloned()
                .map(MenuAction::Jump),
            (choice, Some((_, item))) if choice >= 0x8000 => item
                .windows
                .get(choice as usize - 0x8000)
                .copied()
                .map(MenuAction::CloseWindow),
            (choice, Some((index, item))) if choice >= 4 => item
                .windows
                .get(choice as usize - 4)
                .map(|&window| MenuAction::Focus(index, window)),
            _ => None,
        },
    )
}
