//! Screen readers: nothing yet. AccessKit's adapter for winit comes later
//! (docs/port/STEP3.md, part C); it is attached before the window is shown.

pub(in crate::windows_app) fn focus_changed(_focused: bool) {}
