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

    /// Fills `rect` with `color`.
    fn fill(self, rect: RECT, color: u32);

    /// Fills `rect` with `color`, its corners rounded by `radius`
    /// (the ellipse's width and height, as GDI's `RoundRect` takes it).
    fn rounded_fill(self, rect: RECT, radius: i32, color: u32);

    /// Draws `text` with its top left at `x`, `y`, cut off outside `clip`.
    fn text(self, x: i32, y: i32, font: Option<Self::Font>, color: u32, text: &str, clip: RECT);

    /// The width and height of `text` drawn in one line.
    fn measure(self, font: Option<Self::Font>, text: &str) -> (i32, i32);

    /// How wide each start of `text` is: `widths[byte]` for every byte
    /// offset 0..=len (inside a character, the width before it), with a
    /// tab as `tab` spaces. Empty if the backend can't measure.
    fn prefix_widths(self, font: Option<Self::Font>, text: &str, tab: usize) -> Vec<i32>;

    /// The byte length of the longest start of `text` at most `budget`
    /// pixels wide, ending on a whole character.
    fn fitting_prefix(self, font: Option<Self::Font>, text: &str, budget: i32) -> usize;
}

/// The Windows canvas: GDI on a device context, usually the backbuffer's.
#[derive(Clone, Copy)]
pub(super) struct GdiCanvas(pub(super) HDC);

/// Up to this many solid brushes stay alive for reuse. A theme uses a few
/// dozen colors; blends and hover tints add more, so the oldest go first.
const BRUSH_CACHE: usize = 64;

thread_local! {
    static BRUSHES: RefCell<Vec<(u32, HBRUSH)>> = const { RefCell::new(Vec::new()) };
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
        brushes.push((color, brush));
        brush
    })
}

impl GdiCanvas {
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
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            ExtTextOutW(
                self.0,
                x,
                y,
                ETO_CLIPPED,
                &clip,
                chars.as_ptr(),
                chars.len() as u32,
                null(),
            );
        });
    }

    fn measure(self, font: Option<HFONT>, text: &str) -> (i32, i32) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        self.with_font(font, || unsafe {
            GetTextExtentPoint32W(self.0, utf16.as_ptr(), utf16.len() as i32, &mut size);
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
