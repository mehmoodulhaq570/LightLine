//! LightLine's own input state, separate from how a platform reports it.
//!
//! The window layer (`window.rs` on Windows) fills these in as each input
//! message arrives; the handlers in `input.rs` and the rest read them and
//! never ask the operating system. A platform without a "what is held now"
//! query (winit, AppKit) tracks the same state from its modifier events.

/// Ctrl, Shift and Alt as they were when the input being handled arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Modifiers {
    pub(super) ctrl: bool,
    pub(super) shift: bool,
    pub(super) alt: bool,
}
