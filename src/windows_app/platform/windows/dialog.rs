//! The window LightLine's own dialogs are shown in (dialog.rs): borderless,
//! owned by the main window, which is disabled meanwhile.

use super::canvas::GdiCanvas;
use super::sys::*;
use crate::windows_app::dialog::Dialog;
use crate::windows_app::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW};

// WM_MOUSELEAVE is not re-exported by the enabled windows-sys feature set.
const WM_MOUSE_LEAVE: u32 = 0x02A3;

/// A dialog was answered: WPARAM is the button id.
pub(in crate::windows_app) const DIALOG_ANSWER_MESSAGE: u32 = WM_APP + 14;

// ---------------------------------------------------------------------------
// Native dialog dark mode
// ---------------------------------------------------------------------------
// The file/folder pickers (GetOpenFileNameW/GetSaveFileNameW/SHBrowseForFolderW)
// are large common controls we cannot custom-draw. Opting the process into a
// dark "preferred app mode" makes those native dialogs render with a dark title
// bar and client area so they no longer clash with the dark workbench. The two
// entry points are undocumented uxtheme ordinals (135/136); we resolve them at
// runtime and ignore failure on systems where they are unavailable.
pub(in crate::windows_app) fn enable_native_dark_mode() {
    const PREFERRED_MODE_FORCE_DARK: i32 = 2;
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    unsafe {
        let module = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), 0);
        if module.is_null() {
            return;
        }
        if let Some(address) = GetProcAddress(module, SET_PREFERRED_APP_MODE as *const u8) {
            let set_preferred: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(address);
            set_preferred(PREFERRED_MODE_FORCE_DARK);
        }
        if let Some(address) = GetProcAddress(module, FLUSH_MENU_THEMES as *const u8) {
            let flush: unsafe extern "system" fn() -> i32 = std::mem::transmute(address);
            flush();
        }
    }
}

/// What the dialog's window keeps.
struct Shown {
    dialog: Dialog,
    owner: Win,
    /// The answer when the window goes: closing it, until a button is chosen.
    answer: isize,
}

impl Win {
    /// Sends this window a dialog's answer.
    pub(in crate::windows_app) fn answer_dialog(self, answer: isize) {
        self.waker()
            .wake_with(DIALOG_ANSWER_MESSAGE, answer as usize);
    }

    /// Shows `dialog` over this window, which takes no input until it's
    /// answered. False when no window could be made.
    pub(in crate::windows_app) fn show_dialog(self, dialog: Dialog) -> bool {
        let hwnd = create_window(self, dialog);
        if hwnd.is_null() {
            return false;
        }
        unsafe {
            EnableWindow(self.0, 0);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
        true
    }
}

// The dialog's window, still hidden, in the middle of its owner.
fn create_window(owner: Win, dialog: Dialog) -> HWND {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide("LightLineDialog");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(dialog_wnd_proc),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassExW(&wc) == 0 && GetLastError() != 1410 {
            return null_mut();
        }
        let mut frame = Rect::default();
        GetWindowRect(owner.0, frame.win32_mut());
        let (width, height) = dialog.size();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("LightLine").as_ptr(),
            WS_POPUP,
            frame.left + (frame.right - frame.left - width) / 2,
            frame.top + (frame.bottom - frame.top - height) / 2,
            width,
            height,
            owner.0,
            null_mut(),
            instance,
            null(),
        );
        if !hwnd.is_null() {
            let shown = Box::new(Shown {
                answer: dialog.cancelled(),
                dialog,
                owner,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(shown) as isize);
        }
        hwnd
    }
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Windows calls this with its own handle; the code below takes a `Win`.
    let hwnd = Win(hwnd);
    let ptr = unsafe { GetWindowLongPtrW(hwnd.0, GWLP_USERDATA) as *mut Shown };
    if msg == WM_DESTROY {
        if !ptr.is_null() {
            unsafe { SetWindowLongPtrW(hwnd.0, GWLP_USERDATA, 0) };
            let Shown {
                dialog,
                owner,
                answer,
            } = *unsafe { Box::from_raw(ptr) };
            drop(dialog);
            // The owner gets its input and focus back, then the answer.
            unsafe {
                EnableWindow(owner.0, 1);
                SetForegroundWindow(owner.0);
                SetFocus(owner.0);
            }
            owner.answer_dialog(answer);
        }
        return 0;
    }
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) };
    }
    let shown = unsafe { &mut *ptr };
    let dialog = &mut shown.dialog;
    let point = Point {
        x: (lparam as i32 & 0xffff) as i16 as i32,
        y: ((lparam as i32 >> 16) & 0xffff) as i16 as i32,
    };
    let answer = match msg {
        #[cfg(debug_assertions)]
        scroll_blit::SHOT_MESSAGE => return shot_for_test(dialog, hwnd, wparam),
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd.0, &mut paint);
                dialog.paint(GdiCanvas(hdc));
                EndPaint(hwnd.0, &paint);
            }
            None
        }
        WM_NCHITTEST => {
            let mut point = point;
            unsafe { ScreenToClient(hwnd.0, point.win32_mut()) };
            return if dialog.drags(point) {
                HTCAPTION as LRESULT
            } else {
                HTCLIENT as LRESULT
            };
        }
        WM_MOUSEMOVE => {
            if dialog.mouse_at(Some(point)) {
                hwnd.invalidate();
                hwnd.watch_mouse_leave();
            }
            None
        }
        WM_MOUSE_LEAVE => {
            if dialog.mouse_at(None) {
                hwnd.invalidate();
            }
            None
        }
        WM_LBUTTONDOWN => {
            hwnd.capture_mouse();
            dialog.press(point);
            hwnd.invalidate();
            None
        }
        WM_LBUTTONUP => {
            hwnd.release_mouse();
            hwnd.invalidate();
            dialog.release(point)
        }
        WM_KEYDOWN => {
            let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
            let focus = dialog.focus();
            let answer = dialog.key(wparam as u32, shift);
            if dialog.focus() != focus {
                hwnd.invalidate();
            }
            answer
        }
        WM_CLOSE => Some(dialog.cancelled()),
        _ => return unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) },
    };
    if let Some(answer) = answer {
        shown.answer = answer;
        unsafe { DestroyWindow(hwnd.0) };
    }
    0
}

/// Debug builds: draws the dialog as WM_PAINT does, into a bitmap, for the
/// screenshot check. The dialog has no backbuffer to read, and nothing can be
/// read back from the hidden desktop the check runs on.
#[cfg(debug_assertions)]
fn shot_for_test(dialog: &Dialog, hwnd: Win, number: WPARAM) -> LRESULT {
    let (width, height) = dialog.size();
    let surface = hwnd.measuring(None, |like| Surface::new(like, width, height));
    let Some(surface) = surface else {
        return -1;
    };
    dialog.paint(surface.canvas());
    screenshot::write_shot(&surface, number)
}
