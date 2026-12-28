//! The window that UI code is handed.
//!
//! Drawing code takes a `Dc` (canvas.rs); everything else takes a `Win`.
//! On Windows it wraps the HWND, at no cost. A call on the raw handle is
//! written `hwnd.0`: what is still Windows-only, for Step 2.4 (window
//! services) to replace.

use super::super::{Cursor, Show, Shown, TitleBar};
use crate::windows_app::events::{Timer, Wake};
use windows_sys::Win32::Foundation::HWND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::windows_app) struct Win(pub(in crate::windows_app) HWND);

use lightline::geometry::Rect;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

// Redraws and timers: what Linux and macOS give their own window handle.
// Each is the one Win32 call it replaces, inlined.
impl Win {
    /// Paints the whole window at the next paint. The background isn't
    /// erased first: every paint covers what it redraws.
    #[inline]
    pub(in crate::windows_app) fn invalidate(self) {
        unsafe { InvalidateRect(self.0, std::ptr::null(), 0) };
    }

    /// Paints `rect` at the next paint, without erasing it first.
    #[inline]
    pub(in crate::windows_app) fn invalidate_rect(self, rect: &Rect) {
        unsafe { InvalidateRect(self.0, rect.win32(), 0) };
    }

    /// The system's part of `set_timer` (timers.rs), which code calls.
    #[inline]
    pub(in crate::windows_app) fn start_timer(self, timer: Timer, ms: u32) {
        unsafe { SetTimer(self.0, timer as usize, ms, None) };
    }

    /// The system's part of `kill_timer` (timers.rs), which code calls.
    #[inline]
    pub(in crate::windows_app) fn stop_timer(self, timer: Timer) {
        unsafe { KillTimer(self.0, timer as usize) };
    }
}

use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_TIMER};

/// Wakes the window from any thread: what background work (workers, LSP and
/// debugger readers, terminals, the file watcher, AI replies) uses to say a
/// result is waiting. It holds only the window's id, never `App`, and can be
/// sent anywhere. On Linux and macOS it becomes the event loop's proxy.
#[derive(Clone, Copy, Debug)]
pub(in crate::windows_app) struct Waker(isize);

impl Waker {
    /// Wakes the window's thread, which then drains that queue. Does nothing
    /// once the window is gone.
    #[inline]
    pub(in crate::windows_app) fn wake(self, wake: Wake) {
        unsafe { PostMessageW(self.0 as HWND, wake.message(), 0, 0) };
    }

    /// Delivers `message` carrying `value` (in WPARAM), such as a dialog's
    /// answer.
    #[inline]
    pub(in crate::windows_app) fn wake_with(self, message: u32, value: usize) {
        unsafe { PostMessageW(self.0 as HWND, message, value, 0) };
    }

    /// Runs `timer`'s work now, on the window's thread.
    #[inline]
    pub(in crate::windows_app) fn wake_timer(self, timer: Timer) {
        unsafe { PostMessageW(self.0 as HWND, WM_TIMER, timer as usize, 0) };
    }
}

impl Win {
    /// A `Waker` for this window, to hand to another thread.
    #[inline]
    pub(in crate::windows_app) fn waker(self) -> Waker {
        Waker(self.0 as isize)
    }
}

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, ReleaseCapture, SetCapture, SetFocus,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZENS, IDC_SIZEWE,
    IsZoomed, LoadCursorW, SetCursor, SetWindowTextW,
};

// The window's size, mouse, focus and title.
impl Win {
    /// The area LightLine draws in, from 0,0, in pixels.
    #[inline]
    pub(in crate::windows_app) fn client_rect(self) -> Rect {
        let mut rect = Rect::default();
        unsafe { GetClientRect(self.0, rect.win32_mut()) };
        rect
    }

    /// Sends the mouse here until `release_mouse`, also when it leaves the
    /// window: what a drag needs.
    #[inline]
    pub(in crate::windows_app) fn capture_mouse(self) {
        unsafe { SetCapture(self.0) };
    }

    #[inline]
    pub(in crate::windows_app) fn release_mouse(self) {
        unsafe { ReleaseCapture() };
    }

    /// Shows this pointer shape until the mouse moves again.
    pub(in crate::windows_app) fn set_cursor(self, cursor: Cursor) {
        let id = match cursor {
            Cursor::Arrow => IDC_ARROW,
            Cursor::Text => IDC_IBEAM,
            Cursor::Hand => IDC_HAND,
            Cursor::ResizeColumn => IDC_SIZEWE,
            Cursor::ResizeRow => IDC_SIZENS,
        };
        unsafe {
            let mut shape = LoadCursorW(std::ptr::null_mut(), id);
            if shape.is_null() {
                shape = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
            }
            SetCursor(shape);
        }
    }

    /// Gives LightLine's window the keyboard, but only while it's the active
    /// window. SetFocus on an inactive window activates it, so a program
    /// starting in Output or a panel opening would otherwise pull the user
    /// away from the app they're in (and a hidden test window would take
    /// their typing).
    pub(in crate::windows_app) fn take_keyboard(self) {
        unsafe {
            if GetForegroundWindow() == self.0 {
                SetFocus(self.0);
            }
        }
    }

    /// Whether the keyboard types into this window now.
    pub(in crate::windows_app) fn has_keyboard(self) -> bool {
        unsafe { GetFocus() == self.0 }
    }

    #[inline]
    /// LightLine draws all of the title bar.
    pub(in crate::windows_app) fn title_bar(self) -> TitleBar {
        TitleBar {
            left: 0,
            buttons: true,
        }
    }

    pub(in crate::windows_app) fn is_maximized(self) -> bool {
        unsafe { IsZoomed(self.0) != 0 }
    }

    /// The title in the taskbar and Alt+Tab.
    pub(in crate::windows_app) fn set_title(self, title: &str) {
        let title = super::sys::wide(title);
        unsafe { SetWindowTextW(self.0, title.as_ptr()) };
    }
}

use lightline::clipboard;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageTime, SW_SHOWNORMAL};

// The desktop around the window.
impl Win {
    /// Opens a web address in the user's browser, or a file in its own app.
    pub(in crate::windows_app) fn open_externally(self, address: &str) {
        let (operation, target) = (super::sys::wide("open"), super::sys::wide(address));
        unsafe {
            ShellExecuteW(
                self.0,
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    /// Shows `path` selected in File Explorer. Started on a thread: the
    /// first start can take a moment.
    pub(in crate::windows_app) fn reveal_file(self, path: &std::path::Path) {
        let path = path.to_string_lossy().into_owned();
        std::thread::spawn(move || {
            let _ = std::process::Command::new("explorer")
                .args(["/select,", &path])
                .spawn();
        });
    }

    /// Shows a folder in Explorer.
    pub(in crate::windows_app) fn open_folder(self, folder: &std::path::Path) {
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            let _ = std::process::Command::new("explorer").arg(folder).spawn();
        });
    }

    /// Puts `text` on the clipboard.
    pub(in crate::windows_app) fn copy_text(self, text: &str) -> std::io::Result<()> {
        clipboard::copy(self.0, text)
    }

    /// The clipboard's text, if it holds any.
    pub(in crate::windows_app) fn paste_text(self) -> std::io::Result<Option<String>> {
        clipboard::paste(self.0)
    }

    /// The clipboard's picture as PNG, if it holds one.
    pub(in crate::windows_app) fn paste_image(self) -> std::io::Result<Option<Vec<u8>>> {
        clipboard::paste_image(self.0)
    }

    /// When the message being handled was sent, in milliseconds. It wraps
    /// around, so compare two of them with `wrapping_sub`.
    pub(in crate::windows_app) fn event_time(self) -> i32 {
        unsafe { GetMessageTime() }
    }

    /// The most time between the two presses of a double-click.
    pub(in crate::windows_app) fn double_click_ms(self) -> u32 {
        unsafe { GetDoubleClickTime() }
    }
}

use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, ShowWindow, WM_CLOSE,
};

// The window's state and frame.
impl Win {
    pub(in crate::windows_app) fn minimize(self) {
        unsafe { ShowWindow(self.0, SW_MINIMIZE) };
    }

    /// Fills the screen, or goes back to the size before.
    pub(in crate::windows_app) fn toggle_maximized(self) {
        let state = if self.is_maximized() {
            SW_RESTORE
        } else {
            SW_MAXIMIZE
        };
        unsafe { ShowWindow(self.0, state) };
    }

    #[inline]
    pub(in crate::windows_app) fn is_minimized(self) -> bool {
        unsafe { IsIconic(self.0) != 0 }
    }

    /// Asks the window to close, as its close button does: later, from the
    /// message queue, and after the questions about unsaved files.
    pub(in crate::windows_app) fn request_close(self) {
        unsafe { PostMessageW(self.0, WM_CLOSE, 0, 0) };
    }

    /// The scale of the screen the window is on: 96 is 100%.
    pub(in crate::windows_app) fn dpi(self) -> u32 {
        #[cfg(debug_assertions)]
        if let Some(dpi) = crate::windows_app::screenshot::test_dpi() {
            return dpi;
        }
        unsafe { GetDpiForWindow(self.0) }
    }

    /// Asks to be told once when the mouse leaves the window, so nothing it
    /// was over stays lit.
    pub(in crate::windows_app) fn watch_mouse_leave(self) {
        let mut leave = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.0,
            dwHoverTime: 0,
        };
        unsafe { TrackMouseEvent(&mut leave) };
    }

    /// Paints what is waiting to be painted before going on.
    #[cfg(debug_assertions)]
    pub(in crate::windows_app) fn paint_now(self) {
        unsafe { windows_sys::Win32::Graphics::Gdi::UpdateWindow(self.0) };
    }

    /// Whether the system draws the window's edges dark or light.
    pub(in crate::windows_app) fn set_dark_frame(self, dark: bool) {
        let dark = i32::from(dark);
        unsafe {
            DwmSetWindowAttribute(
                self.0,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            )
        };
    }
}

/// Posted by `Win::show_asked`; window.rs then shows what App asked for.
pub(in crate::windows_app) const SHOW_ASKED_MESSAGE: u32 = WM_APP + 15;

impl Win {
    /// Asks to be told, once the current message is handled, to show the file
    /// dialog or menu App has ready (`App::take_show`): by then App is free,
    /// so the window goes on painting behind it.
    pub(in crate::windows_app) fn show_asked(self) {
        self.waker().wake_with(SHOW_ASKED_MESSAGE, 0);
    }

    /// Shows a file dialog or a menu until the user is done with it.
    pub(in crate::windows_app) fn show(self, show: &Show) -> Shown {
        match show {
            Show::Pick(pick) => Shown::Picked(self.pick(pick)),
            Show::Popup(popup) => Shown::Chosen(self.popup_menu(popup)),
        }
    }
}
