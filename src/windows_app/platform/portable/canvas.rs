//! Drawing goes to LightLine's own backend (`lightline::skia_canvas`).

use super::Win;
use super::fonts::FontHandle;
pub(in crate::windows_app) use lightline::canvas::Canvas;
pub(in crate::windows_app) use lightline::skia_canvas::measuring;

/// What drawing code is handed: the canvas of the platform being built.
pub(in crate::windows_app) type Dc = lightline::skia_canvas::SkiaCanvas;

impl Win {
    /// `measuring`, for the screen this window is on: text is as wide on
    /// any of them.
    pub(in crate::windows_app) fn measuring<T>(
        self,
        font: Option<FontHandle>,
        f: impl FnOnce(Dc) -> T,
    ) -> T {
        measuring(font, f)
    }
}
