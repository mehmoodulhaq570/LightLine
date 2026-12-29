//! Pictures, icons and smooth shapes: GDI bitmaps, and GDI+ (already present
//! on every supported Windows) to decode files and for edges GDI draws
//! jagged. GDI+ decodes once per open and draws only the few radios and
//! switches on screen, never the repaints of the editor.

use super::sys::*;
use crate::windows_app::*;
// Named, since GDI+ has a Rect of its own.
use lightline::geometry::Rect;
use windows_sys::Win32::Graphics::GdiPlus::*;

const fn argb(r: u8, g: u8, b: u8) -> u32 {
    0xFF000000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

fn ensure_gdiplus() {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    STARTED.get_or_init(|| unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token: usize = 0;
        // Never shut down: the token would need to outlive every ImageAsset,
        // and the process tearing down reclaims everything anyway.
        GdiplusStartup(&mut token, &input, null_mut());
    });
}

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
pub(in crate::windows_app) fn smooth_radio(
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
pub(in crate::windows_app) fn smooth_pill(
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

/// A picture's pixels, ready to draw.
pub(in crate::windows_app) struct Picture {
    bitmap: HBITMAP,
    pub(in crate::windows_app) width: i32,
    pub(in crate::windows_app) height: i32,
    // Bitmap pixels per 96-dpi pixel: 1 for decoded files, the display scale
    // for SVGs, which are rasterized at screen resolution to stay sharp.
    pub(in crate::windows_app) density: f32,
}

impl Picture {
    /// Reads a PNG, JPEG, GIF, BMP or ICO file, over the color `background`
    /// where it is see-through.
    pub(in crate::windows_app) fn decode(path: &Path, background: u32) -> Option<Self> {
        ensure_gdiplus();
        unsafe {
            let wide_path = wide(&path.to_string_lossy());
            let mut image: *mut GpImage = null_mut();
            if GdipLoadImageFromFile(wide_path.as_ptr(), &mut image) != Ok || image.is_null() {
                return None;
            }
            let mut width: u32 = 0;
            let mut height: u32 = 0;
            GdipGetImageWidth(image, &mut width);
            GdipGetImageHeight(image, &mut height);
            let mut bitmap: HBITMAP = null_mut();
            // GpBitmap is a GpImage subtype in GDI+'s object model; the flat C
            // API only distinguishes them by pointer type, so this cast is the
            // normal way to call bitmap-specific functions on a loaded image.
            let status =
                GdipCreateHBITMAPFromBitmap(image.cast(), &mut bitmap, argb_of(background));
            GdipDisposeImage(image);
            if status != Ok || bitmap.is_null() || width == 0 || height == 0 {
                return None;
            }
            Some(Self {
                bitmap,
                width: width as i32,
                height: height as i32,
                density: 1.0,
            })
        }
    }

    /// From rows of blue, green, red and an unused byte.
    pub(in crate::windows_app) fn from_bgrx(
        width: i32,
        height: i32,
        pixels: &[u8],
        density: f32,
    ) -> Option<Self> {
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        unsafe {
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bitmap =
                CreateDIBSection(null_mut(), &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
            Some(Self {
                bitmap,
                width,
                height,
                density,
            })
        }
    }

    /// Draws all of it, scaled into `rect`.
    pub(in crate::windows_app) fn draw(&self, hdc: Dc, rect: Rect) {
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        unsafe {
            let source = CreateCompatibleDC(hdc.0);
            if source.is_null() {
                return;
            }
            let old = SelectObject(source, self.bitmap);
            if (width, height) == (self.width, self.height) {
                BitBlt(
                    hdc.0, rect.left, rect.top, width, height, source, 0, 0, SRCCOPY,
                );
            } else {
                SetStretchBltMode(hdc.0, HALFTONE);
                StretchBlt(
                    hdc.0,
                    rect.left,
                    rect.top,
                    width,
                    height,
                    source,
                    0,
                    0,
                    self.width,
                    self.height,
                    SRCCOPY,
                );
            }
            SelectObject(source, old);
            DeleteDC(source);
        }
    }

    /// The part at `x`, `y`, `part_width` by `part_height`, as a picture of
    /// `width` by `height`. Works on any thread.
    pub(in crate::windows_app) fn part(
        &self,
        (x, y, part_width, part_height): (i32, i32, i32, i32),
        width: i32,
        height: i32,
    ) -> Option<Self> {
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
                    target,
                    0,
                    0,
                    width,
                    height,
                    source,
                    x,
                    y,
                    part_width,
                    part_height,
                    SRCCOPY,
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
            Some(Self {
                bitmap,
                width,
                height,
                density: 1.0,
            })
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.bitmap);
        }
    }
}

/// A decoded picture handed from a worker to the window. GDI bitmaps belong
/// to the process, not a thread, and the worker lets go of it when sending.
pub(in crate::windows_app) struct SentPicture(pub(in crate::windows_app) Picture);

// SAFETY: an HBITMAP can be used from any thread of the process; the
// picture is selected into no DC while it moves.
unsafe impl Send for SentPicture {}

/// A 32bpp DIB section that icons are rasterized straight into, side by
/// side, and drawn from with AlphaBlend. Each icon used to be its own HICON:
/// the three GDI objects that took cost ~0.9 M cycles an icon, two thirds of
/// what the flat layout's 28 glyphs added to the first frame.
pub(in crate::windows_app) struct IconPage {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    side: i32,
    // The next free spot: left to right, then a row down.
    x: i32,
    y: i32,
    row: i32,
}

impl IconPage {
    pub(in crate::windows_app) fn new(side: i32) -> Option<Self> {
        unsafe {
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = side;
            bmi.bmiHeader.biHeight = -side;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bitmap =
                CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                return None;
            }
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                DeleteObject(bitmap);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                side,
                x: 0,
                y: 0,
                row: 0,
            })
        }
    }

    // A free `size`-pixel square, if one is left.
    pub(in crate::windows_app) fn place(&mut self, size: i32) -> Option<(i32, i32)> {
        if self.x + size > self.side {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if size > self.side || self.y + size > self.side {
            return None;
        }
        let at = (self.x, self.y);
        self.x += size;
        self.row = self.row.max(size);
        Some(at)
    }

    // Copies `pixels` (premultiplied BGRA, `size` square) to (x, y).
    pub(in crate::windows_app) fn write(&self, (x, y): (i32, i32), size: i32, pixels: &[u8]) {
        let row_bytes = (size * 4) as usize;
        // GDI may still be reading this bitmap for a batched AlphaBlend.
        unsafe { GdiFlush() };
        for row in 0..size as usize {
            let offset = (((y as usize + row) * self.side as usize) + x as usize) * 4;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    pixels.as_ptr().add(row * row_bytes),
                    self.bits.add(offset),
                    row_bytes,
                );
            }
        }
    }

    /// Draws the `size`-pixel icon at (x, y) of the page over what is at
    /// `to`. False when it couldn't.
    pub(in crate::windows_app) fn draw(
        &self,
        hdc: Dc,
        (x, y): (i32, i32),
        size: i32,
        to: (i32, i32),
    ) -> bool {
        unsafe {
            AlphaBlend(
                hdc.0,
                to.0,
                to.1,
                size,
                size,
                self.dc,
                x,
                y,
                size,
                size,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                },
            ) != 0
        }
    }
}

impl Drop for IconPage {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// One size of LightLine's own mark, from its .ico file.
pub(in crate::windows_app) struct AppIcon(HICON);

impl AppIcon {
    /// From one entry of an .ico file, to be drawn `size` pixels big.
    pub(in crate::windows_app) fn new(entry: &[u8], size: i32) -> Option<Self> {
        let icon = unsafe {
            CreateIconFromResourceEx(
                entry.as_ptr(),
                entry.len() as u32,
                1,
                0x0003_0000,
                size,
                size,
                0,
            )
        };
        (!icon.is_null()).then_some(Self(icon))
    }

    /// For the window's class and its title.
    pub(in crate::windows_app) fn handle(&self) -> HICON {
        self.0
    }

    pub(in crate::windows_app) fn draw(&self, hdc: Dc, x: i32, y: i32, size: i32) {
        unsafe { DrawIconEx(hdc.0, x, y, self.0, size, size, 0, null_mut(), DI_NORMAL) };
    }
}

impl Drop for AppIcon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

/// The fonts SVG text (a badge's label) is drawn with: a few standard Windows
/// fonts, loaded once, when a picture first has text. Without any, resvg
/// silently drops all text; scanning every installed font instead would stall
/// the first SVG for a long time.
pub(in crate::windows_app) fn svg_fonts() -> &'static resvg::usvg::FontdbResolver {
    static FONTS: std::sync::LazyLock<resvg::usvg::FontdbResolver> =
        std::sync::LazyLock::new(|| {
            resvg::usvg::FontdbResolver::new(|| {
                let mut fonts = resvg::usvg::fontdb::Database::new();
                let folder = std::env::var_os("WINDIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                    .join("Fonts");
                for file in [
                    "verdana.ttf",
                    "verdanab.ttf",
                    "arial.ttf",
                    "arialbd.ttf",
                    "segoeui.ttf",
                    "segoeuib.ttf",
                    "tahoma.ttf",
                    "times.ttf",
                    "consola.ttf",
                ] {
                    let _ = fonts.load_font_file(folder.join(file));
                }
                fonts.set_sans_serif_family("Arial");
                fonts.set_serif_family("Times New Roman");
                fonts.set_monospace_family("Consolas");
                fonts
            })
        });
    &FONTS
}
