// Drawing through a small interface instead of GDI calls spread over the
// UI, so the Linux and macOS versions can draw the same UI with their own
// backend (docs/port/PLAN.md, Step 1).
//
// The interface has no "selected pen" state: each call says what it draws
// with. `GdiCanvas` is a copyable wrapper around the device context, the
// same size as the HDC callers passed before, and caches brushes so a fill
// costs no more GDI calls than it did.
//
// `font: None` draws with the font already selected in the context. That
// keeps callers that still select fonts themselves working while they move
// over; it goes away by Step 1.4.

use super::*;

/// What every platform's drawing surface offers. Colors are 0x00BBGGRR.
pub(super) trait Canvas: Copy {
    type Font: Copy;
    /// What `save` hands back for `restore`.
    type Saved;

    /// Remembers the clip and drawing state, for `restore`.
    fn save(self) -> Self::Saved;

    /// Puts back the state `save` remembered.
    fn restore(self, saved: Self::Saved);

    /// Narrows the clip to `rect`, until `restore`.
    fn clip(self, rect: RECT);

    /// Draws from here on with (`x`, `y`) where (0, 0) was, until
    /// `restore`. Absolute, not added to an earlier origin.
    fn set_origin(self, x: i32, y: i32);

    /// Whether any of `rect` is inside the clip.
    fn visible(self, rect: RECT) -> bool;

    /// Whether all of `rect` is inside the clip.
    fn fully_visible(self, rect: RECT) -> bool;

    /// Draws `source` (from its top-left, `dest`'s size) over `dest` at
    /// `alpha` (0 = unchanged, 255 = only `source`): the crossfade.
    fn blend(self, dest: RECT, source: Self, alpha: u8);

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

    /// Draws `text` in `color`, wrapped at word breaks to fit `rect`'s width,
    /// from its top left.
    fn wrapped_text(self, rect: RECT, font: Option<Self::Font>, color: u32, text: &str);

    /// Fills `rect` with `color`.
    fn fill(self, rect: RECT, color: u32);

    /// Fills `rect` with `color`, its corners rounded by `radius`
    /// (the ellipse's width and height, as GDI's `RoundRect` takes it).
    fn rounded_fill(self, rect: RECT, radius: i32, color: u32);

    /// Draws `text` with its top left at `x`, `y`, cut off outside `clip`.
    fn text(self, x: i32, y: i32, font: Option<Self::Font>, color: u32, text: &str, clip: RECT);

    /// `text` for text already in UTF-16, as laid-out Markdown keeps it.
    fn text_wide(
        self,
        x: i32,
        y: i32,
        font: Option<Self::Font>,
        color: u32,
        text: &[u16],
        clip: RECT,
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
    fn stroke_rect(self, rect: RECT, color: u32, width: i32);

    /// The dotted outline of `rect`, `width` pixels wide, inside it.
    fn dotted_rect(self, rect: RECT, color: u32, width: i32);

    /// The outline of `rect` with corners rounded by an ellipse `corner`
    /// pixels across, `width` pixels wide (GDI's `RoundRect`).
    fn stroke_round_rect(self, rect: RECT, corner: i32, color: u32, width: i32);

    /// The outline of the ellipse inside `rect`, `width` pixels wide.
    fn stroke_ellipse(self, rect: RECT, color: u32, width: i32);

    /// The ellipse inside `rect`, filled with `fill` and outlined with
    /// `stroke` (color, width), either of which may be left out.
    fn ellipse(self, rect: RECT, fill: Option<u32>, stroke: Option<(u32, i32)>);

    /// The polygon through `points`, filled and outlined as `ellipse`.
    fn shape(self, points: &[POINT], fill: Option<u32>, stroke: Option<(u32, i32)>);

    /// The part of the ellipse inside `rect` from the ray through `start`
    /// counterclockwise to the ray through `end` (GDI's `Arc`).
    fn arc(self, rect: RECT, start: (i32, i32), end: (i32, i32), color: u32, width: i32);

    /// The same part as `arc`, closed through the centre, filled and
    /// outlined as `ellipse` (GDI's `Pie`).
    fn pie(
        self,
        rect: RECT,
        start: (i32, i32),
        end: (i32, i32),
        fill: Option<u32>,
        stroke: Option<(u32, i32)>,
    );

    /// Fills the polygon through `points` with `color`, without an outline.
    fn polygon(self, points: &[POINT], color: u32);

    /// The width and height of `text` drawn in one line.
    fn measure(self, font: Option<Self::Font>, text: &str) -> (i32, i32);

    /// `measure` for text already in UTF-16.
    fn measure_wide(self, font: Option<Self::Font>, text: &[u16]) -> (i32, i32);

    /// How wide each start of `text` is: `widths[byte]` for every byte
    /// offset 0..=len (inside a character, the width before it), with a
    /// tab as `tab` spaces. Empty if the backend can't measure.
    fn prefix_widths(self, font: Option<Self::Font>, text: &str, tab: usize) -> Vec<i32>;

    /// The byte length of the longest start of `text` at most `budget`
    /// pixels wide, ending on a whole character.
    fn fitting_prefix(self, font: Option<Self::Font>, text: &str, budget: i32) -> usize;
}

/// What drawing code is handed: the canvas of the platform being built.
/// An alias rather than a generic, so it costs nothing and needs no type
/// parameters through the UI.
pub(super) type Dc = GdiCanvas;

/// Runs `f` with a canvas to measure with outside a paint, `font` (if any)
/// being the one `None` measures with. Nothing drawn on it is shown.
pub(super) fn measuring<T>(font: Option<HFONT>, f: impl FnOnce(Dc) -> T) -> T {
    measuring_for(null_mut(), font, f)
}

impl Win {
    /// `measuring`, for the screen this window is on.
    pub(super) fn measuring<T>(self, font: Option<HFONT>, f: impl FnOnce(Dc) -> T) -> T {
        measuring_for(self.0, font, f)
    }
}

fn measuring_for<T>(window: HWND, font: Option<HFONT>, f: impl FnOnce(Dc) -> T) -> T {
    let hdc = GdiCanvas(unsafe { GetDC(window) });
    let old = font.map(|font| hdc.swap_font(font));
    let result = f(hdc);
    if let Some(old) = old {
        hdc.use_font(old);
    }
    unsafe { ReleaseDC(window, hdc.0) };
    result
}

/// The Windows canvas: GDI on a device context, usually the backbuffer's.
#[derive(Clone, Copy)]
pub(super) struct GdiCanvas(pub(super) HDC);

/// Up to this many solid brushes stay alive for reuse. A theme uses a few
/// dozen colors; blends and hover tints add more, so the oldest go first.
const BRUSH_CACHE: usize = 64;

/// A cached pen: its color, width, and whether it is dotted.
type PenKey = (u32, i32, bool);

thread_local! {
    static BRUSHES: RefCell<Vec<(u32, HBRUSH)>> = const { RefCell::new(Vec::new()) };
    static PENS: RefCell<Vec<(PenKey, HPEN)>> = const { RefCell::new(Vec::new()) };
}

/// Up to this many solid pens stay alive for reuse; lines use few colors.
const PEN_CACHE: usize = 16;

/// A solid pen of `color`, `width` pixels wide, kept like `brush` keeps
/// brushes. Selected only within one call.
fn pen(color: u32, width: i32) -> HPEN {
    styled_pen(color, width, false)
}

/// `pen`, or a dotted one when `dotted`.
fn styled_pen(color: u32, width: i32, dotted: bool) -> HPEN {
    let key = (color, width, dotted);
    PENS.with(|cell| {
        let mut pens = cell.borrow_mut();
        if let Some(&(_, pen)) = pens.iter().find(|(cached, _)| *cached == key) {
            return pen;
        }
        if pens.len() >= PEN_CACHE {
            let (_, oldest) = pens.remove(0);
            unsafe { DeleteObject(oldest) };
        }
        let style = if dotted { PS_DOT } else { PS_SOLID };
        let pen = unsafe { CreatePen(style, width, color) };
        // A failed pen (GDI out of handles) is not kept, so a later paint
        // tries again.
        if !pen.is_null() {
            pens.push((key, pen));
        }
        pen
    })
}

/// A solid brush of `color`, kept for the next fill of the same color.
/// Never selected into a context outside one call, so a brush pushed out
/// of the cache can be deleted at once.
fn brush(color: u32) -> HBRUSH {
    BRUSHES.with(|cell| {
        let mut brushes = cell.borrow_mut();
        if let Some(&(_, brush)) = brushes.iter().find(|(c, _)| *c == color) {
            return brush;
        }
        if brushes.len() >= BRUSH_CACHE {
            let (_, oldest) = brushes.remove(0);
            unsafe { DeleteObject(oldest) };
        }
        let brush = unsafe { CreateSolidBrush(color) };
        if !brush.is_null() {
            brushes.push((color, brush));
        }
        brush
    })
}

impl GdiCanvas {
    /// Runs `draw` with a `color` pen `width` wide and no fill selected,
    /// then puts the previous pen and brush back.
    fn with_pen(self, color: u32, width: i32, draw: impl FnOnce()) {
        unsafe {
            let old_pen = SelectObject(self.0, pen(color, width));
            let old_brush = SelectObject(self.0, GetStockObject(NULL_BRUSH));
            draw();
            SelectObject(self.0, old_brush);
            SelectObject(self.0, old_pen);
        }
    }

    /// Runs `draw` with a `fill` brush (or none) and a `stroke` pen (or
    /// none) selected, then puts the previous pen and brush back.
    fn with_paint(self, fill: Option<u32>, stroke: Option<(u32, i32)>, draw: impl FnOnce()) {
        unsafe {
            let brush = match fill {
                Some(color) => brush(color),
                None => GetStockObject(NULL_BRUSH),
            };
            let pen = match stroke {
                Some((color, width)) => pen(color, width),
                None => GetStockObject(NULL_PEN),
            };
            let old_brush = SelectObject(self.0, brush);
            let old_pen = SelectObject(self.0, pen);
            draw();
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
        }
    }

    /// Runs `draw` with `font` selected, then puts the previous font back.
    fn with_font<T>(self, font: Option<HFONT>, draw: impl FnOnce() -> T) -> T {
        match font {
            None => draw(),
            Some(font) => unsafe {
                let previous = SelectObject(self.0, font);
                let result = draw();
                SelectObject(self.0, previous);
                result
            },
        }
    }
}

impl Canvas for GdiCanvas {
    type Font = HFONT;
    type Saved = i32;

    fn save(self) -> i32 {
        unsafe { SaveDC(self.0) }
    }

    fn restore(self, saved: i32) {
        unsafe { RestoreDC(self.0, saved) };
    }

    fn clip(self, rect: RECT) {
        unsafe { IntersectClipRect(self.0, rect.left, rect.top, rect.right, rect.bottom) };
    }

    fn set_origin(self, x: i32, y: i32) {
        unsafe { SetViewportOrgEx(self.0, x, y, null_mut()) };
    }

    fn visible(self, rect: RECT) -> bool {
        unsafe { RectVisible(self.0, &rect) != 0 }
    }

    fn blend(self, dest: RECT, source: Self, alpha: u8) {
        let (width, height) = (dest.right - dest.left, dest.bottom - dest.top);
        unsafe {
            AlphaBlend(
                self.0,
                dest.left,
                dest.top,
                width,
                height,
                source.0,
                0,
                0,
                width,
                height,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: 0,
                },
            );
        }
    }

    fn fully_visible(self, rect: RECT) -> bool {
        unsafe {
            let clip = CreateRectRgn(0, 0, 0, 0);
            let wanted = CreateRectRgnIndirect(&rect);
            let whole = match GetClipRgn(self.0, clip) {
                // No clip region: everything is drawn.
                0 => true,
                1 => CombineRgn(wanted, wanted, clip, RGN_DIFF) == NULLREGION,
                _ => false,
            };
            DeleteObject(clip);
            DeleteObject(wanted);
            whole
        }
    }

    fn use_font(self, font: HFONT) {
        unsafe { SelectObject(self.0, font) };
    }

    fn swap_font(self, font: HFONT) -> HFONT {
        unsafe { SelectObject(self.0, font) as HFONT }
    }

    fn letter_spacing(self, pixels: i32) {
        unsafe { SetTextCharacterExtra(self.0, pixels) };
    }

    fn wrapped_height(self, font: Option<HFONT>, text: &str, width: i32) -> i32 {
        let chars: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: 0,
        };
        self.with_font(font, || unsafe {
            DrawTextW(
                self.0,
                chars.as_ptr(),
                chars.len() as i32,
                &mut rect,
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
            );
        });
        rect.bottom
    }

    fn wrapped_text(self, rect: RECT, font: Option<HFONT>, color: u32, text: &str) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        let mut rect = rect;
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            DrawTextW(
                self.0,
                chars.as_ptr(),
                chars.len() as i32,
                &mut rect,
                DT_WORDBREAK | DT_NOPREFIX,
            );
        });
    }

    fn transparent_text(self) {
        unsafe { SetBkMode(self.0, TRANSPARENT as i32) };
    }

    fn fill(self, rect: RECT, color: u32) {
        unsafe { FillRect(self.0, &rect, brush(color)) };
    }

    fn rounded_fill(self, rect: RECT, radius: i32, color: u32) {
        unsafe {
            let old_brush = SelectObject(self.0, brush(color));
            let old_pen = SelectObject(self.0, GetStockObject(NULL_PEN));
            RoundRect(
                self.0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                radius,
                radius,
            );
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
        }
    }

    fn text(self, x: i32, y: i32, font: Option<HFONT>, color: u32, text: &str, clip: RECT) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        self.text_wide(x, y, font, color, &chars, clip);
    }

    fn text_wide(self, x: i32, y: i32, font: Option<HFONT>, color: u32, text: &[u16], clip: RECT) {
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            ExtTextOutW(
                self.0,
                x,
                y,
                ETO_CLIPPED,
                &clip,
                text.as_ptr(),
                text.len() as u32,
                null(),
            );
        });
    }

    fn text_unclipped(self, x: i32, y: i32, font: Option<HFONT>, color: u32, text: &str) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            TextOutW(self.0, x, y, chars.as_ptr(), chars.len() as i32);
        });
    }

    fn line(self, from: (i32, i32), to: (i32, i32), color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            MoveToEx(self.0, from.0, from.1, null_mut());
            LineTo(self.0, to.0, to.1);
        });
    }

    fn polyline(self, points: &[(i32, i32)], color: u32, width: i32) {
        let Some(&(x, y)) = points.first() else {
            return;
        };
        self.with_pen(color, width, || unsafe {
            MoveToEx(self.0, x, y, null_mut());
            for &(x, y) in &points[1..] {
                LineTo(self.0, x, y);
            }
        });
    }

    fn stroke_rect(self, rect: RECT, color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            Rectangle(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn dotted_rect(self, rect: RECT, color: u32, width: i32) {
        unsafe {
            let old_pen = SelectObject(self.0, styled_pen(color, width, true));
            let old_brush = SelectObject(self.0, GetStockObject(NULL_BRUSH));
            Rectangle(self.0, rect.left, rect.top, rect.right, rect.bottom);
            SelectObject(self.0, old_brush);
            SelectObject(self.0, old_pen);
        }
    }

    fn stroke_round_rect(self, rect: RECT, corner: i32, color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            RoundRect(
                self.0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                corner,
                corner,
            );
        });
    }

    fn stroke_ellipse(self, rect: RECT, color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            Ellipse(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn ellipse(self, rect: RECT, fill: Option<u32>, stroke: Option<(u32, i32)>) {
        self.with_paint(fill, stroke, || unsafe {
            Ellipse(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn shape(self, points: &[POINT], fill: Option<u32>, stroke: Option<(u32, i32)>) {
        if points.is_empty() {
            return;
        }
        self.with_paint(fill, stroke, || unsafe {
            Polygon(self.0, points.as_ptr(), points.len() as i32);
        });
    }

    fn arc(self, rect: RECT, start: (i32, i32), end: (i32, i32), color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            Arc(
                self.0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                start.0,
                start.1,
                end.0,
                end.1,
            );
        });
    }

    fn pie(
        self,
        rect: RECT,
        start: (i32, i32),
        end: (i32, i32),
        fill: Option<u32>,
        stroke: Option<(u32, i32)>,
    ) {
        self.with_paint(fill, stroke, || unsafe {
            Pie(
                self.0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                start.0,
                start.1,
                end.0,
                end.1,
            );
        });
    }

    fn polygon(self, points: &[POINT], color: u32) {
        unsafe {
            let old_brush = SelectObject(self.0, brush(color));
            let old_pen = SelectObject(self.0, GetStockObject(NULL_PEN));
            Polygon(self.0, points.as_ptr(), points.len() as i32);
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
        }
    }

    fn measure(self, font: Option<HFONT>, text: &str) -> (i32, i32) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        self.measure_wide(font, &utf16)
    }

    fn measure_wide(self, font: Option<HFONT>, text: &[u16]) -> (i32, i32) {
        let mut size = SIZE::default();
        self.with_font(font, || unsafe {
            GetTextExtentPoint32W(self.0, text.as_ptr(), text.len() as i32, &mut size);
        });
        (size.cx, size.cy)
    }

    fn prefix_widths(self, font: Option<HFONT>, text: &str, tab: usize) -> Vec<i32> {
        let mut units: Vec<u16> = Vec::with_capacity(text.len());
        // For each byte offset, how many UTF-16 units come before it.
        let mut before: Vec<usize> = Vec::with_capacity(text.len() + 1);
        for ch in text.chars() {
            before.extend(std::iter::repeat_n(units.len(), ch.len_utf8()));
            if ch == '\t' {
                units.extend(std::iter::repeat_n(b' ' as u16, tab));
            } else {
                units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
            }
        }
        before.push(units.len());
        if units.is_empty() {
            return before.iter().map(|_| 0).collect();
        }
        let mut extents = vec![0i32; units.len()];
        let mut size = SIZE::default();
        let measured = self.with_font(font, || unsafe {
            GetTextExtentExPointW(
                self.0,
                units.as_ptr(),
                units.len() as i32,
                0,
                null_mut(),
                extents.as_mut_ptr(),
                &mut size,
            )
        });
        if measured == 0 {
            return Vec::new();
        }
        before
            .into_iter()
            .map(|count| if count == 0 { 0 } else { extents[count - 1] })
            .collect()
    }

    fn fitting_prefix(self, font: Option<HFONT>, text: &str, budget: i32) -> usize {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut fit = 0i32;
        let mut size = SIZE::default();
        let measured = self.with_font(font, || unsafe {
            GetTextExtentExPointW(
                self.0,
                utf16.as_ptr(),
                utf16.len() as i32,
                budget.max(0),
                &mut fit,
                null_mut(),
                &mut size,
            )
        });
        if measured == 0 {
            return 0;
        }
        // `fit` counts UTF-16 units; end on the last whole character inside.
        let mut units = 0usize;
        let mut end = 0usize;
        for (byte, ch) in text.char_indices() {
            units += ch.len_utf16();
            if units > fit.max(0) as usize {
                break;
            }
            end = byte + ch.len_utf8();
        }
        end
    }
}
