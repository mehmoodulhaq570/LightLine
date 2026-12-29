//! Pictures from files, the icon atlas and LightLine's own mark.
//!
//! The `image` crate reads the files, with PNG, JPEG, GIF, BMP and ICO built
//! in and nothing else. A picture is kept as opaque pixels, already over its
//! background, and scaled by averaging what each pixel covers.

use super::SkiaCanvas;
use super::surface::{mix, pixel};
use crate::canvas::Canvas;
use crate::geometry::Rect;
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::cell::RefCell;
use std::io::{BufRead, Cursor, Seek};
use std::path::Path;

/// The most memory a picture may take, decoded: over 130 million pixels.
/// Files can claim any size.
const MAX_BYTES: u64 = 512 << 20;

/// A picture's pixels, ready to draw.
pub struct Picture {
    /// Rows of 0x00RRGGBB.
    pixels: Vec<u32>,
    pub width: i32,
    pub height: i32,
    /// Pixels per 96-dpi pixel: 1 for decoded files, the display scale for
    /// SVGs, which are rasterized at screen resolution to stay sharp.
    pub density: f32,
    /// The last size it was drawn at, so a repaint only copies.
    scaled: RefCell<Option<Scaled>>,
}

struct Scaled {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}

impl Picture {
    /// Reads a PNG, JPEG, GIF (its first frame), BMP or ICO file, over the
    /// color `background` where it is see-through. `None` if it is broken,
    /// of another kind or too large.
    pub fn decode(path: &Path, background: u32) -> Option<Self> {
        // By what is in it, whatever its name says.
        let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
        Self::over(read(reader)?, background)
    }

    fn over(image: DynamicImage, background: u32) -> Option<Self> {
        let (width, height) = (image.width(), image.height());
        let background = pixel(background);
        let pixels = match image {
            DynamicImage::ImageRgb8(image) => image
                .as_raw()
                .as_chunks::<3>()
                .0
                .iter()
                .map(|[r, g, b]| u32::from_be_bytes([0, *r, *g, *b]))
                .collect(),
            image => image
                .into_rgba8()
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|[r, g, b, a]| {
                    let color = u32::from_be_bytes([0, *r, *g, *b]);
                    mix(background, color, u32::from(*a))
                })
                .collect(),
        };
        Self::from_pixels(pixels, width as i32, height as i32, 1.0)
    }

    fn from_pixels(pixels: Vec<u32>, width: i32, height: i32, density: f32) -> Option<Self> {
        (width > 0 && height > 0 && pixels.len() == width as usize * height as usize).then_some(
            Self {
                pixels,
                width,
                height,
                density,
                scaled: RefCell::new(None),
            },
        )
    }

    /// From rows of blue, green, red and an unused byte.
    pub fn from_bgrx(width: i32, height: i32, pixels: &[u8], density: f32) -> Option<Self> {
        assert_eq!(pixels.len(), width as usize * height as usize * 4);
        let pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[b, g, r, _]| u32::from_be_bytes([0, *r, *g, *b]))
            .collect();
        Self::from_pixels(pixels, width, height, density)
    }

    /// Draws all of it, scaled into `rect`.
    pub fn draw(&self, canvas: SkiaCanvas, rect: Rect) {
        let width = rect.right.saturating_sub(rect.left);
        let height = rect.bottom.saturating_sub(rect.top);
        if width <= 0 || height <= 0 || !canvas.visible(rect) {
            return;
        }
        if (width, height) == (self.width, self.height) {
            canvas.pixels(rect.left, rect.top, width, &self.pixels);
            return;
        }
        let mut scaled = self.scaled.borrow_mut();
        if scaled
            .as_ref()
            .is_none_or(|last| (last.width, last.height) != (width, height))
        {
            // Freed first: both together can be large.
            *scaled = None;
            let whole = (0, 0, self.width, self.height);
            *scaled =
                resize(&self.pixels, self.width, whole, (width, height)).map(|pixels| Scaled {
                    width,
                    height,
                    pixels,
                });
        }
        if let Some(scaled) = &*scaled {
            canvas.pixels(rect.left, rect.top, width, &scaled.pixels);
        }
    }

    /// The part at `x`, `y`, `part_width` by `part_height`, as a picture of
    /// `width` by `height`. Works on any thread.
    pub fn part(
        &self,
        (x, y, part_width, part_height): (i32, i32, i32, i32),
        width: i32,
        height: i32,
    ) -> Option<Self> {
        let inside = x >= 0
            && y >= 0
            && part_width > 0
            && part_height > 0
            && part_width <= self.width.saturating_sub(x)
            && part_height <= self.height.saturating_sub(y);
        if !inside {
            return None;
        }
        let part = (x, y, part_width, part_height);
        let pixels = resize(&self.pixels, self.width, part, (width, height))?;
        Self::from_pixels(pixels, width, height, 1.0)
    }
}

/// Decodes what `reader` has, within `MAX_BYTES`.
pub(super) fn read<R: BufRead + Seek>(mut reader: ImageReader<R>) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(i32::MAX as u32);
    limits.max_image_height = Some(i32::MAX as u32);
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let bytes = u64::from(image.width()) * u64::from(image.height()) * 4;
    (bytes > 0 && bytes <= MAX_BYTES).then_some(image)
}

/// Which of a line's pixels make up each pixel of a line of another length:
/// the first of them, and how much each counts, 1 together.
fn shares(from: i32, to: i32) -> Vec<(usize, Vec<f32>)> {
    let step = f64::from(from) / f64::from(to);
    let last = (from - 1) as usize;
    (0..to)
        .map(|at| {
            if from > to {
                // All it covers, in part at both ends.
                let (start, end) = (f64::from(at) * step, f64::from(at + 1) * step);
                let first = (start as usize).min(last);
                let until = (end.ceil() as usize).clamp(first + 1, last + 1);
                let counts = (first..until)
                    .map(|index| {
                        let covered = end.min(index as f64 + 1.0) - start.max(index as f64);
                        (covered.max(0.0) / step) as f32
                    })
                    .collect();
                (first, counts)
            } else {
                // Between the middles of the two nearest.
                let middle = (f64::from(at) + 0.5) * step - 0.5;
                let middle = middle.clamp(0.0, last as f64);
                let first = middle as usize;
                let second = (middle - first as f64) as f32;
                if first == last || second == 0.0 {
                    (first, vec![1.0])
                } else {
                    (first, vec![1.0 - second, second])
                }
            }
        })
        .collect()
}

/// `part` (left, top, width, height) of `pixels`, rows of `stride`, as a
/// picture `to` in size. All four bytes of a pixel are averaged alike, so
/// transparent ones must be premultiplied. `None` for a size that is empty
/// or too large.
fn resize(
    pixels: &[u32],
    stride: i32,
    (left, top, part_width, part_height): (i32, i32, i32, i32),
    (width, height): (i32, i32),
) -> Option<Vec<u32>> {
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > MAX_BYTES as i64 / 4 {
        return None;
    }
    let (columns, rows) = (shares(part_width, width), shares(part_height, height));
    let narrowed = |row: usize, into: &mut Vec<[f32; 4]>| {
        let start = (top as usize + row) * stride as usize + left as usize;
        let line = &pixels[start..start + part_width as usize];
        into.clear();
        into.extend(columns.iter().map(|(first, counts)| {
            let mut sum = [0.0; 4];
            for (pixel, count) in line[*first..].iter().zip(counts) {
                for (sum, part) in sum.iter_mut().zip(pixel.to_le_bytes()) {
                    *sum += f32::from(part) * count;
                }
            }
            sum
        }));
    };
    // Neighbouring rows share at most the row between them, or two when it
    // grows, so the last two narrowed ones are kept.
    let mut kept: [(usize, Vec<[f32; 4]>); 2] =
        [(usize::MAX, Vec::new()), (usize::MAX, Vec::new())];
    let mut result = Vec::with_capacity(width as usize * height as usize);
    let mut line = vec![[0.0f32; 4]; width as usize];
    for (first, counts) in &rows {
        line.fill([0.0; 4]);
        for (row, count) in (*first..).zip(counts) {
            if !kept.iter().any(|(known, _)| *known == row) {
                kept.swap(0, 1);
                kept[1].0 = row;
                narrowed(row, &mut kept[1].1);
            }
            let known = &kept[usize::from(kept[0].0 != row)].1;
            for (sum, pixel) in line.iter_mut().zip(known) {
                for (sum, part) in sum.iter_mut().zip(pixel) {
                    *sum += part * count;
                }
            }
        }
        result.extend(
            line.iter()
                .map(|sum| u32::from_le_bytes(sum.map(|part| (part + 0.5) as u8))),
        );
    }
    Some(result)
}

/// A page that icons are rasterized into, side by side, and drawn from.
pub struct IconPage {
    /// 0xAARRGGBB, the colors premultiplied.
    pixels: RefCell<Vec<u32>>,
    side: i32,
    /// The next free spot: left to right, then a row down.
    x: i32,
    y: i32,
    row: i32,
}

impl IconPage {
    pub fn new(side: i32) -> Option<Self> {
        (side > 0).then(|| Self {
            pixels: RefCell::new(vec![0; side as usize * side as usize]),
            side,
            x: 0,
            y: 0,
            row: 0,
        })
    }

    /// A free `size`-pixel square, if one is left.
    pub fn place(&mut self, size: i32) -> Option<(i32, i32)> {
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

    /// Whether the `size`-pixel square at (`x`, `y`) is on the page.
    fn has(&self, (x, y): (i32, i32), size: i32) -> bool {
        size > 0 && x >= 0 && y >= 0 && x <= self.side - size && y <= self.side - size
    }

    /// Copies `pixels` (premultiplied BGRA, `size` square) to (x, y), a
    /// place that `place` gave.
    pub fn write(&self, (x, y): (i32, i32), size: i32, pixels: &[u8]) {
        if !self.has((x, y), size) {
            return;
        }
        let mut page = self.pixels.borrow_mut();
        let start = y as usize * self.side as usize + x as usize;
        let rows = page[start..].chunks_mut(self.side as usize);
        for (row, icon) in rows.zip(pixels.chunks_exact(size as usize * 4)) {
            for (pixel, bgra) in row.iter_mut().zip(icon.as_chunks::<4>().0) {
                *pixel = u32::from_le_bytes(*bgra);
            }
        }
    }

    /// Draws the `size`-pixel icon at (x, y) of the page over what is at
    /// `to`. False when it couldn't.
    pub fn draw(&self, canvas: SkiaCanvas, (x, y): (i32, i32), size: i32, to: (i32, i32)) -> bool {
        if !self.has((x, y), size) {
            return false;
        }
        let page = self.pixels.borrow();
        let start = y as usize * self.side as usize + x as usize;
        canvas.lay_over(to, (size, size), &page[start..], self.side)
    }
}

/// One size of LightLine's own mark, from its .ico file.
pub struct AppIcon {
    /// 0xAARRGGBB, the colors premultiplied, `size` square.
    pixels: Vec<u32>,
    size: i32,
}

impl AppIcon {
    /// From one entry of an .ico file, to be drawn `size` pixels big.
    pub fn new(entry: &[u8], size: i32) -> Option<Self> {
        let image = icon_entry(entry)?.into_rgba8();
        let (width, height) = (image.width() as i32, image.height() as i32);
        let pixels: Vec<u32> = image
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[r, g, b, a]| {
                let color = u32::from_be_bytes([0, *r, *g, *b]);
                mix(0, color, u32::from(*a)) | (u32::from(*a) << 24)
            })
            .collect();
        let pixels = if (width, height) == (size, size) {
            pixels
        } else {
            resize(&pixels, width, (0, 0, width, height), (size, size))?
        };
        Some(Self { pixels, size })
    }

    pub fn draw(&self, canvas: SkiaCanvas, x: i32, y: i32, size: i32) {
        if size == self.size {
            canvas.lay_over((x, y), (size, size), &self.pixels, size);
            return;
        }
        let whole = (0, 0, self.size, self.size);
        if let Some(pixels) = resize(&self.pixels, self.size, whole, (size, size)) {
            canvas.lay_over((x, y), (size, size), &pixels, size);
        }
    }

    /// Its side in pixels, and rows of red, green, blue and alpha, not
    /// premultiplied: what a window's icon is made from.
    pub fn rgba(&self) -> (u32, Vec<u8>) {
        let rgba = self.pixels.iter().flat_map(|pixel| {
            let [a, r, g, b] = pixel.to_be_bytes();
            let whole = |part: u8| {
                let part = u32::from(part) * 255 + u32::from(a) / 2;
                part.checked_div(u32::from(a)).unwrap_or(0).min(255) as u8
            };
            [whole(r), whole(g), whole(b), a]
        });
        (self.size as u32, rgba.collect())
    }
}

/// The picture in one entry of an .ico file: a PNG, or a BMP without its
/// file header and with a mask after it.
fn icon_entry(entry: &[u8]) -> Option<DynamicImage> {
    if entry.starts_with(b"\x89PNG") {
        return read(ImageReader::with_format(
            Cursor::new(entry),
            ImageFormat::Png,
        ));
    }
    // Only a whole file can say that, so one is made around it.
    let number = |at: usize| Some(u32::from_le_bytes(*entry.get(at..)?.first_chunk()?));
    // The mask counts as rows of the picture.
    let (width, height) = (number(4)?, number(8)? / 2);
    let side = |length: u32| u8::try_from(length).unwrap_or(0);
    let mut file = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        side(width),
        side(height),
        0,
        0,
        1,
        0,
        32,
        0,
    ];
    file.extend(u32::try_from(entry.len()).ok()?.to_le_bytes());
    file.extend(22u32.to_le_bytes());
    file.extend(entry);
    read(ImageReader::with_format(
        Cursor::new(file),
        ImageFormat::Ico,
    ))
}
