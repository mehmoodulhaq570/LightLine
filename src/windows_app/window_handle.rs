//! The window that UI code is handed.
//!
//! Drawing code takes a `Dc` (canvas.rs); everything else takes a `Win`.
//! On Windows it wraps the HWND, at no cost. A call on the raw handle is
//! written `hwnd.0`: what is still Windows-only, for Step 2.2 (redraws,
//! timers, wakeups) and Step 2.4 (window services) to replace.

use windows_sys::Win32::Foundation::HWND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win(pub(super) HWND);

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

// Redraws and timers: what Linux and macOS give their own window handle.
// Each is the one Win32 call it replaces, inlined.
impl Win {
    /// Paints the whole window at the next paint. The background isn't
    /// erased first: every paint covers what it redraws.
    #[inline]
    pub(super) fn invalidate(self) {
        unsafe { InvalidateRect(self.0, std::ptr::null(), 0) };
    }

    /// Paints `rect` at the next paint, without erasing it first.
    #[inline]
    pub(super) fn invalidate_rect(self, rect: &RECT) {
        unsafe { InvalidateRect(self.0, rect, 0) };
    }

    /// Starts (or restarts) timer `id`, due every `ms` milliseconds until
    /// `kill_timer`. Only for something that is moving or waiting: LightLine
    /// never keeps a timer running while idle.
    #[inline]
    pub(super) fn set_timer(self, id: usize, ms: u32) {
        unsafe { SetTimer(self.0, id, ms, None) };
    }

    #[inline]
    pub(super) fn kill_timer(self, id: usize) {
        unsafe { KillTimer(self.0, id) };
    }
}

use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_TIMER};

/// Wakes the window from any thread: what background work (workers, LSP and
/// debugger readers, terminals, the file watcher, AI replies) uses to say a
/// result is waiting. It holds only the window's id, never `App`, and can be
/// sent anywhere. On Linux and macOS it becomes the event loop's proxy.
#[derive(Clone, Copy, Debug)]
pub(super) struct Waker(isize);

impl Waker {
    /// Delivers `message` (one of the `WM_APP+n` event messages) to the
    /// window's thread, which then drains its queue. Does nothing once the
    /// window is gone.
    #[inline]
    pub(super) fn wake(self, message: u32) {
        unsafe { PostMessageW(self.0 as HWND, message, 0, 0) };
    }

    /// Delivers `message` carrying `value` (in WPARAM), such as a dialog's
    /// answer.
    #[inline]
    pub(super) fn wake_with(self, message: u32, value: usize) {
        unsafe { PostMessageW(self.0 as HWND, message, value, 0) };
    }

    /// Runs timer `id`'s work now, on the window's thread.
    #[inline]
    pub(super) fn wake_timer(self, id: usize) {
        unsafe { PostMessageW(self.0 as HWND, WM_TIMER, id, 0) };
    }
}

impl Win {
    /// A `Waker` for this window, to hand to another thread.
    #[inline]
    pub(super) fn waker(self) -> Waker {
        Waker(self.0 as isize)
    }
}
