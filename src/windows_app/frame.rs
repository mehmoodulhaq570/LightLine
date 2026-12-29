//! One paint's frame, as drawing code sees it.
//!
//! `App::paint` (render/editor.rs) keeps the backbuffer and has the platform's
//! `Paint` begin a paint, clip to what changed and copy the frame to the
//! screen. `App::draw_frame` draws into a `Frame` and asks it what is being
//! redrawn, never the window system.

use super::*;

/// One frame to draw.
pub(super) struct Frame<'a> {
    /// The backbuffer, clipped to what is being redrawn.
    pub(super) c: Dc,
    /// The whole client area.
    pub(super) window: Rect,
    /// The bounding box of what is being redrawn.
    pub(super) dirty: Rect,
    /// What is being redrawn, when known more exactly than `dirty`.
    pub(super) update: Option<&'a Damage>,
}
