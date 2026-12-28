//! What waits to be redrawn: a short list of rectangles.

use lightline::geometry::Rect;

/// More rectangles than this are joined into one around them all: a list
/// that long costs more to go through than drawing a little too much.
const MOST: usize = 24;

/// A part of the window, of any shape.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::windows_app) struct Damage(Vec<Rect>);

fn is_empty(rect: Rect) -> bool {
    rect.right <= rect.left || rect.bottom <= rect.top
}

fn common(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

/// The smallest rectangle around both.
fn around(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// What of `rect` is outside `hole`, as up to four rectangles.
fn outside(rect: Rect, hole: Rect) -> impl Iterator<Item = Rect> {
    let hole = common(rect, hole);
    let parts = if is_empty(hole) {
        [rect, Rect::default(), Rect::default(), Rect::default()]
    } else {
        let beside = Rect {
            top: hole.top,
            bottom: hole.bottom,
            ..rect
        };
        [
            Rect {
                bottom: hole.top,
                ..rect
            },
            Rect {
                top: hole.bottom,
                ..rect
            },
            Rect {
                right: hole.left,
                ..beside
            },
            Rect {
                left: hole.right,
                ..beside
            },
        ]
    };
    parts.into_iter().filter(|part| !is_empty(*part))
}

impl Damage {
    pub(in crate::windows_app) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Its rectangles. They may overlap.
    pub(super) fn rects(&self) -> &[Rect] {
        &self.0
    }

    /// The smallest rectangle around it.
    pub(super) fn bounds(&self) -> Rect {
        self.0.iter().copied().reduce(around).unwrap_or_default()
    }

    /// Adds `rect`, as far as it's in `window`.
    pub(super) fn add(&mut self, rect: Rect, window: Rect) {
        let rect = common(rect, window);
        let covered = |by: Rect, rect: Rect| common(by, rect) == rect;
        if is_empty(rect) || self.0.iter().any(|known| covered(*known, rect)) {
            return;
        }
        self.0.retain(|known| !covered(rect, *known));
        self.0.push(rect);
        if self.0.len() > MOST {
            self.0 = vec![self.bounds()];
        }
    }

    /// Whether all of it lies inside `areas`.
    pub(in crate::windows_app) fn within(&self, areas: &[Rect]) -> bool {
        let mut left = self.0.clone();
        for area in areas {
            left = left
                .into_iter()
                .flat_map(|rect| outside(rect, *area))
                .collect();
        }
        left.is_empty()
    }

    /// Only what of it lies in `area`, moved down by `shift` and still in
    /// it. Always true: that can't fail here, as it can on Windows.
    pub(in crate::windows_app) fn scroll(&mut self, area: Rect, shift: i32) -> bool {
        self.0 = self
            .0
            .iter()
            .map(|rect| {
                let part = common(*rect, area);
                let moved = Rect {
                    top: part.top + shift,
                    bottom: part.bottom + shift,
                    ..part
                };
                if is_empty(part) {
                    part
                } else {
                    common(moved, area)
                }
            })
            .filter(|rect| !is_empty(*rect))
            .collect();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = rect(0, 0, 200, 200);

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn damage(areas: &[Rect]) -> Damage {
        let mut damage = Damage::default();
        for area in areas {
            damage.add(*area, WINDOW);
        }
        damage
    }

    // The first two are Windows' own (platform/windows/paint.rs): the same
    // answers on every system.
    #[test]
    fn damage_is_within_areas_that_cover_it_together() {
        let typed = damage(&[rect(10, 10, 50, 20), rect(0, 90, 100, 100)]);
        assert!(typed.within(&[rect(10, 0, 50, 50), rect(0, 90, 100, 100)]));
        assert!(typed.within(&[
            rect(0, 0, 30, 50),
            rect(30, 0, 60, 50),
            rect(0, 90, 100, 100)
        ]));
        assert!(!typed.within(&[rect(10, 0, 50, 50)]));
        assert!(!typed.within(&[rect(10, 0, 49, 50), rect(0, 90, 100, 100)]));
    }

    #[test]
    fn scrolled_damage_stays_in_its_area() {
        let pane = rect(0, 0, 100, 100);
        let mut row = damage(&[rect(0, 40, 200, 60)]);
        assert!(row.scroll(pane, -20));
        assert!(!row.is_empty());
        assert!(row.within(&[rect(0, 20, 100, 40)]));
        assert!(!row.within(&[rect(0, 21, 100, 40)]));
        assert!(row.scroll(pane, -100));
        assert!(row.is_empty());
        // What was outside doesn't scroll in.
        let mut below = damage(&[rect(0, 100, 100, 120)]);
        assert!(below.scroll(pane, -20));
        assert!(below.is_empty());
    }

    #[test]
    fn a_hole_leaves_what_is_around_it() {
        let whole = damage(&[rect(0, 0, 100, 100)]);
        let hole = rect(40, 40, 60, 60);
        assert!(!whole.within(&[hole]));
        let frame = [
            rect(0, 0, 100, 40),
            rect(0, 60, 100, 100),
            rect(0, 40, 40, 60),
            rect(60, 40, 100, 60),
        ];
        assert!(!whole.within(&frame));
        assert!(whole.within(&[&frame[..], &[hole]].concat()));
    }

    #[test]
    fn what_is_already_there_or_outside_adds_nothing() {
        let mut one = damage(&[rect(10, 10, 50, 50)]);
        one.add(rect(20, 20, 30, 30), WINDOW);
        one.add(rect(300, 0, 400, 10), WINDOW);
        one.add(rect(5, 5, 5, 90), WINDOW);
        assert_eq!(one.rects(), [rect(10, 10, 50, 50)]);
        one.add(rect(0, 0, 500, 100), WINDOW);
        assert_eq!(one.rects(), [rect(0, 0, 200, 100)]);
        let rows: Vec<Rect> = (0..60)
            .map(|row| rect(row, row * 3, 100, row * 3 + 1))
            .collect();
        let many = damage(&rows);
        assert!(many.rects().len() <= MOST + 1);
        assert!(rows.iter().all(|row| damage(&[*row]).within(many.rects())));
    }
}
