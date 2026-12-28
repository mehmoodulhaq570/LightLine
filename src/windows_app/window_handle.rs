//! The window that UI code is handed.
//!
//! Drawing code takes a `Dc` (canvas.rs); everything else takes a `Win`.
//! On Windows it wraps the HWND, at no cost. A call on the raw handle is
//! written `hwnd.0`: what is still Windows-only, for Step 2.2 (redraws,
//! timers, wakeups) and Step 2.4 (window services) to replace.

use windows_sys::Win32::Foundation::HWND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Win(pub(super) HWND);
