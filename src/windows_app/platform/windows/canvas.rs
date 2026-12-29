// The Windows side of drawing: `GdiCanvas` draws what `lightline::canvas`
// describes with GDI. It is a copyable wrapper around the device context, the
// same size as an HDC, and caches brushes so a fill costs no more GDI calls
// than one made by hand.

use super::sys::*;
use crate::windows_app::*;
pub(in crate::windows_app) use lightline::canvas::Canvas;

/// What drawing code is handed: the canvas of the platform being built.
/// An alias rather than a generic, so it costs nothing and needs no type
/// parameters through the UI.
pub(in crate::windows_app) type Dc = GdiCanvas;

/// Runs `f` with a canvas to measure with outside a paint, `font` (if any)
/// being the one `None` measures with. Nothing drawn on it is shown.
pub(in crate::windows_app) fn measuring<T>(font: Option<HFONT>, f: impl FnOnce(Dc) -> T) -> T {
    measuring_for(null_mut(), font, f)
}

impl Win {
    /// `measuring`, for the screen this window is on.
    pub(in crate::windows_app) fn measuring<T>(
        self,
        font: Option<HFONT>,
        f: impl FnOnce(Dc) -> T,
    ) -> T {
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
pub(in crate::windows_app) struct GdiCanvas(pub(in crate::windows_app) HDC);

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

    fn clip(self, rect: Rect) {
        unsafe { IntersectClipRect(self.0, rect.left, rect.top, rect.right, rect.bottom) };
    }

    fn set_origin(self, x: i32, y: i32) {
        unsafe { SetViewportOrgEx(self.0, x, y, null_mut()) };
    }

    fn visible(self, rect: Rect) -> bool {
        unsafe { RectVisible(self.0, rect.win32()) != 0 }
    }

    fn clip_bounds(self) -> Rect {
        let mut bounds = Rect::default();
        unsafe { GetClipBox(self.0, bounds.win32_mut()) };
        bounds
    }

    fn blend(self, dest: Rect, source: Self, alpha: u8) {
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

    fn fully_visible(self, rect: Rect) -> bool {
        unsafe {
            let clip = CreateRectRgn(0, 0, 0, 0);
            let wanted = CreateRectRgnIndirect(rect.win32());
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
        let mut rect = Rect {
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
                rect.win32_mut(),
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
            );
        });
        rect.bottom
    }

    // DrawTextW, unlike ExtTextOutW, moves pairs such as "Ye" closer together.
    fn label(self, rect: Rect, font: Option<HFONT>, color: u32, text: &str, centered: bool) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        let mut rect = rect;
        let place = if centered {
            DT_CENTER
        } else {
            DT_LEFT | DT_END_ELLIPSIS
        };
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            DrawTextW(
                self.0,
                chars.as_ptr(),
                chars.len() as i32,
                rect.win32_mut(),
                place | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        });
    }

    fn wrapped_text(self, rect: Rect, font: Option<HFONT>, color: u32, text: &str) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        let mut rect = rect;
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            DrawTextW(
                self.0,
                chars.as_ptr(),
                chars.len() as i32,
                rect.win32_mut(),
                DT_WORDBREAK | DT_NOPREFIX,
            );
        });
    }

    fn transparent_text(self) {
        unsafe { SetBkMode(self.0, TRANSPARENT as i32) };
    }

    fn fill(self, rect: Rect, color: u32) {
        unsafe { FillRect(self.0, rect.win32(), brush(color)) };
    }

    fn rounded_fill(self, rect: Rect, radius: i32, color: u32) {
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

    // GradientFill only paints rectangles, so the rounded corners come from
    // clipping to a round-rect region for the duration of the fill.
    fn gradient(self, rect: Rect, radius: i32, top: u32, bottom: u32) {
        // Colors pack as 0x00BBGGRR; TRIVERTEX wants 16-bit channels.
        let vertex = |x, y, color: u32| TRIVERTEX {
            x,
            y,
            Red: (color & 0xff) as u16 * 257,
            Green: ((color >> 8) & 0xff) as u16 * 257,
            Blue: ((color >> 16) & 0xff) as u16 * 257,
            Alpha: 0,
        };
        let vertices = [
            vertex(rect.left, rect.top, top),
            vertex(rect.right, rect.bottom, bottom),
        ];
        let mesh = GRADIENT_RECT {
            UpperLeft: 0,
            LowerRight: 1,
        };
        unsafe {
            let region = CreateRoundRectRgn(
                rect.left,
                rect.top,
                rect.right + 1,
                rect.bottom + 1,
                radius,
                radius,
            );
            if region.is_null() {
                self.fill(rect, top);
                return;
            }
            // Within whatever clip is already set (the part of the window
            // being repainted, an enclosing card), and put back afterwards:
            // replacing the clip, then clearing it, left the rest of the
            // frame unclipped.
            let saved = SaveDC(self.0);
            ExtSelectClipRgn(self.0, region, RGN_AND);
            GradientFill(
                self.0,
                vertices.as_ptr(),
                vertices.len() as u32,
                std::ptr::from_ref(&mesh).cast(),
                1,
                GRADIENT_FILL_RECT_V,
            );
            RestoreDC(self.0, saved);
            DeleteObject(region);
        }
    }

    fn pixels(self, x: i32, y: i32, width: i32, pixels: &[u32]) {
        if width <= 0 {
            return;
        }
        let rows = pixels.len() as i32 / width;
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -rows;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            SetDIBitsToDevice(
                self.0,
                x,
                y,
                width as u32,
                rows as u32,
                0,
                0,
                0,
                rows as u32,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
        }
    }

    fn text(self, x: i32, y: i32, font: Option<HFONT>, color: u32, text: &str, clip: Rect) {
        let chars: Vec<u16> = text.encode_utf16().collect();
        self.text_wide(x, y, font, color, &chars, clip);
    }

    fn text_wide(self, x: i32, y: i32, font: Option<HFONT>, color: u32, text: &[u16], clip: Rect) {
        self.with_font(font, || unsafe {
            SetTextColor(self.0, color);
            ExtTextOutW(
                self.0,
                x,
                y,
                ETO_CLIPPED,
                clip.win32(),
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

    fn stroke_rect(self, rect: Rect, color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            Rectangle(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn dotted_rect(self, rect: Rect, color: u32, width: i32) {
        unsafe {
            let old_pen = SelectObject(self.0, styled_pen(color, width, true));
            let old_brush = SelectObject(self.0, GetStockObject(NULL_BRUSH));
            Rectangle(self.0, rect.left, rect.top, rect.right, rect.bottom);
            SelectObject(self.0, old_brush);
            SelectObject(self.0, old_pen);
        }
    }

    fn stroke_round_rect(self, rect: Rect, corner: i32, color: u32, width: i32) {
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

    fn stroke_ellipse(self, rect: Rect, color: u32, width: i32) {
        self.with_pen(color, width, || unsafe {
            Ellipse(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn ellipse(self, rect: Rect, fill: Option<u32>, stroke: Option<(u32, i32)>) {
        self.with_paint(fill, stroke, || unsafe {
            Ellipse(self.0, rect.left, rect.top, rect.right, rect.bottom);
        });
    }

    fn shape(self, points: &[Point], fill: Option<u32>, stroke: Option<(u32, i32)>) {
        if points.is_empty() {
            return;
        }
        self.with_paint(fill, stroke, || unsafe {
            Polygon(self.0, points.as_ptr().cast(), points.len() as i32);
        });
    }

    fn arc(self, rect: Rect, start: (i32, i32), end: (i32, i32), color: u32, width: i32) {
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
        rect: Rect,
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

    fn polygon(self, points: &[Point], color: u32) {
        unsafe {
            let old_brush = SelectObject(self.0, brush(color));
            let old_pen = SelectObject(self.0, GetStockObject(NULL_PEN));
            Polygon(self.0, points.as_ptr().cast(), points.len() as i32);
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
        }
    }

    fn measure(self, font: Option<HFONT>, text: &str) -> (i32, i32) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        self.measure_wide(font, &utf16)
    }

    fn measure_wide(self, font: Option<HFONT>, text: &[u16]) -> (i32, i32) {
        let mut size = Size::default();
        self.with_font(font, || unsafe {
            GetTextExtentPoint32W(self.0, text.as_ptr(), text.len() as i32, size.win32_mut());
        });
        (size.cx, size.cy)
    }

    fn unit_widths(self, font: Option<HFONT>, text: &[u16]) -> Vec<i32> {
        let mut widths = vec![0; text.len()];
        let mut size = Size::default();
        self.with_font(font, || unsafe {
            GetTextExtentExPointW(
                self.0,
                text.as_ptr(),
                text.len() as i32,
                0,
                null_mut(),
                widths.as_mut_ptr(),
                size.win32_mut(),
            );
        });
        widths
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
        let mut size = Size::default();
        let measured = self.with_font(font, || unsafe {
            GetTextExtentExPointW(
                self.0,
                units.as_ptr(),
                units.len() as i32,
                0,
                null_mut(),
                extents.as_mut_ptr(),
                size.win32_mut(),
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
        let mut size = Size::default();
        let measured = self.with_font(font, || unsafe {
            GetTextExtentExPointW(
                self.0,
                utf16.as_ptr(),
                utf16.len() as i32,
                budget.max(0),
                &mut fit,
                null_mut(),
                size.win32_mut(),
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
