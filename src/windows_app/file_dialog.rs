//! The system's file dialogs: `Win::pick_file`, `pick_files`, `save_file` and
//! `pick_folder`. Each waits for the user and answers None (or nothing) when
//! it's cancelled.
//!
//! The folder picker is the modern one (`IFileOpenDialog`), through minimal
//! hand-rolled bindings.
//!
//! `windows-sys` only exposes flat constants for this COM interface (CLSID,
//! IIDs, option flags), not the vtable itself, so the small slice of it this
//! app actually calls is defined here. Vtable layouts follow the documented
//! COM interface order (IUnknown -> IModalWindow -> IFileDialog ->
//! IFileOpenDialog, and IUnknown -> IShellItem) exactly; getting that order
//! wrong would call the wrong method through the vtable, so nothing here is
//! reordered or trimmed even though only a few methods are ever invoked.
//!
//! Unlike the legacy `SHBrowseForFolder` dialog, this one automatically
//! follows the OS light/dark setting, so no manual theming is needed.

use super::*;
use std::ffi::c_void;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows_sys::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, SIGDN_FILESYSPATH,
};
use windows_sys::core::{GUID, HRESULT, PCWSTR, PWSTR};

const IID_IFILE_OPEN_DIALOG: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IModalWindowVtbl {
    base: IUnknownVtbl,
    show: unsafe extern "system" fn(*mut c_void, HWND) -> HRESULT,
}

#[repr(C)]
struct IFileDialogVtbl {
    base: IModalWindowVtbl,
    set_file_types: unsafe extern "system" fn(*mut c_void, u32, *const c_void) -> HRESULT,
    set_file_type_index: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    get_file_type_index: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    advise: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT,
    unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    set_options: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    set_default_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    set_folder: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    get_folder: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_current_selection: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    set_file_name: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_file_name: unsafe extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT,
    set_title: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    set_ok_button_label: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    set_file_name_label: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    add_place: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) -> HRESULT,
    set_default_extension: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT,
    close: unsafe extern "system" fn(*mut c_void, HRESULT) -> HRESULT,
    set_client_guid: unsafe extern "system" fn(*mut c_void, *const GUID) -> HRESULT,
    clear_client_data: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    set_filter: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IFileOpenDialogVtbl {
    base: IFileDialogVtbl,
    get_results: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_selected_items: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IShellItemVtbl {
    base: IUnknownVtbl,
    bind_to_handler: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    get_parent: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
    get_display_name: unsafe extern "system" fn(*mut c_void, i32, *mut PWSTR) -> HRESULT,
    get_attributes: unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> HRESULT,
    compare: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut i32) -> HRESULT,
}

unsafe fn com_release(obj: *mut c_void) {
    unsafe {
        let vtbl = *(obj as *mut *mut IUnknownVtbl);
        ((*vtbl).release)(obj);
    }
}

/// Shows the modern Windows folder picker (the same dialog File Explorer and
/// most current apps use) and returns the chosen folder, or `None` if the
/// dialog was cancelled, failed to create, or the platform can't supply it.
fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let mut dialog: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &FileOpenDialog,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &mut dialog,
        );
        if hr < 0 || dialog.is_null() {
            return None;
        }
        let vtbl = *(dialog as *mut *mut IFileOpenDialogVtbl);

        ((*vtbl).base.set_options)(dialog, FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        let title_wide = wide(title);
        ((*vtbl).base.set_title)(dialog, title_wide.as_ptr());

        let hr = ((*vtbl).base.base.show)(dialog, owner);
        if hr < 0 {
            com_release(dialog);
            return None;
        }

        let mut item: *mut c_void = null_mut();
        let hr = ((*vtbl).base.get_result)(dialog, &mut item);
        if hr < 0 || item.is_null() {
            com_release(dialog);
            return None;
        }

        let item_vtbl = *(item as *mut *mut IShellItemVtbl);
        let mut name: PWSTR = null_mut();
        let hr = ((*item_vtbl).get_display_name)(item, SIGDN_FILESYSPATH, &mut name);
        let path = if hr >= 0 && !name.is_null() {
            let len = (0..).take_while(|&i| *name.add(i) != 0).count();
            let slice = std::slice::from_raw_parts(name, len);
            Some(PathBuf::from(String::from_utf16_lossy(slice)))
        } else {
            None
        };
        if !name.is_null() {
            CoTaskMemFree(name.cast());
        }
        com_release(item);
        com_release(dialog);
        path
    }
}

/// A name for a kind of file, and its patterns with `;` between them.
pub(super) type FileFilter = (&'static str, &'static str);

pub(super) const ALL_FILES: FileFilter = ("All files", "*.*");

impl Win {
    /// The Open dialog for one existing file, with filter number `selected`
    /// (from 0) chosen.
    pub(super) fn pick_file(self, filters: &[FileFilter], selected: usize) -> Option<PathBuf> {
        let mut buffer = vec![0u16; 32768];
        let flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST;
        let shown = run_dialog(
            self,
            filters,
            selected,
            &mut buffer,
            flags,
            GetOpenFileNameW,
        );
        shown.then(|| first_path(&buffer))?
    }

    /// The Open dialog for one or more existing files.
    pub(super) fn pick_files(self, filters: &[FileFilter]) -> Vec<PathBuf> {
        let mut buffer = vec![0u16; 65536];
        let flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT;
        if !run_dialog(self, filters, 0, &mut buffer, flags, GetOpenFileNameW) {
            return Vec::new();
        }
        picked_files(&buffer)
    }

    /// The Save As dialog, with `name` filled in. It asks before replacing
    /// a file.
    pub(super) fn save_file(self, filters: &[FileFilter], name: &str) -> Option<PathBuf> {
        let mut buffer = vec![0u16; 32768];
        for (unit, slot) in name.encode_utf16().zip(&mut buffer) {
            *slot = unit;
        }
        let flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT;
        let shown = run_dialog(self, filters, 0, &mut buffer, flags, GetSaveFileNameW);
        shown.then(|| first_path(&buffer))?
    }

    /// The folder picker.
    pub(super) fn pick_folder(self, title: &str) -> Option<PathBuf> {
        pick_folder(self.0, title)
    }
}

/// Runs one of the two file dialogs; the answer is left in `buffer`.
fn run_dialog(
    owner: Win,
    filters: &[FileFilter],
    selected: usize,
    buffer: &mut [u16],
    flags: OPEN_FILENAME_FLAGS,
    show: unsafe extern "system" fn(*mut OPENFILENAMEW) -> i32,
) -> bool {
    let filter = wide(&filter_list(filters));
    let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = owner.0;
    dialog.lpstrFilter = filter.as_ptr();
    // Counted from 1.
    dialog.nFilterIndex = selected as u32 + 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.Flags = flags;
    unsafe { show(&mut dialog) != 0 }
}

/// Windows' form of the filters: name, patterns, name, patterns, each ended
/// by a zero (and the list by one more, which `wide` adds).
fn filter_list(filters: &[FileFilter]) -> String {
    let mut list = String::new();
    for (name, patterns) in filters {
        list.push_str(name);
        list.push('\0');
        list.push_str(patterns);
        list.push('\0');
    }
    list
}

fn first_path(buffer: &[u16]) -> Option<PathBuf> {
    let end = buffer.iter().position(|unit| *unit == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end])))
}

/// The picker's answer: one full path, or a folder then names, each ended
/// by a zero and the list by two.
fn picked_files(buffer: &[u16]) -> Vec<PathBuf> {
    let parts: Vec<String> = buffer
        .split(|unit| *unit == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![PathBuf::from(one)],
        [folder, names @ ..] => names
            .iter()
            .map(|name| Path::new(folder).join(name))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_are_pairs_ended_by_zeros() {
        assert_eq!(
            filter_list(&[("Text files", "*.txt;*.md"), ALL_FILES]),
            "Text files\0*.txt;*.md\0All files\0*.*\0"
        );
    }

    #[test]
    fn a_path_ends_at_the_first_zero() {
        assert_eq!(first_path(&wide("C:\\a.txt")), Some("C:\\a.txt".into()));
        assert_eq!(first_path(&[]), None);
    }

    #[test]
    fn the_picker_answer_is_one_path_or_a_folder_with_names() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(
            picked_files(&wide("C:\\a\\b.png\0\0")),
            vec![PathBuf::from("C:\\a\\b.png")]
        );
        assert_eq!(
            picked_files(&wide("C:\\a\0x.png\0y.png\0\0")),
            vec![PathBuf::from("C:\\a\\x.png"), PathBuf::from("C:\\a\\y.png")]
        );
    }
}
