//! What every platform's drawing surface offers. LightLine's UI draws only
//! through this, so the Linux and macOS versions draw the same UI with their
//! own backend (docs/port/PLAN.md, Step 1).
//!
//! The interface has no "selected pen" state: each call says what it draws
//! with. `font: None` means the font set with `use_font`.

use crate::geometry::{Point, Rect};

/// What every platform's drawing surface offers. Colors are 0x00BBGGRR.
pub trait Canvas: Copy {
    type Font: Copy;
    /// What `save` hands back for `restore`.
    type Saved;

    /// Remembers the clip and drawing state, for `restore`.
    fn save(self) -> Self::Saved;

    /// Puts back the state `save` remembered.
    fn restore(self, saved: Self::Saved);

    /// Narrows the clip to `rect`, until `restore`.
    fn clip(self, rect: Rect);

    /// Draws from here on with (`x`, `y`) where (0, 0) was, until
    /// `restore`. Absolute, not added to an earlier origin.
    fn set_origin(self, x: i32, y: i32);

    /// Whether any of `rect` is inside the clip.
    fn visible(self, rect: Rect) -> bool;

    /// Whether all of `rect` is inside the clip.
    fn fully_visible(self, rect: Rect) -> bool;

    /// The smallest rectangle around the clip: what this paint can reach.
    fn clip_bounds(self) -> Rect;

    /// Draws `source` (from its top-left, `dest`'s size) over `dest` at
    /// `alpha` (0 = unchanged, 255 = only `source`): the crossfade.
    fn blend(self, dest: Rect, source: Self, alpha: u8);

    /// Makes `font` the one `None` draws and measures with. A bridge for
    /// callers that still pass `None`; it goes away by Step 1.4.
    fn use_font(self, font: Self::Font);

    /// Like `use_font`, and returns the font it replaced so a caller can
    /// put it back with `use_font`.
    fn swap_font(self, font: Self::Font) -> Self::Font;

    /// Text no longer fills its background. A bridge like `use_font`: the
    /// other backends draw text over what is there anyway.
    fn transparent_text(self);

    /// Adds `pixels` between letters of the text drawn from here on, until
    /// set back to 0.
    fn letter_spacing(self, pixels: i32);

    /// The height `text` takes in `font` when wrapped at word breaks to
    /// `width` pixels.
    fn wrapped_height(self, font: Option<Self::Font>, text: &str, width: i32) -> i32;

    /// Draws one line of `text` halfway down `rect`: from its left edge, cut
    /// with "..." where it doesn't fit, or `centered` across it and not cut.
    fn label(self, rect: Rect, font: Option<Self::Font>, color: u32, text: &str, centered: bool) {
        let room = rect.right - rect.left;
        let (mut width, height) = self.measure(font, text);
        let mut text = std::borrow::Cow::Borrowed(text);
        if width > room && !centered {
            let dots = self.measure(font, "...").0;
            let end = self.fitting_prefix(font, &text, room - dots);
            text = format!("{}...", &text[..end]).into();
            width = room;
        }
        let x = if centered { (room - width) / 2 } else { 0 };
        let y = (rect.bottom - rect.top - height) / 2;
        self.text(rect.left + x, rect.top + y, font, color, &text, rect);
    }

    /// Draws `text` in `color`, wrapped at word breaks to fit `rect`'s width,
    /// from its top left.
    fn wrapped_text(self, rect: Rect, font: Option<Self::Font>, color: u32, text: &str);

    /// Fills `rect` with `color`.
    fn fill(self, rect: Rect, color: u32);

    /// Fills `rect` with `color`, its corners rounded by `radius`
    /// (the ellipse's width and height, as GDI's `RoundRect` takes it).
    fn rounded_fill(self, rect: Rect, radius: i32, color: u32);

    /// Fills `rect` from `top` to `bottom` color, its corners rounded as
    /// `rounded_fill`'s.
    fn gradient(self, rect: Rect, radius: i32, top: u32, bottom: u32);

    /// Puts `pixels` (0x00RRGGBB, rows of `width`) with their top left at
    /// `x`, `y`.
    fn pixels(self, x: i32, y: i32, width: i32, pixels: &[u32]);

    /// Draws `text` with its top left at `x`, `y`, cut off outside `clip`.
    fn text(self, x: i32, y: i32, font: Option<Self::Font>, color: u32, text: &str, clip: Rect);

    /// `text` for text already in UTF-16, as laid-out Markdown keeps it.
    fn text_wide(
        self,
        x: i32,
        y: i32,
        font: Option<Self::Font>,
        color: u32,
        text: &[u16],
        clip: Rect,
    );

    /// Draws `text` with its top left at `x`, `y`, cut off only by the clip.
    fn text_unclipped(self, x: i32, y: i32, font: Option<Self::Font>, color: u32, text: &str);

    /// A line from `from` to `to`, `width` pixels wide, without its last
    /// pixel (as GDI's `LineTo` draws it).
    fn line(self, from: (i32, i32), to: (i32, i32), color: u32, width: i32);

    /// Joined lines through `points`, `width` pixels wide, without the last
    /// pixel (as GDI's `Polyline` draws it).
    fn polyline(self, points: &[(i32, i32)], color: u32, width: i32);

    /// The outline of `rect`, `width` pixels wide, inside it.
    fn stroke_rect(self, rect: Rect, color: u32, width: i32);

    /// The dotted outline of `rect`, `width` pixels wide, inside it.
    fn dotted_rect(self, rect: Rect, color: u32, width: i32);

    /// The outline of `rect` with corners rounded by an ellipse `corner`
    /// pixels across, `width` pixels wide (GDI's `RoundRect`).
    fn stroke_round_rect(self, rect: Rect, corner: i32, color: u32, width: i32);

    /// The outline of the ellipse inside `rect`, `width` pixels wide.
    fn stroke_ellipse(self, rect: Rect, color: u32, width: i32);

    /// The ellipse inside `rect`, filled with `fill` and outlined with
    /// `stroke` (color, width), either of which may be left out.
    fn ellipse(self, rect: Rect, fill: Option<u32>, stroke: Option<(u32, i32)>);

    /// The polygon through `points`, filled and outlined as `ellipse`.
    fn shape(self, points: &[Point], fill: Option<u32>, stroke: Option<(u32, i32)>);

    /// The part of the ellipse inside `rect` from the ray through `start`
    /// counterclockwise to the ray through `end` (GDI's `Arc`).
    fn arc(self, rect: Rect, start: (i32, i32), end: (i32, i32), color: u32, width: i32);

    /// The same part as `arc`, closed through the centre, filled and
    /// outlined as `ellipse` (GDI's `Pie`).
    fn pie(
        self,
        rect: Rect,
        start: (i32, i32),
        end: (i32, i32),
        fill: Option<u32>,
        stroke: Option<(u32, i32)>,
    );

    /// Fills the polygon through `points` with `color`, without an outline.
    fn polygon(self, points: &[Point], color: u32);

    /// The width and height of `text` drawn in one line.
    fn measure(self, font: Option<Self::Font>, text: &str) -> (i32, i32);

    /// `measure` for text already in UTF-16.
    fn measure_wide(self, font: Option<Self::Font>, text: &[u16]) -> (i32, i32);

    /// How wide `text` is up to and including each of its UTF-16 units.
    fn unit_widths(self, font: Option<Self::Font>, text: &[u16]) -> Vec<i32>;

    /// How wide each start of `text` is: `widths[byte]` for every byte
    /// offset 0..=len (inside a character, the width before it), with a
    /// tab as `tab` spaces. Empty if the backend can't measure.
    fn prefix_widths(self, font: Option<Self::Font>, text: &str, tab: usize) -> Vec<i32>;

    /// The byte length of the longest start of `text` at most `budget`
    /// pixels wide, ending on a whole character.
    fn fitting_prefix(self, font: Option<Self::Font>, text: &str, budget: i32) -> usize;
}
