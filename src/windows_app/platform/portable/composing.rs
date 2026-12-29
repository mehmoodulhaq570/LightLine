//! Text that is being composed: what an input method (Chinese, Japanese,
//! Korean) or a dead key has so far, before it's typed. It's shown at the
//! caret, over the frame, with pixels of its own, so `App` never sees it.

use super::overlay::copy_over;
use super::present::surface;
use crate::windows_app::platform::{Canvas, FontHandle, Surface, measuring};
use lightline::geometry::Rect;

pub(super) struct Composing {
    /// Where it is in the window.
    pub(super) rect: Rect,
    /// The caret it was placed at, and what it shows, to place it again when
    /// a paint moves the caret.
    pub(super) at: Rect,
    pub(super) text: String,
    pub(super) cursor: Option<usize>,
    pixels: Surface,
}

/// How it's drawn.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) font: FontHandle,
    pub(super) text: u32,
    pub(super) background: u32,
    /// How thick the line under it and its caret are.
    pub(super) line: i32,
}

impl Composing {
    /// `text` at the caret `at` of `window`, with its own caret before byte
    /// `cursor`. None without pixels for it.
    pub(super) fn new(
        text: &str,
        cursor: Option<usize>,
        at: Rect,
        window: Rect,
        look: Look,
    ) -> Option<Self> {
        let before = cursor.and_then(|cursor| text.get(..cursor));
        let ((width, height), caret) = measuring(Some(look.font), |canvas| {
            (
                canvas.measure(None, text),
                before.map(|before| canvas.measure(None, before).0),
            )
        });
        let width = width + look.line;
        let height = height.max(at.bottom - at.top) + look.line;
        let left = at.left.min(window.right - width).max(0);
        let top = at.top.min(window.bottom - height).max(0);
        let pixels = surface(width, height)?;
        let whole = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let canvas = pixels.canvas();
        canvas.fill(whole, look.background);
        let (_, text_height) = canvas.measure(Some(look.font), text);
        let text_top = (height - look.line - text_height) / 2;
        canvas.text(0, text_top, Some(look.font), look.text, text, whole);
        canvas.fill(
            Rect {
                top: height - look.line,
                ..whole
            },
            look.text,
        );
        if let Some(caret) = caret {
            canvas.fill(
                Rect {
                    left: caret,
                    right: caret + look.line,
                    ..whole
                },
                look.text,
            );
        }
        Some(Self {
            rect: Rect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            at,
            text: text.to_owned(),
            cursor,
            pixels,
        })
    }

    /// Copies what of it lies in `area` of the window into `target`.
    pub(super) fn copy_to(&self, area: Rect, target: &mut [u32], stride: usize, window: Rect) {
        copy_over(&self.pixels, self.rect, area, (target, stride), window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_app::platform::{Face, make_font};

    #[test]
    fn it_stays_in_the_window_and_covers_the_caret() {
        let look = Look {
            font: make_font(Face::Ui, 14, 400, false),
            text: 0,
            background: 0xFF_FFFF,
            line: 1,
        };
        let window = Rect {
            left: 0,
            top: 0,
            right: 300,
            bottom: 200,
        };
        let at = |left, top| Rect {
            left,
            top,
            right: left + 2,
            bottom: top + 20,
        };
        let shown = Composing::new("にほん", Some(3), at(40, 50), window, look).unwrap();
        assert_eq!((shown.rect.left, shown.rect.top), (40, 50));
        assert!(shown.rect.bottom > 70);
        let corner = Composing::new("にほん", None, at(298, 190), window, look).unwrap();
        assert_eq!(corner.rect.right, 300);
        assert_eq!(corner.rect.bottom, 200);
        // A cursor inside a character is no reason to fail.
        assert!(Composing::new("に", Some(1), at(0, 0), window, look).is_some());
    }
}
