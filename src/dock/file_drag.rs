use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Ref, Result, implement};

pub(super) const WM_FILE_DRAG: u32 = WM_APP + 14;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Hover {
    pub point: POINT,
    pub entry: u64,
}

#[derive(Default)]
struct State {
    entry: Cell<u64>,
    hover: Cell<Option<Hover>>,
    drops: RefCell<Vec<(POINT, Vec<String>)>>,
}

pub(super) struct DropTarget {
    window: HWND,
    state: Rc<State>,
}

impl DropTarget {
    pub fn register(window: HWND, dock: HWND, accepts_drop: bool) -> Result<Self> {
        let state = Rc::new(State::default());
        let target: IDropTarget = Target {
            dock,
            accepts_drop,
            state: state.clone(),
        }
        .into();
        unsafe { RegisterDragDrop(window, &target)? };
        Ok(Self { window, state })
    }

    pub fn hover(&self) -> Option<Hover> {
        self.state.hover.get()
    }

    pub fn take_drops(&self) -> Vec<(POINT, Vec<String>)> {
        self.state.drops.take()
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        let _ = unsafe { RevokeDragDrop(self.window) };
    }
}

#[implement(IDropTarget)]
struct Target {
    dock: HWND,
    accepts_drop: bool,
    state: Rc<State>,
}

impl Target {
    fn update(&self, hover: Option<Hover>) {
        if self.state.hover.replace(hover) != hover {
            self.notify();
        }
    }

    fn notify(&self) {
        // OLE calls back on the dock thread. Handle focus, picker lifetime and
        // completed drops after returning to the dock message loop.
        let _ = unsafe { PostMessageW(Some(self.dock), WM_FILE_DRAG, WPARAM(0), LPARAM(0)) };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let hover = data
            .as_ref()
            .is_some_and(|data| unsafe { data.QueryGetData(&file_format()).is_ok() })
            .then(|| {
                let entry = self.state.entry.get().wrapping_add(1);
                self.state.entry.set(entry);
                Hover {
                    point: screen_point(point),
                    entry,
                }
            });
        self.update(hover);
        *effect = if self.accepts_drop && hover.is_some() {
            *effect & DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        };
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let hover = self.state.hover.get().map(|hover| Hover {
            point: screen_point(point),
            ..hover
        });
        self.update(hover);
        *effect = if self.accepts_drop && hover.is_some() {
            *effect & DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.update(None);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.update(None);
        let effect = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let copy = self.accepts_drop && effect.contains(DROPEFFECT_COPY);
        *effect = DROPEFFECT_NONE;
        if copy && let Some(data) = data.as_ref() {
            let mut medium = unsafe { data.GetData(&file_format())? };
            let paths = read_paths(HDROP(unsafe { medium.u.hGlobal.0 }));
            // OLE owns this HDROP through the storage medium.
            unsafe { ReleaseStgMedium(&mut medium) };
            if !paths.is_empty() {
                self.state
                    .drops
                    .borrow_mut()
                    .push((screen_point(point), paths));
                *effect = DROPEFFECT_COPY;
                self.notify();
            }
        }
        Ok(())
    }
}

fn screen_point(point: &POINTL) -> POINT {
    POINT {
        x: point.x,
        y: point.y,
    }
}

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

pub(super) fn read_paths(drop: HDROP) -> Vec<String> {
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        (0..count.min(256))
            .filter_map(|index| {
                let length = DragQueryFileW(drop, index, None);
                let mut name = vec![0u16; length as usize + 1];
                let read = DragQueryFileW(drop, index, Some(&mut name));
                (read != 0).then(|| String::from_utf16_lossy(&name[..read as usize]))
            })
            .collect()
    }
}

pub(super) struct Dwell<T> {
    pending: Option<(T, Instant, bool)>,
}

impl<T> Default for Dwell<T> {
    fn default() -> Self {
        Self { pending: None }
    }
}

impl<T: PartialEq> Dwell<T> {
    pub fn target(&self) -> Option<&T> {
        self.pending.as_ref().map(|(target, _, _)| target)
    }

    pub fn ready(&mut self, target: Option<T>, now: Instant, delay: Duration) -> bool {
        let Some(target) = target else {
            self.pending = None;
            return false;
        };
        if self
            .pending
            .as_ref()
            .is_none_or(|(current, _, _)| *current != target)
        {
            self.pending = Some((target, now, false));
        }
        let (_, since, fired) = self.pending.as_mut().unwrap();
        if *fired || now.duration_since(*since) < delay {
            return false;
        }
        *fired = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName};
    use windows::core::HSTRING;

    #[test]
    fn dwell_fires_once_and_restarts_after_leave_or_another_target() {
        let now = Instant::now();
        let delay = Duration::from_millis(550);
        let mut dwell = Dwell::default();
        assert!(!dwell.ready(Some((1, "app A")), now, delay));
        assert!(!dwell.ready(Some((1, "app B")), now + delay, delay));
        assert!(!dwell.ready(None, now + delay * 2, delay));
        assert!(!dwell.ready(Some((2, "app B")), now + delay * 2, delay));
        assert!(dwell.ready(Some((2, "app B")), now + delay * 3, delay));
        assert!(!dwell.ready(Some((2, "app B")), now + delay * 4, delay));
        assert!(!dwell.ready(Some((3, "app B")), now + delay * 4, delay));
    }

    #[test]
    fn shell_file_drag_can_cross_targets_and_drop_only_on_the_dock() -> Result<()> {
        let _ole = crate::files::Ole::new()?;
        let path =
            std::env::temp_dir().join(format!("styled-dock-drop-{}.txt", std::process::id()));
        std::fs::write(&path, "file drag regression").unwrap();
        let result = (|| unsafe {
            let shell_item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
            let data: IDataObject = shell_item.BindToHandler(None, &BHID_DataObject)?;
            let dock_state = Rc::new(State::default());
            let picker_state = Rc::new(State::default());
            let target = |state: &Rc<State>, accepts_drop| -> IDropTarget {
                Target {
                    dock: HWND::default(),
                    accepts_drop,
                    state: state.clone(),
                }
                .into()
            };
            let dock = target(&dock_state, true);
            let picker = target(&picker_state, false);
            let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            let keys = MODIFIERKEYS_FLAGS::default();
            let icon = POINTL { x: 20, y: 50 };
            let card = POINTL { x: 20, y: 20 };
            dock.DragEnter(&data, keys, icon, &mut effect)?;
            assert_eq!(effect, DROPEFFECT_COPY);
            let first_entry = dock_state.hover.get().unwrap().entry;
            dock.DragLeave()?;
            assert!(dock_state.hover.get().is_none());
            assert!(dock_state.drops.borrow().is_empty());
            effect = DROPEFFECT_COPY;
            picker.DragEnter(&data, keys, card, &mut effect)?;
            assert_eq!(effect, DROPEFFECT_NONE);
            assert_eq!(picker_state.hover.get().unwrap().point, screen_point(&card));
            picker.DragLeave()?;
            assert!(picker_state.hover.get().is_none());
            effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            dock.DragEnter(&data, keys, icon, &mut effect)?;
            assert_ne!(dock_state.hover.get().unwrap().entry, first_entry);
            dock.Drop(&data, keys, icon, &mut effect)?;
            assert_eq!(effect, DROPEFFECT_COPY);
            assert!(dock_state.hover.get().is_none());
            let drops = dock_state.drops.take();
            let [(point, paths)] = drops.as_slice() else {
                panic!("expected one drop");
            };
            let [dropped] = paths.as_slice() else {
                panic!("expected one path");
            };
            assert_eq!(*point, screen_point(&icon));
            assert_eq!(
                std::fs::canonicalize(dropped).unwrap(),
                std::fs::canonicalize(&path).unwrap()
            );
            Ok(())
        })();
        let _ = std::fs::remove_file(path);
        result
    }
}
