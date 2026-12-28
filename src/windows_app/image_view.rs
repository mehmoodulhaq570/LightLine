//! Read-only raster image preview (PNG, JPEG, GIF, BMP, ICO) for tabs whose
//! content isn't UTF-8 text, and loading pictures for Markdown and the AI
//! chat. A file is decoded once per open into a `Picture` (platform), which
//! is all that repaints draw.

use super::*;
<<<<<<< HEAD
=======
// Named, since GDI+ has a Rect of its own.
use lightline::geometry::Rect;
use windows_sys::Win32::Graphics::GdiPlus::*;
>>>>>>> origin/main

const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "bmp", "ico"];

pub(super) fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

// The pane background (in the active theme), so transparent pixels
// composite into it instead of white.
fn image_background() -> u32 {
    super::themed(super::rgb(12, 21, 35))
}

pub(super) fn load_image(path: &Path) -> Option<Picture> {
    Picture::decode(path, image_background())
}

<<<<<<< HEAD
/// A `width`x`height` copy, cropped to fill it with the middle of the
/// picture kept: what a picture's chip shows. Works on any thread.
pub(super) fn thumbnail(picture: &Picture, width: i32, height: i32) -> Option<Picture> {
    if width <= 0 || height <= 0 {
        return None;
=======
// A GDI color (0x00BBGGRR) as GDI+'s opaque ARGB.
fn argb_of(color: u32) -> u32 {
    argb(color as u8, (color >> 8) as u8, (color >> 16) as u8)
}

/// An anti-aliased radio button centered on (`cx`, `cy`): a disc of `body`
/// with a `ring`-colored outline `width` thick, and an inner dot of `dot`
/// (radius, color) when chosen. GDI's own ellipses have jagged edges at
/// this size; GDI+ is already loaded for images, and this runs only for
/// the few radios on screen.
#[allow(clippy::too_many_arguments)]
pub(super) fn smooth_radio(
    hdc: Dc,
    cx: f32,
    cy: f32,
    radius: f32,
    width: f32,
    ring: u32,
    body: u32,
    dot: Option<(f32, u32)>,
) {
    ensure_gdiplus();
    unsafe {
        let mut graphics = null_mut();
        if GdipCreateFromHDC(hdc.0, &mut graphics) != 0 {
            return;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let mut brush = null_mut();
        GdipCreateSolidFill(argb_of(body), &mut brush);
        GdipFillEllipse(
            graphics,
            brush as *mut GpBrush,
            cx - radius,
            cy - radius,
            radius * 2.0,
            radius * 2.0,
        );
        GdipDeleteBrush(brush as *mut GpBrush);
        // The pen is centered on the path: inset it so the ring stays
        // inside `radius`. A width of 0 is a plain disc (GDI+ would draw a
        // hairline).
        if width > 0.0 {
            let mut pen = null_mut();
            GdipCreatePen1(argb_of(ring), width, UnitPixel, &mut pen);
            let r = radius - width / 2.0;
            GdipDrawEllipse(graphics, pen, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeletePen(pen);
        }
        if let Some((dot_radius, color)) = dot {
            let mut brush = null_mut();
            GdipCreateSolidFill(argb_of(color), &mut brush);
            GdipFillEllipse(
                graphics,
                brush as *mut GpBrush,
                cx - dot_radius,
                cy - dot_radius,
                dot_radius * 2.0,
                dot_radius * 2.0,
            );
            GdipDeleteBrush(brush as *mut GpBrush);
        }
        GdipDeleteGraphics(graphics);
    }
}

/// An anti-aliased pill (a rectangle with fully round ends, as a switch's
/// track) at (`x`, `y`), `w` by `h`, filled with `fill`, with an outline of
/// (color, width) drawn inside its edge. GDI's RoundRect has stair-stepped
/// ends at this size, which look blurred on a scaled display.
#[allow(clippy::too_many_arguments)]
pub(super) fn smooth_pill(
    hdc: Dc,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fill: u32,
    outline: Option<(u32, f32)>,
) {
    ensure_gdiplus();
    unsafe {
        let mut graphics = null_mut();
        if GdipCreateFromHDC(hdc.0, &mut graphics) != 0 {
            return;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let pill = |inset: f32| {
            let mut path = null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            let (x, y, w, h) = (x + inset, y + inset, w - inset * 2.0, h - inset * 2.0);
            let d = h.min(w);
            GdipAddPathArc(path, x, y, d, d, 90.0, 180.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 180.0);
            GdipClosePathFigure(path);
            path
        };
        let path = pill(0.0);
        let mut brush = null_mut();
        GdipCreateSolidFill(argb_of(fill), &mut brush);
        GdipFillPath(graphics, brush as *mut GpBrush, path);
        GdipDeleteBrush(brush as *mut GpBrush);
        GdipDeletePath(path);
        if let Some((color, width)) = outline {
            // The pen is centered on the path: inset it by half its width
            // so the outline stays inside the pill.
            let path = pill(width / 2.0);
            let mut pen = null_mut();
            GdipCreatePen1(argb_of(color), width, UnitPixel, &mut pen);
            GdipDrawPath(graphics, pen, path);
            GdipDeletePen(pen);
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(graphics);
    }
}

pub(super) struct ImageAsset {
    bitmap: HBITMAP,
    pub(super) width: i32,
    pub(super) height: i32,
    // Bitmap pixels per 96-dpi pixel: 1 for decoded files, the display scale
    // for SVGs, which are rasterized at screen resolution to stay sharp.
    pub(super) density: f32,
}

impl ImageAsset {
    /// Draws the whole image scaled into `rect`.
    pub(super) fn draw(&self, hdc: Dc, rect: Rect) {
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        unsafe {
            let mem_dc = CreateCompatibleDC(hdc.0);
            if mem_dc.is_null() {
                return;
            }
            let old = SelectObject(mem_dc, self.bitmap);
            SetStretchBltMode(hdc.0, HALFTONE);
            StretchBlt(
                hdc.0,
                rect.left,
                rect.top,
                width,
                height,
                mem_dc,
                0,
                0,
                self.width,
                self.height,
                SRCCOPY,
            );
            SelectObject(mem_dc, old);
            DeleteDC(mem_dc);
        }
    }
}

impl ImageAsset {
    /// A `width`x`height` copy, cropped to fill it with the middle of the
    /// picture kept: what a picture's chip shows. Works on any thread.
    pub(super) fn thumbnail(&self, width: i32, height: i32) -> Option<ImageAsset> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let (x, y, crop_w, crop_h) = middle_crop(self.width, self.height, width, height);
        unsafe {
            let screen = GetDC(null_mut());
            let source = CreateCompatibleDC(screen);
            let target = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            ReleaseDC(null_mut(), screen);
            let made = !source.is_null() && !target.is_null() && !bitmap.is_null();
            if made {
                let old_source = SelectObject(source, self.bitmap);
                let old_target = SelectObject(target, bitmap);
                SetStretchBltMode(target, HALFTONE);
                StretchBlt(
                    target, 0, 0, width, height, source, x, y, crop_w, crop_h, SRCCOPY,
                );
                SelectObject(source, old_source);
                SelectObject(target, old_target);
            }
            if !source.is_null() {
                DeleteDC(source);
            }
            if !target.is_null() {
                DeleteDC(target);
            }
            if !made {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                return None;
            }
            Some(ImageAsset {
                bitmap,
                width,
                height,
                density: 1.0,
            })
        }
>>>>>>> origin/main
    }
    let part = middle_crop(picture.width, picture.height, width, height);
    picture.part(part, width, height)
}

/// The largest part of a `width`x`height` picture, from its middle, with
/// the shape of a `to_width`x`to_height` box: (left, top, width, height).
fn middle_crop(width: i32, height: i32, to_width: i32, to_height: i32) -> (i32, i32, i32, i32) {
    let (mut crop_w, mut crop_h) = (width, height);
    if crop_w as i64 * to_height as i64 > crop_h as i64 * to_width as i64 {
        crop_w = (crop_h as i64 * to_width as i64 / to_height as i64).max(1) as i32;
    } else {
        crop_h = (crop_w as i64 * to_height as i64 / to_width as i64).max(1) as i32;
    }
    ((width - crop_w) / 2, (height - crop_h) / 2, crop_w, crop_h)
}

/// Rasterizes an SVG at `density` bitmap pixels per 96-dpi pixel, over the
/// same background color PNG transparency is composited onto. resvg only
/// draws shapes: SVG scripts and links are never run or followed.
pub(super) fn load_svg(bytes: &[u8], density: f32) -> Option<Picture> {
    use resvg::{tiny_skia, usvg};
    let options = usvg::Options {
        fontdb: svg_fonts(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    let width = (size.width() * density).ceil().clamp(1.0, 4096.0) as u32;
    let height = (size.height() * density).ceil().clamp(1.0, 4096.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / size.width().max(1.0),
        height as f32 / size.height().max(1.0),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // Premultiplied RGBA over the background, as the BGRX a DIB expects.
    let backdrop = image_background();
    let background = [
        ((backdrop >> 16) & 0xff) as u16,
        ((backdrop >> 8) & 0xff) as u16,
        (backdrop & 0xff) as u16,
    ];
    let mut bgrx = vec![0u8; (width * height * 4) as usize];
    for (dst, src) in bgrx
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixmap.data().as_chunks::<4>().0)
    {
        let uncovered = 255 - u16::from(src[3]);
        dst[0] = (u16::from(src[2]) + background[0] * uncovered / 255).min(255) as u8;
        dst[1] = (u16::from(src[1]) + background[1] * uncovered / 255).min(255) as u8;
        dst[2] = (u16::from(src[0]) + background[2] * uncovered / 255).min(255) as u8;
    }
    Picture::from_bgrx(width as i32, height as i32, &bgrx, density)
}

/// Loads a picture file of either kind: SVG by content (badge services
/// serve SVG without an extension), anything else through GDI+.
pub(super) fn load_picture(path: &Path, density: f32) -> Option<Picture> {
    let head = {
        use std::io::Read;
        let mut head = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(1024)
            .read_to_end(&mut head)
            .ok()?;
        head
    };
    if lightline::image_cache::is_svg(&head) {
        load_svg(&std::fs::read(path).ok()?, density)
    } else {
        load_image(path)
    }
}

impl App {
<<<<<<< HEAD
    pub(in crate::windows_app) fn paint_image_pane(&self, hdc: Dc, image: &Picture, bounds: Rect) {
        Self::fill(hdc, bounds, self.theme.editor_bg);
        let pane_w = (bounds.right - bounds.left).max(1);
        let pane_h = (bounds.bottom - bounds.top).max(1);
        let fit = (pane_w as f64 / image.width as f64).min(pane_h as f64 / image.height as f64);
        let scale = fit.min(1.0);
        let draw_w = ((image.width as f64) * scale).round().max(1.0) as i32;
        let draw_h = ((image.height as f64) * scale).round().max(1.0) as i32;
        let left = bounds.left + (pane_w - draw_w) / 2;
        let top = bounds.top + (pane_h - draw_h) / 2;
        image.draw(
            hdc,
            Rect {
                left,
                top,
                right: left + draw_w,
                bottom: top + draw_h,
            },
        );
=======
    pub(in crate::windows_app) fn paint_image_pane(
        &self,
        hdc: Dc,
        image: &ImageAsset,
        bounds: Rect,
    ) {
        unsafe {
            Self::fill(hdc, bounds, self.theme.editor_bg);
            let pane_w = (bounds.right - bounds.left).max(1);
            let pane_h = (bounds.bottom - bounds.top).max(1);
            let fit = (pane_w as f64 / image.width as f64).min(pane_h as f64 / image.height as f64);
            let scale = fit.min(1.0);
            let draw_w = ((image.width as f64) * scale).round().max(1.0) as i32;
            let draw_h = ((image.height as f64) * scale).round().max(1.0) as i32;
            let x = bounds.left + (pane_w - draw_w) / 2;
            let y = bounds.top + (pane_h - draw_h) / 2;
            let mem_dc = CreateCompatibleDC(hdc.0);
            if mem_dc.is_null() {
                return;
            }
            let old = SelectObject(mem_dc, image.bitmap);
            if draw_w == image.width && draw_h == image.height {
                BitBlt(hdc.0, x, y, draw_w, draw_h, mem_dc, 0, 0, SRCCOPY);
            } else {
                SetStretchBltMode(hdc.0, HALFTONE);
                StretchBlt(
                    hdc.0,
                    x,
                    y,
                    draw_w,
                    draw_h,
                    mem_dc,
                    0,
                    0,
                    image.width,
                    image.height,
                    SRCCOPY,
                );
            }
            SelectObject(mem_dc, old);
            DeleteDC(mem_dc);
        }
>>>>>>> origin/main
    }
}

#[cfg(test)]
mod thumbnail_tests {
    use super::middle_crop;

    #[test]
    fn a_thumbnail_keeps_the_middle_of_the_picture() {
        // Wide: the sides go.
        assert_eq!(middle_crop(600, 200, 24, 16), (150, 0, 300, 200));
        // Tall: top and bottom go.
        assert_eq!(middle_crop(300, 300, 24, 16), (0, 50, 300, 200));
        // Already the shape: all of it.
        assert_eq!(middle_crop(48, 32, 24, 16), (0, 0, 48, 32));
        // A one-pixel line still gives a pixel.
        assert_eq!(middle_crop(1, 1000, 24, 16), (0, 499, 1, 1));
    }
}
