//! The pixels of one surface and what drawing on it goes through: the clip,
//! the origin and mixing colors.

use super::Font;
use crate::geometry::Rect;

/// One surface's pixels, 0x00RRGGBB as the screen takes them, and its
/// drawing state.
pub(super) struct Pixels {
    pub(super) width: i32,
    pub(super) height: i32,
    rows: Vec<u32>,
    pub(super) state: State,
    saved: Vec<State>,
}

/// What `save` remembers.
#[derive(Clone)]
pub(super) struct State {
    pub(super) origin: (i32, i32),
    /// Where drawing shows: rectangles in the surface's own pixels, inside
    /// it and never overlapping, so nothing is blended twice.
    clip: Vec<Rect>,
    /// Whether anything set a clip: without one `fully_visible` is always
    /// true, also past the surface's edges, as with GDI.
    clipped: bool,
    pub(super) font: Font,
    pub(super) letter_spacing: i32,
}

/// The color drawn for one of the UI's (0x00BBGGRR), as pixels keep it.
pub(super) fn pixel(color: u32) -> u32 {
    ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

/// `over` at `alpha` (0 to 255) on `under`, each part rounded to the nearest
/// step as GDI's AlphaBlend does. Works on two color parts at a time.
#[inline]
pub(super) fn mix(under: u32, over: u32, alpha: u32) -> u32 {
    let parts = |shift: u32| {
        let sum = ((over >> shift) & 0xff_00ff) * alpha
            + ((under >> shift) & 0xff_00ff) * (255 - alpha)
            + 0x80_0080;
        // Divides both by 255 exactly.
        ((sum + ((sum >> 8) & 0xff_00ff)) >> 8) & 0xff_00ff
    };
    parts(0) | (parts(8) << 8)
}

/// The part of `a` inside `b`; empty (`is_empty`) if there is none.
pub(super) fn intersection(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

pub(super) fn is_empty(rect: Rect) -> bool {
    rect.right <= rect.left || rect.bottom <= rect.top
}

/// `rect` moved by (`x`, `y`). Callers use far-off edges for "no limit", so
/// it must not overflow.
pub(super) fn moved(rect: Rect, (x, y): (i32, i32)) -> Rect {
    Rect {
        left: rect.left.saturating_add(x),
        top: rect.top.saturating_add(y),
        right: rect.right.saturating_add(x),
        bottom: rect.bottom.saturating_add(y),
    }
}

pub(super) fn moved_point(point: (i32, i32), (x, y): (i32, i32)) -> (i32, i32) {
    (point.0.saturating_add(x), point.1.saturating_add(y))
}

/// The smallest rectangle around `parts`, empty for none.
pub(super) fn around(parts: &[Rect]) -> Rect {
    parts
        .iter()
        .copied()
        .reduce(|a, b| Rect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .unwrap_or_default()
}

/// Adds the parts of `rect` outside `hole` to `out`: up to four, which don't
/// overlap.
fn subtract(rect: Rect, hole: Rect, out: &mut Vec<Rect>) {
    let cut = intersection(rect, hole);
    if is_empty(cut) {
        out.push(rect);
        return;
    }
    let pieces = [
        // Above and below the hole, then beside it.
        Rect {
            bottom: cut.top,
            ..rect
        },
        Rect {
            top: cut.bottom,
            ..rect
        },
        Rect {
            left: rect.left,
            right: cut.left,
            ..cut
        },
        Rect {
            left: cut.right,
            right: rect.right,
            ..cut
        },
    ];
    out.extend(pieces.iter().filter(|piece| !is_empty(**piece)));
}

impl Pixels {
    /// A black surface, or `None` if it has no pixels.
    pub(super) fn new(width: i32, height: i32) -> Option<Self> {
        let mut pixels = Self {
            width: 0,
            height: 0,
            rows: Vec::new(),
            state: State {
                origin: (0, 0),
                clip: Vec::new(),
                clipped: false,
                font: Font::default(),
                letter_spacing: 0,
            },
            saved: Vec::new(),
        };
        pixels.resize(width, height).then_some(pixels)
    }

    /// Makes it `width` by `height`, black, with nothing clipped or saved.
    /// False, changing nothing, if that has no pixels.
    pub(super) fn resize(&mut self, width: i32, height: i32) -> bool {
        if width <= 0 || height <= 0 {
            return false;
        }
        self.width = width;
        self.height = height;
        self.rows.clear();
        self.rows.resize(width as usize * height as usize, 0);
        self.saved.clear();
        self.reset_state();
        true
    }

    /// Back to how a new surface draws.
    pub(super) fn reset_state(&mut self) {
        self.state = State {
            origin: (0, 0),
            clip: vec![self.bounds()],
            clipped: false,
            font: Font::default(),
            letter_spacing: 0,
        };
    }

    pub(super) fn bounds(&self) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }

    pub(super) fn save(&mut self) -> usize {
        self.saved.push(self.state.clone());
        self.saved.len() - 1
    }

    /// Restores what `save` remembered, dropping what was saved after it.
    pub(super) fn restore(&mut self, saved: usize) {
        self.saved.truncate(saved.saturating_add(1));
        if self.saved.len() == saved.saturating_add(1)
            && let Some(state) = self.saved.pop()
        {
            self.state = state;
        }
    }

    /// `rect` as a caller gives it, in the surface's own pixels.
    pub(super) fn place(&self, rect: Rect) -> Rect {
        moved(rect, self.state.origin)
    }

    pub(super) fn place_point(&self, point: (i32, i32)) -> (i32, i32) {
        moved_point(point, self.state.origin)
    }

    /// `place_point` for a place between pixels.
    pub(super) fn place_between(&self, x: f32, y: f32) -> (f32, f32) {
        let origin = self.state.origin;
        (x + origin.0 as f32, y + origin.1 as f32)
    }

    /// Where drawing shows, in the surface's own pixels.
    pub(super) fn clip(&self) -> &[Rect] {
        &self.state.clip
    }

    pub(super) fn narrow_clip(&mut self, rect: Rect) {
        self.state.clipped = true;
        for part in &mut self.state.clip {
            *part = intersection(*part, rect);
        }
        self.state.clip.retain(|part| !is_empty(*part));
    }

    /// Draws only inside `rects`, which may overlap, instead of the clip
    /// there was.
    pub(super) fn set_clip(&mut self, rects: &[Rect]) {
        let bounds = self.bounds();
        self.state.clipped = true;
        self.state.clip.clear();
        let mut pieces = Vec::new();
        for rect in rects {
            pieces.clear();
            pieces.push(intersection(*rect, bounds));
            for part in &self.state.clip {
                let mut left_over = Vec::with_capacity(pieces.len() + 3);
                for piece in &pieces {
                    subtract(*piece, *part, &mut left_over);
                }
                pieces = left_over;
            }
            self.state
                .clip
                .extend(pieces.iter().filter(|piece| !is_empty(**piece)));
        }
    }

    pub(super) fn visible(&self, rect: Rect) -> bool {
        self.state
            .clip
            .iter()
            .any(|part| !is_empty(intersection(*part, rect)))
    }

    /// The smallest rectangle around the clip, as a caller would give it.
    pub(super) fn clip_bounds(&self) -> Rect {
        let (x, y) = self.state.origin;
        moved(
            around(&self.state.clip),
            (x.saturating_neg(), y.saturating_neg()),
        )
    }

    pub(super) fn fully_visible(&self, rect: Rect) -> bool {
        if !self.state.clipped || is_empty(rect) {
            return true;
        }
        // Also keeps the areas small enough to count.
        if intersection(around(&self.state.clip), rect) != rect {
            return false;
        }
        let area =
            |rect: Rect| i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top);
        // The parts don't overlap, so what they show of it adds up.
        let shown: i64 = self
            .state
            .clip
            .iter()
            .map(|part| intersection(*part, rect))
            .filter(|part| !is_empty(*part))
            .map(area)
            .sum();
        shown == area(rect)
    }

    /// The pixels of row `y` from `left` up to `right`, which must be inside
    /// the surface.
    #[inline]
    pub(super) fn row(&mut self, y: i32, left: i32, right: i32) -> &mut [u32] {
        let start = y as usize * self.width as usize;
        &mut self.rows[start + left as usize..start + right as usize]
    }

    /// Fills `rect` with `color` (as `pixel` gives it) inside the clip.
    pub(super) fn fill(&mut self, rect: Rect, color: u32) {
        self.fill_rows(rect, |_| color);
    }

    /// Fills `rect`, each row `y` of the surface in `color(y)`.
    #[inline]
    pub(super) fn fill_rows(&mut self, rect: Rect, color: impl Fn(i32) -> u32) {
        for part in 0..self.state.clip.len() {
            let area = intersection(self.state.clip[part], rect);
            if is_empty(area) {
                continue;
            }
            for y in area.top..area.bottom {
                self.row(y, area.left, area.right).fill(color(y));
            }
        }
    }

    /// Mixes `color(y)` into the rows of `area` inside the clip,
    /// `coverage(column, row)` of `area` saying how much of it each pixel
    /// gets (0 to 255).
    #[inline]
    pub(super) fn blend_coverage(
        &mut self,
        area: Rect,
        color: impl Fn(i32) -> u32,
        coverage: impl Fn(usize, usize) -> u8,
    ) {
        for part in 0..self.state.clip.len() {
            let shown = intersection(self.state.clip[part], area);
            if is_empty(shown) {
                continue;
            }
            for y in shown.top..shown.bottom {
                let color = color(y);
                let row = (y - area.top) as usize;
                let first = (shown.left - area.left) as usize;
                let pixels = self.row(y, shown.left, shown.right);
                for (column, under) in pixels.iter_mut().enumerate() {
                    match coverage(first + column, row) {
                        0 => {}
                        255 => *under = color,
                        alpha => *under = mix(*under, color, u32::from(alpha)),
                    }
                }
            }
        }
    }

    /// Mixes the top left of `source` over `dest` at `alpha`.
    pub(super) fn blend(&mut self, dest: Rect, source: &Self, alpha: u8) {
        // Not past what `source` has.
        let dest = intersection(dest, moved(source.bounds(), (dest.left, dest.top)));
        for part in 0..self.state.clip.len() {
            let shown = intersection(self.state.clip[part], dest);
            if is_empty(shown) {
                continue;
            }
            for y in shown.top..shown.bottom {
                let start = (y - dest.top) as usize * source.width as usize;
                let over = &source.rows[start + (shown.left - dest.left) as usize..];
                let under = self.row(y, shown.left, shown.right);
                for (under, over) in under.iter_mut().zip(over) {
                    *under = mix(*under, *over, u32::from(alpha));
                }
            }
        }
    }

    /// Lays a picture `size` big, the start of `source`'s rows of `stride`,
    /// over what is at (`x`, `y`). It is 0xAARRGGBB with the colors
    /// premultiplied.
    pub(super) fn lay_over(
        &mut self,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
        source: &[u32],
        stride: i32,
    ) {
        let area = Rect {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        };
        for part in 0..self.state.clip.len() {
            let shown = intersection(self.state.clip[part], area);
            if is_empty(shown) {
                continue;
            }
            for row in shown.top..shown.bottom {
                let start = (row - y) as usize * stride as usize + (shown.left - x) as usize;
                let under = self.row(row, shown.left, shown.right);
                for (under, over) in under.iter_mut().zip(source.get(start..).unwrap_or(&[])) {
                    match over >> 24 {
                        0 => {}
                        255 => *under = over & 0xff_ff_ff,
                        alpha => *under = mix(*under, 0, alpha) + (over & 0xff_ff_ff),
                    }
                }
            }
        }
    }

    /// Puts `pixels`, rows of `width`, at (`x`, `y`) inside the clip.
    pub(super) fn put(&mut self, (x, y): (i32, i32), width: i32, pixels: &[u32]) {
        if width <= 0 {
            return;
        }
        // Rows cut short are left out.
        let rows = i32::try_from(pixels.len() / width as usize).unwrap_or(i32::MAX);
        let area = Rect {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(rows),
        };
        for part in 0..self.state.clip.len() {
            let shown = intersection(self.state.clip[part], area);
            if is_empty(shown) {
                continue;
            }
            for row in shown.top..shown.bottom {
                let start = (row - y) as usize * width as usize + (shown.left - x) as usize;
                let under = self.row(row, shown.left, shown.right);
                for (under, over) in under.iter_mut().zip(&pixels[start..]) {
                    *under = over & 0xff_ff_ff;
                }
            }
        }
    }

    /// Moves what is in the rows `shift` above `to` into it (below for a
    /// negative one). Rows from outside the surface are left as they were.
    pub(super) fn move_rows(&mut self, to: Rect, shift: i32) {
        let to = intersection(to, self.bounds());
        let to = intersection(to, moved(self.bounds(), (0, shift)));
        if is_empty(to) || shift == 0 {
            return;
        }
        let width = self.width as usize;
        let mut copy = |y: i32| {
            let from = (y - shift) as usize * width;
            self.rows.copy_within(
                from + to.left as usize..from + to.right as usize,
                y as usize * width + to.left as usize,
            );
        };
        // In the order that reads each row before it is written over.
        if shift < 0 {
            (to.top..to.bottom).for_each(&mut copy);
        } else {
            (to.top..to.bottom).rev().for_each(&mut copy);
        }
    }

    /// Copies `area` of `source` to `to`, whatever the clip.
    pub(super) fn copy_from(&mut self, source: &Self, area: Rect, to: (i32, i32)) {
        let by = (
            to.0.saturating_sub(area.left),
            to.1.saturating_sub(area.top),
        );
        let area = intersection(area, source.bounds());
        let dest = intersection(moved(area, by), self.bounds());
        if is_empty(area) || is_empty(dest) {
            return;
        }
        for y in dest.top..dest.bottom {
            let start = (y - by.1) as usize * source.width as usize + (dest.left - by.0) as usize;
            let row = self.row(y, dest.left, dest.right);
            row.copy_from_slice(&source.rows[start..start + row.len()]);
        }
    }

    /// Copies `area` into `target`, a buffer with rows `target_width` long,
    /// with its top left at `to`: what has room there.
    pub(super) fn copy_part_to(
        &self,
        area: Rect,
        target: &mut [u32],
        target_width: usize,
        to: (i32, i32),
    ) {
        let part = intersection(area, self.bounds());
        if is_empty(part) || target_width == 0 {
            return;
        }
        // Where the part's corner lands, and how much fits from there.
        let left = to.0 + (part.left - area.left);
        let top = to.1 + (part.top - area.top);
        let skipped = (-left).max(0);
        let room = target_width as i32 - left.max(0);
        let length = (part.right - part.left - skipped).min(room);
        if length <= 0 {
            return;
        }
        let from = (part.left + skipped) as usize;
        let length = length as usize;
        for row in 0..part.bottom - part.top {
            let y = top + row;
            if y < 0 {
                continue;
            }
            let start = y as usize * target_width + left.max(0) as usize;
            let Some(target) = target.get_mut(start..start + length) else {
                return;
            };
            let source = (part.top + row) as usize * self.width as usize + from;
            target.copy_from_slice(&self.rows[source..source + length]);
        }
    }

    /// Copies `area` to the same place in `target`, a buffer with rows
    /// `target_width` long.
    pub(super) fn copy_to(&self, area: Rect, target: &mut [u32], target_width: usize) {
        if target_width == 0 {
            return;
        }
        let limit = Rect {
            left: 0,
            top: 0,
            right: i32::try_from(target_width).unwrap_or(i32::MAX),
            bottom: i32::try_from(target.len() / target_width).unwrap_or(i32::MAX),
        };
        let area = intersection(intersection(area, self.bounds()), limit);
        if is_empty(area) {
            return;
        }
        let columns = area.left as usize..area.right as usize;
        for y in area.top as usize..area.bottom as usize {
            let from = y * self.width as usize;
            let to = y * target_width;
            target[to + columns.start..to + columns.end]
                .copy_from_slice(&self.rows[from + columns.start..from + columns.end]);
        }
    }
}
