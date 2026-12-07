use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const NUMBER_ID: i32 = 100;
const NUMBER_KEYS: &[u8] = b"1234567890";

thread_local! {
    static CONFLICTS: Cell<Option<u16>> = const { Cell::new(None) };
}

pub(crate) fn conflicts() -> Option<String> {
    CONFLICTS.get().map(|mask| {
        NUMBER_KEYS
            .iter()
            .enumerate()
            .filter(|(slot, _)| mask & (1 << slot) != 0)
            .map(|(_, &key)| format!("Win+{}", char::from(key)))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

pub(super) struct DockHotkeys {
    hwnd: HWND,
    registered: Vec<i32>,
    numbers_enabled: bool,
    slots: usize,
}

impl DockHotkeys {
    pub(super) fn new(hwnd: HWND, numbers_enabled: bool) -> Self {
        let mut keys = Self {
            hwnd,
            registered: Vec::new(),
            numbers_enabled,
            slots: 0,
        };
        for (id, key) in [
            (1, b'D'),
            (2, b'S'),
            (3, b'F'),
            (4, b'B'),
            (5, 0x22),
            (6, 0x21),
        ] {
            keys.register(id, key, MOD_CONTROL | MOD_ALT);
        }
        keys
    }

    pub(super) fn sync_numbers(&mut self, pins: usize) {
        if !self.numbers_enabled {
            return;
        }
        let slots = pins.min(NUMBER_KEYS.len());
        let mut conflicts = CONFLICTS.get().unwrap_or(0);
        for slot in slots..self.slots {
            self.unregister(NUMBER_ID + slot as i32);
            conflicts &= !(1 << slot);
        }
        for (slot, &key) in NUMBER_KEYS.iter().enumerate().take(slots).skip(self.slots) {
            if !self.register(NUMBER_ID + slot as i32, key, MOD_WIN) {
                conflicts |= 1 << slot;
            }
        }
        CONFLICTS.set((slots != 0).then_some(conflicts));
        self.slots = slots;
    }

    pub(super) fn number_slot(&self, id: usize) -> Option<usize> {
        let slot = id.checked_sub(NUMBER_ID as usize)?;
        (slot < self.slots && self.registered.contains(&(id as i32))).then_some(slot)
    }

    fn register(&mut self, id: i32, key: u8, modifiers: HOT_KEY_MODIFIERS) -> bool {
        if unsafe { RegisterHotKey(Some(self.hwnd), id, modifiers | MOD_NOREPEAT, key.into()) }
            .is_ok()
        {
            self.registered.push(id);
            true
        } else {
            false
        }
    }

    fn unregister(&mut self, id: i32) {
        if let Some(index) = self
            .registered
            .iter()
            .position(|&registered| registered == id)
        {
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), id) };
            self.registered.swap_remove(index);
        }
    }
}

impl Drop for DockHotkeys {
    fn drop(&mut self) {
        for id in self.registered.drain(..) {
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), id) };
        }
        CONFLICTS.set(None);
    }
}
