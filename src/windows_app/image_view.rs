//! Read-only raster image preview (PNG, JPEG, GIF, BMP, ICO) for tabs whose
//! content isn't UTF-8 text, and loading pictures for Markdown and the AI
//! chat. A file is decoded once per open into a `Picture` (platform), which
//! is all that repaints draw.

use super::*;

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

/// A `width`x`height` copy, cropped to fill it with the middle of the
/// picture kept: what a picture's chip shows. Works on any thread.
pub(super) fn thumbnail(picture: &Picture, width: i32, height: i32) -> Option<Picture> {
    if width <= 0 || height <= 0 {
        return None;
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
    let resolvers = usvg::Resolvers {
        font: svg_fonts(),
        ..usvg::Resolvers::default()
    };
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &resolvers).ok()?;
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

#[cfg(test)]
mod svg_text_tests {
    use super::svg_fonts;
    use resvg::{tiny_skia, usvg};

    // resvg leaves text out without a word when it finds no font.
    #[test]
    fn a_badge_shows_its_label() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="20">
            <text x="4" y="15" font-size="14" font-family="Verdana,DejaVu Sans">build</text>
        </svg>"##;
        let covered = |font: &dyn usvg::FontResolver| {
            let resolvers = usvg::Resolvers {
                font,
                ..usvg::Resolvers::default()
            };
            let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &resolvers).unwrap();
            let mut pixmap = tiny_skia::Pixmap::new(80, 20).unwrap();
            resvg::render(
                &tree,
                tiny_skia::Transform::identity(),
                &mut pixmap.as_mut(),
            );
            pixmap.pixels().iter().filter(|p| p.alpha() > 0).count()
        };
        assert!(covered(svg_fonts()) > 50);
        assert_eq!(covered(&usvg::FontdbResolver::default()), 0);
    }
}
