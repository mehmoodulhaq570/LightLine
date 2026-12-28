//! Pixels in memory: the backbuffer, and pictures of it for the crossfades.

use super::canvas::Dc;
use lightline::geometry::Rect;
use lightline::skia_canvas;

pub(in crate::windows_app) struct Surface(skia_canvas::Surface);

impl Surface {
    /// A surface, `None` without a size. All have the same pixel format, so
    /// `_like` is only for Windows.
    pub(in crate::windows_app) fn new(_like: Dc, width: i32, height: i32) -> Option<Self> {
        skia_canvas::Surface::new(width, height).map(Self)
    }

    pub(in crate::windows_app) fn canvas(&self) -> Dc {
        self.0.canvas()
    }

    pub(in crate::windows_app) fn width(&self) -> i32 {
        self.0.width()
    }

    pub(in crate::windows_app) fn height(&self) -> i32 {
        self.0.height()
    }

    /// Moves what is `shift` above `to` into it (below, for a negative one),
    /// as a scroll does.
    pub(in crate::windows_app) fn move_rows(&self, to: Rect, shift: i32) {
        self.0.move_rows(to, shift);
    }

    /// Copies `area` of another canvas so its top left lands on `to`.
    pub(in crate::windows_app) fn copy_from(&self, source: Dc, area: Rect, to: (i32, i32)) {
        self.0.copy_from(source, area, to);
    }
}
