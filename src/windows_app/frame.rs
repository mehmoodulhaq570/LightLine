//! One paint's frame, as drawing code sees it.
//!
//! `App::paint` (render/editor.rs) does the platform's part of a paint:
//! begin it, keep the backbuffer, clip to what changed, copy the frame to the
//! screen. `App::draw_frame` draws into a `Frame` and asks it what is being
//! redrawn, never the window system. On Linux and macOS the same frame comes
//! from the backend's damage rects.

use super::*;

/// One frame to draw.
pub(super) struct Frame {
    /// The backbuffer, clipped to what is being redrawn.
    pub(super) c: Dc,
    /// The whole client area.
    pub(super) window: Rect,
    /// The bounding box of what is being redrawn.
    pub(super) dirty: Rect,
    /// What is being redrawn, when known more exactly than `dirty`.
    pub(super) update: UpdateArea,
}

/// The area a paint redraws, on Windows the update region. Unknown (a full
/// frame, or a new backbuffer) means only `Frame::dirty` is known.
#[derive(Clone, Copy)]
pub(super) struct UpdateArea(pub(super) HRGN);

impl UpdateArea {
    pub(super) fn is_known(self) -> bool {
        !self.0.is_null()
    }

    /// Whether all of it lies inside `areas`. Only for a known area.
    pub(super) fn within(self, areas: &[Rect]) -> bool {
        region_within(self.0, areas)
    }
}

// Whether all of `region` lies inside `areas`.
fn region_within(region: HRGN, areas: &[Rect]) -> bool {
    unsafe {
        let allowed = CreateRectRgn(0, 0, 0, 0);
        let outside = CreateRectRgn(0, 0, 0, 0);
        if allowed.is_null() || outside.is_null() {
            DeleteObject(allowed);
            DeleteObject(outside);
            return false;
        }
        for area in areas {
            let part = CreateRectRgnIndirect(area.win32());
            CombineRgn(allowed, allowed, part, RGN_OR);
            DeleteObject(part);
        }
        let left_over = CombineRgn(outside, region, allowed, RGN_DIFF);
        DeleteObject(allowed);
        DeleteObject(outside);
        left_over == NULLREGION
    }
}
