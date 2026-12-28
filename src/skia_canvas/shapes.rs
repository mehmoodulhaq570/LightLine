//! Lines, boxes and curves. What lies on whole pixels is written straight
//! to the rows; `tiny-skia` works out only how much of each pixel a slanted
//! or curved edge covers, in a mask the size of what is drawn.
//!
//! Which pixels a call covers follows GDI, which the UI's layout was made
//! for. GDI numbers pixels by their middles: a pen at 5, three wide, covers
//! 4 to 6 and one two wide 4 and 5 (`pen_offset`). A shape inside a
//! rectangle has its outline on the rectangle's last column and row, not on
//! `right` and `bottom`, and one without an outline ends a pixel earlier.

use super::surface::{Pixels, intersection, is_empty};
use crate::geometry::Rect;
use std::cell::{Cell, RefCell};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use tiny_skia::{FillRule, IntSize, LineCap, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};

/// Up to this many rounded corners are kept: the UI uses a few radii, each
/// filled and outlined.
const CORNER_CACHE: usize = 32;

/// Corners larger than this, which the UI has none of, aren't kept but drawn
/// with their box.
const CORNER_LIMIT: i32 = 256;

/// Slanted and curved shapes that reach further than this from the surface's
/// corner aren't drawn: nothing in the UI does, by a factor of hundreds.
const PATH_LIMIT: f32 = (1 << 22) as f32;

/// How far a quarter circle's control points are along its sides, as a part
/// of its radius.
const QUARTER: f32 = 0.552_284_8;

/// A rounded corner's size: the ellipse's width and height, and the pen's
/// width, 0 for a filled one.
#[derive(Clone, Copy, PartialEq)]
struct CornerSize {
    across: i32,
    down: i32,
    width: i32,
}

/// How much of each pixel of a top left corner is covered.
struct Corner {
    size: CornerSize,
    columns: i32,
    rows: i32,
    coverage: Vec<u8>,
}

thread_local! {
    static CORNERS: RefCell<Vec<Rc<Corner>>> = const { RefCell::new(Vec::new()) };
    /// The last mask's memory, for the next one.
    static MASK: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
}

/// A shape's fill and outline (color, width), either of which may be left
/// out.
pub(super) type Paint = (Option<u32>, Option<(u32, i32)>);

/// An ellipse's middle and half its width and height.
#[derive(Clone, Copy)]
struct Oval {
    x: f32,
    y: f32,
    across: f32,
    down: f32,
}

impl Oval {
    /// The one inside `rect` with its outline drawn by a pen at `offset`.
    /// `None` if it has no inside.
    fn inside(rect: Rect, offset: f32) -> Option<Self> {
        let (left, top) = (rect.left as f32, rect.top as f32);
        let (right, bottom) = (rect.right as f32 - 1.0, rect.bottom as f32 - 1.0);
        (right > left && bottom > top).then_some(Self {
            x: (left + right) / 2.0 + offset,
            y: (top + bottom) / 2.0 + offset,
            across: (right - left) / 2.0,
            down: (bottom - top) / 2.0,
        })
    }

    fn at(self, angle: f32) -> (f32, f32) {
        (
            self.x + self.across * angle.cos(),
            self.y + self.down * angle.sin(),
        )
    }

    /// The angle at which the ray from the middle through `point` crosses
    /// the ellipse. `offset` is what its middle was moved by.
    fn angle_to(self, point: (i32, i32), offset: f32) -> f32 {
        let x = (point.0 as f32 + offset - self.x) / self.across;
        let y = (point.1 as f32 + offset - self.y) / self.down;
        y.atan2(x)
    }

    /// Adds the part from the ray through `start` counterclockwise to the
    /// ray through `end`, all of it if they are the same, to `path`, which
    /// is at its first point already.
    fn arc(self, path: &mut PathBuilder, start: f32, end: f32) {
        // Counterclockwise on the screen is down in angle: y grows downward.
        let mut sweep = (start - end).rem_euclid(TAU);
        if sweep < 1e-4 {
            sweep = TAU;
        }
        let pieces = (sweep / FRAC_PI_2).ceil().max(1.0);
        let step = -sweep / pieces;
        let reach = 4.0 / 3.0 * (step / 4.0).tan();
        for piece in 0..pieces as i32 {
            let from = start + step * piece as f32;
            let to = from + step;
            let ((x0, y0), (x1, y1)) = (self.at(from), self.at(to));
            path.cubic_to(
                x0 - reach * self.across * from.sin(),
                y0 + reach * self.down * from.cos(),
                x1 + reach * self.across * to.sin(),
                y1 - reach * self.down * to.cos(),
                x1,
                y1,
            );
        }
    }
}

/// Where the middle of a pen `width` wide is within the pixel it is at: in
/// its middle for an odd width, at its left and top edges for an even one.
fn pen_offset(width: i32) -> f32 {
    if width % 2 == 0 { 0.0 } else { 0.5 }
}

/// Half of `size`, rounded up.
fn half_up(size: i32) -> i32 {
    size / 2 + size % 2
}

/// A box with corners rounded by `across` and `down` (half the ellipse).
fn rounded_path(
    (left, top): (f32, f32),
    (right, bottom): (f32, f32),
    (across, down): (f32, f32),
) -> Option<Path> {
    // From a corner's middle to its control points.
    let (x, y) = (across * (1.0 - QUARTER), down * (1.0 - QUARTER));
    let mut path = PathBuilder::new();
    path.move_to(left + across, top);
    path.line_to(right - across, top);
    path.cubic_to(right - x, top, right, top + y, right, top + down);
    path.line_to(right, bottom - down);
    path.cubic_to(right, bottom - y, right - x, bottom, right - across, bottom);
    path.line_to(left + across, bottom);
    path.cubic_to(left + x, bottom, left, bottom - y, left, bottom - down);
    path.line_to(left, top + down);
    path.cubic_to(left, top + y, left + x, top, left + across, top);
    path.close();
    path.finish()
}

/// The area a pen `width` wide along `path` covers.
fn stroked(path: &Path, width: f32, cap: LineCap, join: LineJoin) -> Option<Path> {
    let stroke = Stroke {
        width,
        line_cap: cap,
        line_join: join,
        ..Stroke::default()
    };
    path.stroke(&stroke, 1.0)
}

impl Corner {
    fn new(size: CornerSize) -> Option<Self> {
        let CornerSize {
            across,
            down,
            width,
        } = size;
        // To the first column and row the straight edges cover alone.
        let (columns, rows) = (half_up(width + across), half_up(width + down));
        let (right, bottom) = (columns as f32, rows as f32);
        let (rx, ry) = (across as f32 / 2.0, down as f32 / 2.0);
        let edge = width as f32 / 2.0;
        let mut path = PathBuilder::new();
        path.move_to(edge, bottom);
        path.line_to(edge, edge + ry);
        path.cubic_to(
            edge,
            edge + ry * (1.0 - QUARTER),
            edge + rx * (1.0 - QUARTER),
            edge,
            edge + rx,
            edge,
        );
        path.line_to(right, edge);
        let path = if width == 0 {
            path.line_to(right, bottom);
            path.close();
            path.finish()?
        } else {
            stroked(
                &path.finish()?,
                width as f32,
                LineCap::Butt,
                LineJoin::Round,
            )?
        };
        let mut mask = Mask::new(columns as u32, rows as u32)?;
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        Some(Self {
            size,
            columns,
            rows,
            coverage: mask.take(),
        })
    }

    /// The corner of that size, kept for the next box like it.
    fn of(size: CornerSize) -> Option<Rc<Self>> {
        CORNERS.with_borrow_mut(|corners| {
            if let Some(corner) = corners.iter().find(|corner| corner.size == size) {
                return Some(corner.clone());
            }
            let corner = Rc::new(Self::new(size)?);
            if corners.len() >= CORNER_CACHE {
                corners.remove(0);
            }
            corners.push(corner.clone());
            Some(corner)
        })
    }
}

impl Pixels {
    /// Fills the inside of `path`, each row `y` of the surface in `color(y)`.
    fn fill_path(&mut self, path: &Path, rule: FillRule, color: impl Fn(i32) -> u32) {
        let bounds = path.bounds();
        // `tiny-skia` counts in fixed point and would overflow.
        let far = |edge: f32| edge.abs() > PATH_LIMIT;
        if far(bounds.left()) || far(bounds.top()) || far(bounds.right()) || far(bounds.bottom()) {
            return;
        }
        let area = Rect {
            left: bounds.left().floor() as i32,
            top: bounds.top().floor() as i32,
            right: bounds.right().ceil() as i32,
            bottom: bounds.bottom().ceil() as i32,
        };
        if !self.visible(area) {
            return;
        }
        // All of it that is on the surface, not only what shows: cut off
        // elsewhere, `tiny-skia` rounds some edges another way, and a part
        // redrawn later has to match the rest.
        let area = intersection(area, self.bounds());
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let mut coverage = MASK.take();
        coverage.clear();
        coverage.resize(width as usize * height as usize, 0);
        let Some(mut mask) = IntSize::from_wh(width as u32, height as u32)
            .and_then(|size| Mask::from_vec(coverage, size))
        else {
            return;
        };
        let to_mask = Transform::from_translate(-(area.left as f32), -(area.top as f32));
        mask.fill_path(path, rule, true, to_mask);
        let coverage = mask.take();
        self.blend_coverage(area, color, |column, row| {
            coverage[row * width as usize + column]
        });
        MASK.set(coverage);
    }

    fn stroke_path(&mut self, path: &Path, color: u32, width: i32, cap: LineCap) {
        if let Some(path) = stroked(path, width as f32, cap, LineJoin::Round) {
            self.fill_path(&path, FillRule::Winding, |_| color);
        }
    }

    /// Fills and outlines a closed `path`.
    fn paint_path(&mut self, path: &Path, (fill, stroke): Paint) {
        if let Some(color) = fill {
            // As GDI fills polygons that cross themselves.
            self.fill_path(path, FillRule::EvenOdd, |_| color);
        }
        if let Some((color, width)) = stroke {
            self.stroke_path(path, color, width.max(1), LineCap::Butt);
        }
    }

    /// Draws `corner` at each corner of `outer`.
    fn corners(&mut self, outer: Rect, corner: &Corner, color: impl Fn(i32) -> u32) {
        let (columns, rows) = (corner.columns as usize, corner.rows as usize);
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let left = if right {
                outer.right - corner.columns
            } else {
                outer.left
            };
            let top = if bottom {
                outer.bottom - corner.rows
            } else {
                outer.top
            };
            let area = Rect {
                left,
                top,
                right: left + corner.columns,
                bottom: top + corner.rows,
            };
            self.blend_coverage(area, &color, |column, row| {
                let column = if right { columns - 1 - column } else { column };
                let row = if bottom { rows - 1 - row } else { row };
                corner.coverage[row * columns + column]
            });
        }
    }

    pub(super) fn rounded_fill(&mut self, rect: Rect, corner: i32, color: u32) {
        // Without an outline GDI leaves out the last column and row.
        let rect = Rect {
            right: rect.right.saturating_sub(1),
            bottom: rect.bottom.saturating_sub(1),
            ..rect
        };
        self.rounded_box(rect, corner, |_| color);
    }

    /// `top` at the first row of `rect` to nearly `bottom` at its last, as
    /// GDI's GradientFill. It covers all of `rect`, unlike `rounded_fill`.
    pub(super) fn gradient(&mut self, rect: Rect, corner: i32, top: u32, bottom: u32) {
        let height = i64::from(rect.bottom) - i64::from(rect.top);
        self.rounded_box(rect, corner, |y| {
            let along = i64::from(y) - i64::from(rect.top);
            let part = |shift: u32| {
                // In 1/256 steps, which GDI's vertices are given in.
                let of = |color: u32| i64::from((color >> shift) & 0xff) * 257;
                let value = (of(top) * (height - along) + of(bottom) * along) / height;
                ((value >> 8) as u32) << shift
            };
            part(0) | part(8) | part(16)
        });
    }

    /// Fills all of `rect` but its rounded corners, each row `y` of the
    /// surface in `color(y)`.
    fn rounded_box(&mut self, rect: Rect, corner: i32, color: impl Fn(i32) -> u32) {
        if is_empty(rect) || !self.visible(rect) {
            return;
        }
        let width = rect.right.saturating_sub(rect.left);
        let height = rect.bottom.saturating_sub(rect.top);
        let (across, down) = (corner.min(width), corner.min(height));
        if across <= 1 || down <= 1 {
            self.fill_rows(rect, color);
            return;
        }
        let size = CornerSize {
            across,
            down,
            width: 0,
        };
        let (columns, rows) = (half_up(across), half_up(down));
        // Corners that share a middle column or row are drawn as one shape.
        if across.max(down) > CORNER_LIMIT || columns * 2 > width || rows * 2 > height {
            if let Some(path) = rounded_path(
                (rect.left as f32, rect.top as f32),
                (rect.right as f32, rect.bottom as f32),
                (across as f32 / 2.0, down as f32 / 2.0),
            ) {
                self.fill_path(&path, FillRule::Winding, color);
            }
            return;
        }
        let Some(corner) = Corner::of(size) else {
            return;
        };
        let (top, bottom) = (rect.top + rows, rect.bottom - rows);
        self.fill_rows(
            Rect {
                top,
                bottom,
                ..rect
            },
            &color,
        );
        for (top, bottom) in [(rect.top, top), (bottom, rect.bottom)] {
            let between = Rect {
                left: rect.left + columns,
                top,
                right: rect.right - columns,
                bottom,
            };
            self.fill_rows(between, &color);
        }
        self.corners(rect, &corner, color);
    }

    /// What a pen `width` wide along the edge of `rect` covers: from the
    /// outer rectangle to the inner one, which may be empty.
    fn frame(rect: Rect, width: i32) -> (Rect, Rect) {
        let before = width / 2;
        let after = width - before;
        let outer = Rect {
            left: rect.left.saturating_sub(before),
            top: rect.top.saturating_sub(before),
            right: rect.right.saturating_sub(1).saturating_add(after),
            bottom: rect.bottom.saturating_sub(1).saturating_add(after),
        };
        let inner = Rect {
            left: outer.left.saturating_add(width),
            top: outer.top.saturating_add(width),
            right: outer.right.saturating_sub(width),
            bottom: outer.bottom.saturating_sub(width),
        };
        (outer, inner)
    }

    pub(super) fn stroke_rect(&mut self, rect: Rect, color: u32, width: i32) {
        if is_empty(rect) {
            return;
        }
        let (outer, inner) = Self::frame(rect, width.max(1));
        if is_empty(inner) {
            self.fill(outer, color);
            return;
        }
        let edges = [
            Rect {
                bottom: inner.top,
                ..outer
            },
            Rect {
                top: inner.bottom,
                ..outer
            },
            Rect {
                left: outer.left,
                right: inner.left,
                ..inner
            },
            Rect {
                left: inner.right,
                right: outer.right,
                ..inner
            },
        ];
        for edge in edges {
            self.fill(edge, color);
        }
    }

    /// Dots three pen widths long, as far apart, clockwise from the top left.
    /// GDI has dots only for a pen one pixel wide and draws a wider one
    /// solid; here they stay dots at every scale.
    pub(super) fn dotted_rect(&mut self, rect: Rect, color: u32, width: i32) {
        let width = width.max(1);
        if is_empty(rect) {
            return;
        }
        let (outer, inner) = Self::frame(rect, width);
        if is_empty(inner) {
            self.fill(outer, color);
            return;
        }
        let across = i64::from(inner.right) - i64::from(outer.left);
        let down = i64::from(inner.bottom) - i64::from(outer.top);
        // Each side: where it starts, which way it goes, and its length.
        let sides = [
            (outer.left, 1, across),
            (outer.top, 1, down),
            (outer.right.saturating_sub(1), -1, across),
            (outer.bottom.saturating_sub(1), -1, down),
        ];
        let mut before = 0;
        for (side, (start, way, length)) in sides.into_iter().enumerate() {
            let limit = if side % 2 == 0 {
                self.width
            } else {
                self.height
            };
            // Only the part on the surface, which may be far along the side.
            for place in 0..limit {
                let step = (i64::from(place) - i64::from(start)) * way;
                let along = before + step;
                if !(0..length).contains(&step) || along / (i64::from(width) * 3) % 2 != 0 {
                    continue;
                }
                let next = place + 1;
                let dot = match side {
                    0 => (place, outer.top, next, inner.top),
                    1 => (inner.right, place, outer.right, next),
                    2 => (place, inner.bottom, next, outer.bottom),
                    _ => (outer.left, place, inner.left, next),
                };
                let (left, top, right, bottom) = dot;
                self.fill(
                    Rect {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    color,
                );
            }
            before += length;
        }
    }

    pub(super) fn stroke_round_rect(&mut self, rect: Rect, corner: i32, color: u32, width: i32) {
        let width = width.max(1);
        if is_empty(rect) {
            return;
        }
        let across = corner.min(rect.right.saturating_sub(rect.left) - 1);
        let down = corner.min(rect.bottom.saturating_sub(rect.top) - 1);
        if across <= 1 || down <= 1 {
            self.stroke_rect(rect, color, width);
            return;
        }
        let (outer, inner) = Self::frame(rect, width);
        let (columns, rows) = (
            half_up(width.saturating_add(across)),
            half_up(width.saturating_add(down)),
        );
        let (left, right) = (
            outer.left.saturating_add(columns),
            outer.right.saturating_sub(columns),
        );
        let (top, bottom) = (
            outer.top.saturating_add(rows),
            outer.bottom.saturating_sub(rows),
        );
        if across.max(down).max(width) > CORNER_LIMIT || left > right || top > bottom {
            let offset = pen_offset(width);
            if let Some(path) = rounded_path(
                (rect.left as f32 + offset, rect.top as f32 + offset),
                (
                    (rect.right - 1) as f32 + offset,
                    (rect.bottom - 1) as f32 + offset,
                ),
                (across as f32 / 2.0, down as f32 / 2.0),
            ) {
                self.stroke_path(&path, color, width, LineCap::Butt);
            }
            return;
        }
        let Some(corner) = Corner::of(CornerSize {
            across,
            down,
            width,
        }) else {
            return;
        };
        let edges = [
            Rect {
                left,
                top: outer.top,
                right,
                bottom: inner.top,
            },
            Rect {
                left,
                top: inner.bottom,
                right,
                bottom: outer.bottom,
            },
            Rect {
                left: outer.left,
                top,
                right: inner.left,
                bottom,
            },
            Rect {
                left: inner.right,
                top,
                right: outer.right,
                bottom,
            },
        ];
        for edge in edges {
            self.fill(edge, color);
        }
        self.corners(outer, &corner, |_| color);
    }

    pub(super) fn ellipse(&mut self, rect: Rect, paint: Paint) {
        let offset = paint.1.map_or(0.0, |(_, width)| pen_offset(width.max(1)));
        let Some(oval) = Oval::inside(rect, offset) else {
            return;
        };
        let path = tiny_skia::Rect::from_ltrb(
            oval.x - oval.across,
            oval.y - oval.down,
            oval.x + oval.across,
            oval.y + oval.down,
        )
        .and_then(PathBuilder::from_oval);
        if let Some(path) = path {
            self.paint_path(&path, paint);
        }
    }

    /// An ellipse around (`x`, `y`), which here is a place on the pixels'
    /// edges and not their middles, filled or drawn along its edge with a
    /// pen of that width inside it.
    pub(super) fn round(&mut self, (x, y): (f32, f32), radius: f32, color: u32, pen: Option<f32>) {
        let radius = radius - pen.unwrap_or(0.0) / 2.0;
        if let Some(path) = PathBuilder::from_circle(x, y, radius) {
            self.fill_or_draw(&path, color, pen);
        }
    }

    /// A box with fully round ends, `size` big from (`x`, `y`), as `round`.
    pub(super) fn pill(
        &mut self,
        (x, y): (f32, f32),
        (width, height): (f32, f32),
        color: u32,
        pen: Option<f32>,
    ) {
        let inset = pen.unwrap_or(0.0) / 2.0;
        let (left, top) = (x + inset, y + inset);
        let (right, bottom) = (x + width - inset, y + height - inset);
        let radius = (right - left).min(bottom - top) / 2.0;
        if radius <= 0.0 {
            return;
        }
        if let Some(path) = rounded_path((left, top), (right, bottom), (radius, radius)) {
            self.fill_or_draw(&path, color, pen);
        }
    }

    fn fill_or_draw(&mut self, path: &Path, color: u32, pen: Option<f32>) {
        let Some(width) = pen else {
            self.fill_path(path, FillRule::Winding, |_| color);
            return;
        };
        if let Some(path) = stroked(path, width, LineCap::Butt, LineJoin::Round) {
            self.fill_path(&path, FillRule::Winding, |_| color);
        }
    }

    pub(super) fn arc(
        &mut self,
        rect: Rect,
        start: (i32, i32),
        end: (i32, i32),
        color: u32,
        width: i32,
    ) {
        let width = width.max(1);
        let offset = pen_offset(width);
        let Some(oval) = Oval::inside(rect, offset) else {
            return;
        };
        let (start, end) = (oval.angle_to(start, offset), oval.angle_to(end, offset));
        let mut path = PathBuilder::new();
        let (x, y) = oval.at(start);
        path.move_to(x, y);
        oval.arc(&mut path, start, end);
        if let Some(path) = path.finish() {
            self.stroke_path(&path, color, width, LineCap::Round);
        }
    }

    pub(super) fn pie(&mut self, rect: Rect, start: (i32, i32), end: (i32, i32), paint: Paint) {
        let offset = paint.1.map_or(0.0, |(_, width)| pen_offset(width.max(1)));
        let Some(oval) = Oval::inside(rect, offset) else {
            return;
        };
        let (start, end) = (oval.angle_to(start, offset), oval.angle_to(end, offset));
        let mut path = PathBuilder::new();
        path.move_to(oval.x, oval.y);
        let (x, y) = oval.at(start);
        path.line_to(x, y);
        oval.arc(&mut path, start, end);
        path.close();
        if let Some(path) = path.finish() {
            self.paint_path(&path, paint);
        }
    }

    /// The polygon through `points`.
    pub(super) fn shape(&mut self, points: impl Iterator<Item = (i32, i32)>, paint: Paint) {
        let offset = paint.1.map_or(0.0, |(_, width)| pen_offset(width.max(1)));
        let mut path = PathBuilder::new();
        for (x, y) in points {
            let (x, y) = (x as f32 + offset, y as f32 + offset);
            if path.is_empty() {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path.close();
        if let Some(path) = path.finish() {
            self.paint_path(&path, paint);
        }
    }

    pub(super) fn polyline(
        &mut self,
        points: impl Iterator<Item = (i32, i32)>,
        color: u32,
        width: i32,
    ) {
        let mut points: Vec<(i32, i32)> = points.collect();
        points.dedup();
        if points.len() < 2 {
            return;
        }
        if width > 1 {
            // A wide pen is round and draws its last point too.
            let offset = pen_offset(width);
            let points = points
                .iter()
                .map(|&(x, y)| (x as f32 + offset, y as f32 + offset));
            if let Some(path) = open_path(points) {
                self.stroke_path(&path, color, width, LineCap::Round);
            }
            return;
        }
        if points
            .windows(2)
            .all(|pair| pair[0].0 == pair[1].0 || pair[0].1 == pair[1].1)
        {
            for pair in points.windows(2) {
                self.straight_line(pair[0], pair[1], color);
            }
            return;
        }
        // Half a pixel back at both ends: the first pixel is covered whole
        // and the last not at all.
        let half_step = |from: (i32, i32), to: (i32, i32)| {
            // As they may be further apart than an `i32` holds.
            let (x, y) = (to.0 as f32 - from.0 as f32, to.1 as f32 - from.1 as f32);
            let steps = x.abs().max(y.abs());
            (x / steps / 2.0, y / steps / 2.0)
        };
        let last = points.len() - 1;
        let first_back = half_step(points[0], points[1]);
        let last_back = half_step(points[last - 1], points[last]);
        let middles = points.iter().enumerate().map(|(index, &(x, y))| {
            let back = if index == 0 {
                first_back
            } else if index == last {
                last_back
            } else {
                (0.0, 0.0)
            };
            (x as f32 + 0.5 - back.0, y as f32 + 0.5 - back.1)
        });
        if let Some(path) = open_path(middles) {
            self.stroke_path(&path, color, 1, LineCap::Butt);
        }
    }

    /// An upright or level line a pixel wide, without its last pixel.
    fn straight_line(&mut self, from: (i32, i32), to: (i32, i32), color: u32) {
        let span = |from: i32, to: i32| match to.cmp(&from) {
            std::cmp::Ordering::Greater => (from, to),
            std::cmp::Ordering::Less => (to.saturating_add(1), from.saturating_add(1)),
            std::cmp::Ordering::Equal => (from, from.saturating_add(1)),
        };
        let (left, right) = span(from.0, to.0);
        let (top, bottom) = span(from.1, to.1);
        self.fill(
            Rect {
                left,
                top,
                right,
                bottom,
            },
            color,
        );
    }
}

/// Joined lines through `points`.
fn open_path(points: impl Iterator<Item = (f32, f32)>) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (x, y) in points {
        if path.is_empty() {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path.finish()
}
