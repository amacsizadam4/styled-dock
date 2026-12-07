use std::ptr::null_mut;
use windows::Win32::NetworkManagement::IpHelper::*;

struct Interfaces(*mut MIB_IF_TABLE2);

impl Drop for Interfaces {
    fn drop(&mut self) {
        unsafe { FreeMibTable(self.0.cast()) };
    }
}

pub(crate) fn with_interfaces<T>(read: impl FnOnce(&[MIB_IF_ROW2]) -> T) -> Option<T> {
    let mut table = null_mut();
    if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
        return None;
    }
    let table = Interfaces(table);
    let rows = unsafe {
        std::slice::from_raw_parts(
            (&raw const (*table.0).Table).cast::<MIB_IF_ROW2>(),
            (*table.0).NumEntries as usize,
        )
    };
    Some(read(rows))
}
