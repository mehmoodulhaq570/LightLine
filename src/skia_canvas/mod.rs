//! The Linux and macOS side of drawing: `SkiaCanvas` draws what
//! `crate::canvas` describes into LightLine's own surfaces, in memory
//! (docs/port/STEP3.md, part B). `GdiCanvas`, the Windows side, is the
//! reference for what each call covers.
//!
//! A canvas is only an id into this thread's table of surfaces, so it can be
//! copied around like an HDC. Every call looks its surface up, draws and
//! lets go: nothing here is held while a caller's code runs.
//!
//! - `surface.rs`: pixels, clips and mixing;
//! - `shapes.rs`: lines, boxes and curves;
//! - `text.rs`: shaping, glyphs and measuring;
//! - `runs.rs`: which parts of a text are shaped together, and where lines end;
//! - `fonts.rs`: which font files are opened, and when;
//! - `installed.rs`: every installed font, and the characters they have;
//! - `pictures.rs`: pictures from files, icons and scaling;
//! - `desktop.rs`: the desktop's other settings.

mod desktop;
mod fonts;
mod installed;
#[cfg(test)]
mod picture_tests;
mod pictures;
mod runs;
mod shapes;
mod surface;
#[cfg(test)]
mod tests;
mod text;
#[cfg(test)]
mod text_tests;

pub use desktop::desktop_animations;
pub use fonts::FontPaths;
pub use pictures::{AppIcon, IconPage, Picture};
pub use text::{
    Font, FontMetrics, family_available, family_files, installed_families, load_other_fonts,
    open_fonts, take_loaded_fonts,
};

use crate::canvas::Canvas;
use crate::geometry::{Point, Rect};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use surface::{Pixels, moved_point, pixel};
use text::Text;

/// A surface to draw on, by id. Drawing on one that is gone does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkiaCanvas {
    slot: u32,
    /// Which surface of those that used the slot.
    generation: u32,
    /// The table is this thread's, so the id must stay on it.
    _thread: PhantomData<*const ()>,
}

/// A place in the table, reused once its surface is gone.
struct Slot {
    generation: u32,
    pixels: Option<Rc<RefCell<Pixels>>>,
}

thread_local! {
    static SURFACES: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
    /// What `measuring` hands out: text is measured without a window.
    static MEASURING: RefCell<Option<Surface>> = const { RefCell::new(None) };
}

/// Owns a surface: its pixels go when this does.
#[derive(Debug)]
pub struct Surface {
    canvas: SkiaCanvas,
    width: i32,
    height: i32,
}

impl Surface {
    /// A black surface, or `None` if it would have no pixels.
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let pixels = Some(Rc::new(RefCell::new(Pixels::new(width, height)?)));
        let canvas = SURFACES.with_borrow_mut(|surfaces| {
            let free = surfaces.iter().position(|slot| slot.pixels.is_none());
            let index = free.unwrap_or(surfaces.len());
            if free.is_none() {
                surfaces.push(Slot {
                    generation: 0,
                    pixels: None,
                });
            }
            let slot = &mut surfaces[index];
            slot.generation = slot.generation.wrapping_add(1);
            slot.pixels = pixels;
            SkiaCanvas {
                slot: index as u32,
                generation: slot.generation,
                _thread: PhantomData,
            }
        });
        Some(Self {
            canvas,
            width,
            height,
        })
    }

    pub fn canvas(&self) -> SkiaCanvas {
        self.canvas
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Makes it `width` by `height` and black again, with nothing clipped or
    /// saved. False, changing nothing, if that has no pixels. Its canvas
    /// stays the same.
    pub fn resize(&mut self, width: i32, height: i32) -> bool {
        let done = self
            .canvas
            .with(|pixels| pixels.resize(width, height))
            .unwrap_or(false);
        if done {
            (self.width, self.height) = (width, height);
        }
        done
    }

    /// Moves what is in the rows `shift` above `to` into it (below, for a
    /// negative one), as a scroll does, whatever the clip.
    pub fn move_rows(&self, to: Rect, shift: i32) {
        self.canvas.with(|pixels| pixels.move_rows(to, shift));
    }

    /// Copies `area` of another surface so its top left lands on `to`,
    /// whatever the clips.
    pub fn copy_from(&self, source: SkiaCanvas, area: Rect, to: (i32, i32)) {
        self.canvas
            .with_other(source, |pixels, source| pixels.copy_from(source, area, to));
    }

    /// `SkiaCanvas::copy_to`.
    pub fn copy_to(&self, area: Rect, target: &mut [u32], target_width: usize) {
        self.canvas.copy_to(area, target, target_width);
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // At the thread's end the table may be gone already, and the pixels
        // with it.
        let _ = SURFACES.try_with(|surfaces| {
            if let Ok(mut surfaces) = surfaces.try_borrow_mut()
                && let Some(slot) = surfaces.get_mut(self.canvas.slot as usize)
                && slot.generation == self.canvas.generation
            {
                slot.pixels = None;
            }
        });
    }
}

/// Runs `f` with a canvas to measure with outside a paint, `font` (if any)
/// being the one `None` measures with. Nothing drawn on it is shown.
pub fn measuring<T>(font: Option<Font>, f: impl FnOnce(SkiaCanvas) -> T) -> T {
    let canvas = MEASURING.with_borrow_mut(|surface| {
        if surface.is_none() {
            *surface = Surface::new(1, 1);
        }
        surface.as_ref().map(Surface::canvas)
    });
    // One pixel always makes a surface; without it `f` measures nothing.
    let canvas = canvas.unwrap_or(SkiaCanvas {
        slot: u32::MAX,
        generation: 0,
        _thread: PhantomData,
    });
    // Saved, as `f` may measure inside another `measuring`.
    let saved = canvas.save();
    canvas.with(|pixels| {
        pixels.reset_state();
        pixels.state.font = font.unwrap_or_default();
    });
    let result = f(canvas);
    canvas.restore(saved);
    result
}

/// A smooth radio button centered on (`cx`, `cy`): a disc of `body` with a
/// `ring`-colored outline `width` thick, and an inner dot of `dot` (radius,
/// color) when chosen. The canvas's own ellipses are on whole pixels; this
/// one may lie between them.
#[allow(clippy::too_many_arguments)]
pub fn smooth_radio(
    canvas: SkiaCanvas,
    cx: f32,
    cy: f32,
    radius: f32,
    width: f32,
    ring: u32,
    body: u32,
    dot: Option<(f32, u32)>,
) {
    canvas.with(|pixels| {
        let middle = pixels.place_between(cx, cy);
        pixels.round(middle, radius, pixel(body), None);
        // The ring stays inside `radius`. A width of 0 is a plain disc.
        if width > 0.0 {
            pixels.round(middle, radius, pixel(ring), Some(width));
        }
        if let Some((radius, color)) = dot {
            pixels.round(middle, radius, pixel(color), None);
        }
    });
}

/// A smooth pill (a rectangle with fully round ends, as a switch's track) at
/// (`x`, `y`), `w` by `h`, filled with `fill`, with an outline of (color,
/// width) drawn inside its edge.
#[allow(clippy::too_many_arguments)]
pub fn smooth_pill(
    canvas: SkiaCanvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fill: u32,
    outline: Option<(u32, f32)>,
) {
    canvas.with(|pixels| {
        let at = pixels.place_between(x, y);
        pixels.pill(at, (w, h), pixel(fill), None);
        if let Some((color, width)) = outline {
            pixels.pill(at, (w, h), pixel(color), Some(width));
        }
    });
}

impl SkiaCanvas {
    fn cell(self) -> Option<Rc<RefCell<Pixels>>> {
        SURFACES.with_borrow(|surfaces| {
            surfaces
                .get(self.slot as usize)
                .filter(|slot| slot.generation == self.generation)?
                .pixels
                .clone()
        })
    }

    /// Runs `work` on the surface's pixels. Only for this module's own
    /// work, never a caller's.
    fn with<T>(self, work: impl FnOnce(&mut Pixels) -> T) -> Option<T> {
        let pixels = self.cell()?;
        let result = work(&mut pixels.borrow_mut());
        Some(result)
    }

    /// `with`, with another surface to read from. Nothing if it is the same
    /// one: GDI refuses that too.
    fn with_other(self, source: Self, work: impl FnOnce(&mut Pixels, &Pixels)) {
        if self == source {
            return;
        }
        if let (Some(pixels), Some(source)) = (self.cell(), source.cell()) {
            work(&mut pixels.borrow_mut(), &source.borrow());
        }
    }

    /// Runs `work` with the text of this thread, `font` or else the
    /// canvas's own font, and the letter spacing.
    fn with_text<T>(
        self,
        font: Option<Font>,
        work: impl FnOnce(&mut Text, Font, i32) -> T,
    ) -> Option<T> {
        let (current, spacing) =
            self.with(|pixels| (pixels.state.font, pixels.state.letter_spacing))?;
        Some(Text::with(|text| {
            work(text, font.unwrap_or(current), spacing)
        }))
    }

    /// Copies `area` to the same place in `target`, whose rows are
    /// `target_width` pixels long: the window's own buffer, to show it.
    /// Pixels are 0x00RRGGBB.
    pub fn copy_to(self, area: Rect, target: &mut [u32], target_width: usize) {
        self.with(|pixels| pixels.copy_to(area, target, target_width));
    }

    /// Copies `area` into `target` with its top left at `to`. All of it must
    /// have room there.
    pub fn copy_part_to(self, area: Rect, target: &mut [u32], target_width: usize, to: (i32, i32)) {
        self.with(|pixels| pixels.copy_part_to(area, target, target_width, to));
    }

    /// Lays the start of `source`'s rows of `stride`, `size` big, over what
    /// is at `to`: 0xAARRGGBB, the colors premultiplied. False if the
    /// surface is gone.
    fn lay_over(self, to: (i32, i32), size: (i32, i32), source: &[u32], stride: i32) -> bool {
        self.with(|pixels| pixels.lay_over(pixels.place_point(to), size, source, stride))
            .is_some()
    }

    /// Draws only inside `rects`, in the surface's own pixels, in place of
    /// any earlier clip and until `restore`: what a paint redraws. They may
    /// overlap.
    pub fn clip_to(self, rects: &[Rect]) {
        self.with(|pixels| pixels.set_clip(rects));
    }

    fn draw_text(
        self,
        (x, y): (i32, i32),
        font: Option<Font>,
        color: u32,
        text: &str,
        clip: Option<Rect>,
    ) {
        self.with(|pixels| {
            let clip = clip.map_or(pixels.bounds(), |clip| pixels.place(clip));
            let at = pixels.place_point((x, y));
            let font = font.unwrap_or(pixels.state.font);
            Text::with(|engine| engine.draw(pixels, at, font, pixel(color), text, clip));
        });
    }
}

impl Canvas for SkiaCanvas {
    type Font = Font;
    type Saved = usize;

    fn save(self) -> usize {
        self.with(Pixels::save).unwrap_or(0)
    }

    fn restore(self, saved: usize) {
        self.with(|pixels| pixels.restore(saved));
    }

    fn clip(self, rect: Rect) {
        self.with(|pixels| pixels.narrow_clip(pixels.place(rect)));
    }

    fn set_origin(self, x: i32, y: i32) {
        self.with(|pixels| pixels.state.origin = (x, y));
    }

    fn visible(self, rect: Rect) -> bool {
        self.with(|pixels| pixels.visible(pixels.place(rect)))
            .unwrap_or(false)
    }

    fn fully_visible(self, rect: Rect) -> bool {
        self.with(|pixels| pixels.fully_visible(pixels.place(rect)))
            .unwrap_or(false)
    }

    fn clip_bounds(self) -> Rect {
        self.with(|pixels| pixels.clip_bounds()).unwrap_or_default()
    }

    fn blend(self, dest: Rect, source: Self, alpha: u8) {
        self.with_other(source, |pixels, source| {
            pixels.blend(pixels.place(dest), source, alpha);
        });
    }

    fn use_font(self, font: Font) {
        self.with(|pixels| pixels.state.font = font);
    }

    fn swap_font(self, font: Font) -> Font {
        self.with(|pixels| std::mem::replace(&mut pixels.state.font, font))
            .unwrap_or_default()
    }

    /// Text never fills its background here.
    fn transparent_text(self) {}

    fn letter_spacing(self, pixels: i32) {
        self.with(|surface| surface.state.letter_spacing = pixels);
    }

    fn wrapped_height(self, font: Option<Font>, text: &str, width: i32) -> i32 {
        self.with_text(font, |engine, font, spacing| {
            let lines = engine.wrap(font, spacing, text, width).len();
            i32::try_from(lines)
                .unwrap_or(i32::MAX)
                .saturating_mul(engine.metrics(font).height())
        })
        .unwrap_or(0)
    }

    fn wrapped_text(self, rect: Rect, font: Option<Font>, color: u32, text: &str) {
        let width = rect.right.saturating_sub(rect.left);
        let lines = self.with_text(font, |engine, font, spacing| {
            (
                engine.wrap(font, spacing, text, width),
                engine.metrics(font).height(),
            )
        });
        let Some((lines, height)) = lines else {
            return;
        };
        let tops = (rect.top..rect.bottom).step_by(height.max(1) as usize);
        for (line, top) in lines.into_iter().zip(tops) {
            self.draw_text((rect.left, top), font, color, &text[line], Some(rect));
        }
    }

    fn fill(self, rect: Rect, color: u32) {
        self.with(|pixels| pixels.fill(pixels.place(rect), pixel(color)));
    }

    fn rounded_fill(self, rect: Rect, radius: i32, color: u32) {
        self.with(|pixels| pixels.rounded_fill(pixels.place(rect), radius, pixel(color)));
    }

    fn gradient(self, rect: Rect, radius: i32, top: u32, bottom: u32) {
        self.with(|pixels| {
            pixels.gradient(pixels.place(rect), radius, pixel(top), pixel(bottom));
        });
    }

    fn pixels(self, x: i32, y: i32, width: i32, pixels: &[u32]) {
        self.with(|surface| surface.put(surface.place_point((x, y)), width, pixels));
    }

    fn text(self, x: i32, y: i32, font: Option<Font>, color: u32, text: &str, clip: Rect) {
        self.draw_text((x, y), font, color, text, Some(clip));
    }

    fn text_wide(self, x: i32, y: i32, font: Option<Font>, color: u32, text: &[u16], clip: Rect) {
        let text = String::from_utf16_lossy(text);
        self.draw_text((x, y), font, color, &text, Some(clip));
    }

    fn text_unclipped(self, x: i32, y: i32, font: Option<Font>, color: u32, text: &str) {
        self.draw_text((x, y), font, color, text, None);
    }

    fn line(self, from: (i32, i32), to: (i32, i32), color: u32, width: i32) {
        self.polyline(&[from, to], color, width);
    }

    fn polyline(self, points: &[(i32, i32)], color: u32, width: i32) {
        self.with(|pixels| {
            let origin = pixels.state.origin;
            let points = points.iter().map(|&point| moved_point(point, origin));
            pixels.polyline(points, pixel(color), width);
        });
    }

    fn stroke_rect(self, rect: Rect, color: u32, width: i32) {
        self.with(|pixels| pixels.stroke_rect(pixels.place(rect), pixel(color), width));
    }

    fn dotted_rect(self, rect: Rect, color: u32, width: i32) {
        self.with(|pixels| pixels.dotted_rect(pixels.place(rect), pixel(color), width));
    }

    fn stroke_round_rect(self, rect: Rect, corner: i32, color: u32, width: i32) {
        self.with(|pixels| {
            pixels.stroke_round_rect(pixels.place(rect), corner, pixel(color), width);
        });
    }

    fn stroke_ellipse(self, rect: Rect, color: u32, width: i32) {
        self.ellipse(rect, None, Some((color, width)));
    }

    fn ellipse(self, rect: Rect, fill: Option<u32>, stroke: Option<(u32, i32)>) {
        self.with(|pixels| pixels.ellipse(pixels.place(rect), paint(fill, stroke)));
    }

    fn shape(self, points: &[Point], fill: Option<u32>, stroke: Option<(u32, i32)>) {
        self.with(|pixels| {
            let origin = pixels.state.origin;
            let points = points
                .iter()
                .map(|point| moved_point((point.x, point.y), origin));
            pixels.shape(points, paint(fill, stroke));
        });
    }

    fn arc(self, rect: Rect, start: (i32, i32), end: (i32, i32), color: u32, width: i32) {
        self.with(|pixels| {
            let (start, end) = (pixels.place_point(start), pixels.place_point(end));
            pixels.arc(pixels.place(rect), start, end, pixel(color), width);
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
        self.with(|pixels| {
            let (start, end) = (pixels.place_point(start), pixels.place_point(end));
            pixels.pie(pixels.place(rect), start, end, paint(fill, stroke));
        });
    }

    fn polygon(self, points: &[Point], color: u32) {
        self.shape(points, Some(color), None);
    }

    fn measure(self, font: Option<Font>, text: &str) -> (i32, i32) {
        self.with_text(font, |engine, font, spacing| {
            let mut width = 0;
            engine.each_width(font, spacing, text, 1, |_, after| {
                width = after;
                true
            });
            (width, engine.metrics(font).height())
        })
        .unwrap_or((0, 0))
    }

    fn measure_wide(self, font: Option<Font>, text: &[u16]) -> (i32, i32) {
        self.measure(font, &String::from_utf16_lossy(text))
    }

    fn unit_widths(self, font: Option<Font>, text: &[u16]) -> Vec<i32> {
        // A lone half of a pair becomes one replacement character, so the
        // units still count up to `text`'s.
        let text = String::from_utf16_lossy(text);
        self.with_text(font, |engine, font, spacing| {
            let mut widths = Vec::with_capacity(text.len());
            engine.each_width(font, spacing, &text, 1, |ch, after| {
                widths.extend(std::iter::repeat_n(after, ch.len_utf16()));
                true
            });
            widths
        })
        .unwrap_or_default()
    }

    fn prefix_widths(self, font: Option<Font>, text: &str, tab: usize) -> Vec<i32> {
        self.with_text(font, |engine, font, spacing| {
            let mut widths = Vec::with_capacity(text.len() + 1);
            let mut before = 0;
            let tab = i32::try_from(tab).unwrap_or(i32::MAX);
            engine.each_width(font, spacing, text, tab, |ch, after| {
                widths.extend(std::iter::repeat_n(before, ch.len_utf8()));
                before = after;
                true
            });
            widths.push(before);
            widths
        })
        .unwrap_or_default()
    }

    fn fitting_prefix(self, font: Option<Font>, text: &str, budget: i32) -> usize {
        self.with_text(font, |engine, font, spacing| {
            let mut end = 0;
            engine.each_width(font, spacing, text, 1, |ch, after| {
                let fits = after <= budget.max(0);
                if fits {
                    end += ch.len_utf8();
                }
                fits
            });
            end
        })
        .unwrap_or(0)
    }
}

fn paint(fill: Option<u32>, stroke: Option<(u32, i32)>) -> shapes::Paint {
    (
        fill.map(pixel),
        stroke.map(|(color, width)| (pixel(color), width)),
    )
}
