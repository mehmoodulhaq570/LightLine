//! Windows: each watched folder has a thread blocked in
//! `ReadDirectoryChangesW`.

use super::{Change, State, Wake, report};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ACTION_ADDED, FILE_ACTION_REMOVED, FILE_ACTION_RENAMED_NEW_NAME,
    FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_NOTIFY_INFORMATION,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

pub(super) struct Backend {
    state: Arc<Mutex<State>>,
    wake: Wake,
}

impl Backend {
    pub(super) fn new(state: Arc<Mutex<State>>, wake: Wake) -> Self {
        Self { state, wake }
    }

    pub(super) fn watch(&self, directory: &Path) -> Option<DirectoryWatch> {
        DirectoryWatch::start(
            directory.to_path_buf(),
            self.state.clone(),
            self.wake.clone(),
        )
    }

    /// Nothing to repair: a handle follows its folder when it's moved.
    pub(super) fn repair(&self) {}
}

struct OwnedHandle(HANDLE);
// The kernel handles here are owned and only closed once.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn signal(&self) {
        unsafe { SetEvent(self.0) };
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub(super) struct DirectoryWatch {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl DirectoryWatch {
    /// Asks its thread to end, without waiting for it as dropping does.
    pub(super) fn signal(&self) {
        self.stop.signal();
    }

    fn start(directory: PathBuf, state: Arc<Mutex<State>>, wake: Wake) -> Option<Self> {
        let stop = unsafe { CreateEventW(null(), 1, 0, null()) };
        if stop.is_null() {
            return None;
        }
        let stop = Arc::new(OwnedHandle(stop));
        let thread_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("file-watcher".into())
            .spawn(move || watch_directory(&directory, &state, &wake, &thread_stop))
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        self.stop.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

// Waits for changes in `directory` until `stop` is signalled or the folder
// can no longer be read (deleted, or its drive removed).
fn watch_directory(directory: &Path, state: &Mutex<State>, wake: &Wake, stop: &OwnedHandle) {
    let handle = unsafe {
        CreateFileW(
            wide(directory).as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return;
    }
    let handle = OwnedHandle(handle);
    let ready = unsafe { CreateEventW(null(), 1, 0, null()) };
    if ready.is_null() {
        return;
    }
    let ready = OwnedHandle(ready);
    // u32s keep the records DWORD-aligned, as ReadDirectoryChangesW requires.
    let mut buffer = vec![0u32; 16 * 1024];
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE;
    loop {
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = ready.0;
        let started = unsafe {
            ReadDirectoryChangesW(
                handle.0,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 4) as u32,
                0,
                filter,
                std::ptr::null_mut(),
                &mut overlapped,
                None,
            )
        };
        if started == 0 {
            return;
        }
        let handles = [ready.0, stop.0];
        let woke = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        let mut bytes = 0;
        if woke != WAIT_OBJECT_0 {
            // Stopping: the buffer and `overlapped` must outlive the read.
            unsafe {
                CancelIoEx(handle.0, &overlapped);
                GetOverlappedResult(handle.0, &overlapped, &mut bytes, 1);
            }
            return;
        }
        if unsafe { GetOverlappedResult(handle.0, &overlapped, &mut bytes, 0) } == 0 {
            return;
        }
        let changes = if bytes == 0 {
            // More changes than the buffer holds: treat everything as changed.
            None
        } else {
            Some(parse_changes(&buffer, bytes as usize))
        };
        report(state, wake, directory, changes);
    }
}

// The records in the first `bytes` of `buffer`.
fn parse_changes(buffer: &[u32], bytes: usize) -> Vec<Change> {
    let base = buffer.as_ptr().cast::<u8>();
    let mut changes = Vec::new();
    let mut offset = 0;
    let header = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
    while offset + header <= bytes {
        // Each record starts on a DWORD boundary inside `buffer`.
        let record = unsafe { &*base.add(offset).cast::<FILE_NOTIFY_INFORMATION>() };
        let length = record.FileNameLength as usize / 2;
        if offset + header + length * 2 > bytes {
            break;
        }
        let name =
            unsafe { std::slice::from_raw_parts(base.add(offset + header).cast::<u16>(), length) };
        changes.push(Change {
            name: String::from_utf16_lossy(name),
            entries: matches!(
                record.Action,
                FILE_ACTION_ADDED
                    | FILE_ACTION_REMOVED
                    | FILE_ACTION_RENAMED_OLD_NAME
                    | FILE_ACTION_RENAMED_NEW_NAME
            ),
        });
        if record.NextEntryOffset == 0 {
            break;
        }
        offset += record.NextEntryOffset as usize;
    }
    changes
}
