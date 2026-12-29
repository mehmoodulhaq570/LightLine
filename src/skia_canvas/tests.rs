//! Shapes, clips and surfaces, pixel by pixel. What each call covers is
//! what GDI covers for `GdiCanvas` on Windows; the edges `tiny-skia`
//! smooths are only checked for being touched or not.

use super::surface::{mix, pixel};
use super::*;

/// A color as the UI gives it, and as its pixels are stored.
pub(super) const INK: u32 = 0x33_22_11;
pub(super) const INK_PIXEL: u32 = 0x11_22_33;

pub(super) fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) fn surface(width: i32, height: i32) -> Surface {
    Surface::new(width, height).expect("a surface with pixels")
}

/// Every pixel, row by row.
pub(super) fn pixels(surface: &Surface) -> Vec<u32> {
    let (width, height) = (surface.width(), surface.height());
    let mut target = vec![0; (width * height) as usize];
    surface.copy_to(rect(0, 0, width, height), &mut target, width as usize);
    target
}

pub(super) fn at(surface: &Surface, x: i32, y: i32) -> u32 {
    pixels(surface)[(y * surface.width() + x) as usize]
}

/// The surface as text: `.` is untouched, `#` the ink, `+` in between.
fn picture(surface: &Surface) -> Vec<String> {
    pixels(surface)
        .chunks(surface.width() as usize)
        .map(|row| {
            row.iter()
                .map(|pixel| match *pixel {
                    0 => '.',
                    INK_PIXEL => '#',
                    _ => '+',
                })
                .collect()
        })
        .collect()
}

/// What `draw` draws on a black surface.
fn drawn(width: i32, height: i32, draw: impl FnOnce(SkiaCanvas)) -> Surface {
    let surface = surface(width, height);
    draw(surface.canvas());
    surface
}

/// A surface whose row `y` is all `y + 1`.
fn numbered_rows(width: i32, height: i32) -> Surface {
    drawn(width, height, |c| {
        for y in 0..height {
            c.fill(rect(0, y, width, y + 1), ((y + 1) as u32) << 16);
        }
    })
}

#[test]
fn colors_are_stored_for_the_screen() {
    let surface = drawn(1, 1, |c| c.fill(rect(0, 0, 1, 1), INK));
    assert_eq!(at(&surface, 0, 0), INK_PIXEL);
    assert_eq!(pixel(0xff_00_00_ff), 0xff_00_00);
}

#[test]
fn mixing_rounds_as_alpha_blend_does() {
    for alpha in 0..=255 {
        for over in (0..=255).step_by(5) {
            for under in (0..=255).step_by(5) {
                let part = (over * alpha + under * (255 - alpha) + 127) / 255;
                assert_eq!(
                    mix(under * 0x01_01_01, over * 0x01_01_01, alpha),
                    part * 0x01_01_01,
                    "{over} at {alpha} on {under}"
                );
            }
        }
    }
}

#[test]
fn a_fill_moves_with_the_origin() {
    let surface = drawn(6, 4, |c| {
        c.set_origin(1, 1);
        c.fill(rect(0, 0, 3, 2), INK);
    });
    assert_eq!(picture(&surface), ["......", ".###..", ".###..", "......"]);
    // An origin isn't added to the one before it.
    let surface = drawn(4, 2, |c| {
        c.set_origin(1, 1);
        c.set_origin(2, 0);
        c.fill(rect(0, 0, 1, 1), INK);
    });
    assert_eq!(picture(&surface), ["..#.", "...."]);
}

#[test]
fn fills_stop_at_the_edges_and_inside_out_ones_draw_nothing() {
    let surface = drawn(3, 2, |c| {
        c.fill(rect(2, 0, 1, 2), INK);
        c.fill(rect(0, 1, 3, 1), INK);
        c.fill(rect(-5, 1, i32::MAX, i32::MAX), INK);
    });
    assert_eq!(picture(&surface), ["...", "###"]);
}

#[test]
fn a_clip_narrows_until_restore_and_stays_where_it_was_set() {
    let everything = rect(-99, -99, 99, 99);
    let surface = drawn(6, 4, |c| {
        let saved = c.save();
        c.set_origin(1, 0);
        c.clip(rect(0, 1, 4, 4));
        c.set_origin(0, 0);
        c.clip(rect(0, 0, 3, 3));
        c.fill(everything, INK);
        assert!(c.visible(rect(2, 2, 6, 4)));
        assert!(!c.visible(rect(3, 0, 6, 4)));
        assert!(!c.visible(rect(1, 1, 1, 2)));
        c.restore(saved);
        assert!(c.visible(rect(3, 0, 6, 4)));
    });
    assert_eq!(picture(&surface), ["......", ".##...", ".##...", "......"]);
}

#[test]
fn restore_puts_the_origin_back_and_drops_later_saves() {
    let surface = drawn(4, 1, |c| {
        let first = c.save();
        c.set_origin(3, 0);
        let second = c.save();
        c.set_origin(2, 0);
        c.restore(first);
        c.fill(rect(0, 0, 1, 1), INK);
        // Nothing is saved there any more.
        c.restore(second);
        c.fill(rect(1, 0, 2, 1), INK);
    });
    assert_eq!(picture(&surface), ["##.."]);
}

#[test]
fn a_clip_of_overlapping_rectangles_draws_once() {
    let white = drawn(6, 3, |c| c.fill(rect(0, 0, 6, 3), 0xff_ff_ff));
    let surface = drawn(6, 3, |c| {
        c.clip_to(&[rect(0, 0, 4, 2), rect(2, 1, 6, 3), rect(1, 0, 2, 1)]);
        c.blend(rect(0, 0, 6, 3), white.canvas(), 128);
        assert!(c.fully_visible(rect(0, 0, 4, 2)));
        assert!(c.fully_visible(rect(2, 1, 6, 3)));
        // Partly in one, partly in the other.
        assert!(c.fully_visible(rect(3, 0, 4, 3)));
        assert!(!c.fully_visible(rect(0, 0, 5, 2)));
        assert!(!c.visible(rect(4, 0, 6, 1)));
        assert!(!c.visible(rect(0, 2, 2, 3)));
        assert!(c.visible(rect(0, 0, 9, 9)));
    });
    let half = 0x80_80_80;
    assert_eq!(
        pixels(&surface),
        [
            [half, half, half, half, 0, 0],
            [half; 6],
            [0, 0, half, half, half, half]
        ]
        .concat()
    );
}

#[test]
fn without_a_clip_everything_is_visible() {
    let surface = surface(4, 4);
    let c = surface.canvas();
    assert!(c.fully_visible(rect(-5, -5, 100, 100)));
    assert!(!c.visible(rect(4, 0, 9, 9)));
    c.clip(rect(0, 0, 4, 4));
    assert!(c.fully_visible(rect(0, 0, 4, 4)));
    assert!(!c.fully_visible(rect(0, 0, 5, 4)));
}

#[test]
fn clip_bounds_are_around_the_clip_from_the_origin() {
    let surface = surface(9, 7);
    let c = surface.canvas();
    assert_eq!(c.clip_bounds(), rect(0, 0, 9, 7));
    c.clip_to(&[rect(1, 2, 3, 4), rect(5, 3, 99, 6)]);
    assert_eq!(c.clip_bounds(), rect(1, 2, 9, 6));
    c.set_origin(2, 1);
    assert_eq!(c.clip_bounds(), rect(-1, 1, 7, 5));
    c.clip(rect(50, 50, 60, 60));
    c.set_origin(0, 0);
    assert_eq!(c.clip_bounds(), rect(0, 0, 0, 0));
}

#[test]
fn pixels_are_put_inside_the_clip() {
    let picture = [1, 2, 3, 0xff_00_00_04, 5, 6, 7];
    let surface = drawn(4, 3, |c| {
        c.set_origin(1, 0);
        // Three columns: two rows, and one pixel left over.
        c.pixels(-2, 1, 3, &picture);
        c.pixels(0, 0, 0, &picture);
        c.clip(rect(1, 0, 2, 9));
        c.pixels(0, 0, 3, &picture);
    });
    assert_eq!(pixels(&surface), [0, 0, 2, 0, 2, 3, 5, 0, 5, 6, 0, 0]);
}

#[test]
fn a_gradient_covers_its_whole_box() {
    let blue = 0xff_00_00;
    let surface = drawn(4, 5, |c| c.gradient(rect(0, 0, 3, 4), 0, 0, blue));
    // Quarters of the way from 0 to 255, never quite there.
    let expected = [0, 63, 127, 191].map(|value| [value, value, value, 0]);
    assert_eq!(pixels(&surface)[..16], expected.concat());
    assert_eq!(pixels(&surface)[16..], [0; 4]);

    let round = drawn(20, 20, |c| c.gradient(rect(0, 0, 20, 20), 8, INK, INK));
    assert_symmetric(&round, rect(0, 0, 20, 20));
    for (x, y) in [(10, 0), (0, 10), (19, 10), (10, 19), (10, 10)] {
        assert_eq!(at(&round, x, y), INK_PIXEL, "({x}, {y})");
    }
    assert_ne!(at(&round, 0, 0), INK_PIXEL);
}

#[test]
fn blend_mixes_the_sources_top_left() {
    let under = |c: SkiaCanvas| c.fill(rect(0, 0, 4, 1), 200 << 16);
    let source = drawn(2, 1, |c| c.fill(rect(0, 0, 2, 1), 50 << 16));
    let blended = |alpha: u8, dest: Rect| {
        let surface = drawn(4, 1, |c| {
            under(c);
            c.blend(dest, source.canvas(), alpha);
        });
        pixels(&surface)
    };
    let dest = rect(1, 0, 3, 1);
    assert_eq!(blended(0, dest), [200, 200, 200, 200]);
    // (50 × 100 + 200 × 155) / 255 = 141.2
    assert_eq!(blended(100, dest), [200, 141, 141, 200]);
    assert_eq!(blended(255, dest), [200, 50, 50, 200]);
    // Only as far as the source goes.
    assert_eq!(blended(255, rect(1, 0, 4, 1)), [200, 50, 50, 200]);
    assert_eq!(blended(255, rect(-1, 0, 1, 1)), [50, 200, 200, 200]);
}

#[test]
fn a_surface_blended_with_itself_stays() {
    let surface = drawn(2, 1, |c| {
        c.fill(rect(0, 0, 1, 1), INK);
        c.blend(rect(1, 0, 2, 1), c, 255);
    });
    assert_eq!(picture(&surface), ["#."]);
}

#[test]
fn rows_move_both_ways() {
    let column = |surface: &Surface, x: i32| -> Vec<u32> {
        (0..surface.height()).map(|y| at(surface, x, y)).collect()
    };
    let up = numbered_rows(3, 5);
    up.move_rows(rect(0, 0, 3, 3), -2);
    assert_eq!(column(&up, 0), [3, 4, 5, 4, 5]);
    assert_eq!(column(&up, 2), [3, 4, 5, 4, 5]);

    let down = numbered_rows(3, 5);
    down.move_rows(rect(1, 2, 2, 5), 2);
    assert_eq!(column(&down, 0), [1, 2, 3, 4, 5]);
    assert_eq!(column(&down, 1), [1, 2, 1, 2, 3]);
    assert_eq!(column(&down, 2), [1, 2, 3, 4, 5]);

    // There is no row above the first one to take.
    let edge = numbered_rows(3, 5);
    edge.move_rows(rect(0, 0, 3, 2), 1);
    assert_eq!(column(&edge, 0), [1, 1, 3, 4, 5]);
}

#[test]
fn copies_ignore_clips_and_stay_inside() {
    let source = numbered_rows(2, 3);
    source.canvas().clip(rect(0, 0, 0, 0));
    let copy = surface(4, 3);
    copy.canvas().clip(rect(0, 0, 0, 0));
    copy.copy_from(source.canvas(), rect(1, 1, 9, 9), (2, 0));
    assert_eq!(pixels(&copy), [0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
    copy.copy_from(source.canvas(), rect(0, 0, 2, 1), (-1, 2));
    assert_eq!(pixels(&copy), [0, 0, 2, 0, 0, 0, 3, 0, 1, 0, 0, 0]);

    // A window's buffer with longer rows, and fewer of them.
    let mut target = [7; 8];
    source.copy_to(rect(-3, 0, 99, 99), &mut target, 4);
    assert_eq!(target, [1, 1, 7, 7, 2, 2, 7, 7]);
    source.copy_to(rect(1, 1, 2, 2), &mut target, 4);
    assert_eq!(target, [1, 1, 7, 7, 2, 2, 7, 7]);
}

#[test]
fn a_canvas_outlives_a_resize_but_not_its_surface() {
    assert!(Surface::new(0, 5).is_none());
    let mut first = drawn(2, 2, |c| {
        c.fill(rect(0, 0, 2, 2), INK);
        c.clip(rect(0, 0, 1, 1));
    });
    let c = first.canvas();
    assert!(!first.resize(3, 0));
    assert_eq!((first.width(), first.height()), (2, 2));
    assert!(first.resize(3, 1));
    assert_eq!(picture(&first), ["..."]);
    c.fill(rect(1, 0, 3, 1), INK);
    assert_eq!(picture(&first), [".##"]);

    drop(first);
    // Takes the freed place, which the old canvas must not reach.
    let second = surface(3, 1);
    c.fill(rect(0, 0, 3, 1), INK);
    assert_eq!(c.measure(None, "text"), (0, 0));
    assert!(!c.visible(rect(0, 0, 3, 1)));
    assert_eq!(picture(&second), ["..."]);
}

#[test]
fn thin_lines_leave_out_their_last_pixel() {
    let surface = drawn(6, 5, |c| {
        c.line((1, 0), (4, 0), INK, 1);
        c.line((4, 1), (1, 1), INK, 1);
        c.line((0, 2), (0, 4), INK, 1);
        c.line((5, 4), (5, 2), INK, 0);
        c.line((3, 3), (3, 3), INK, 1);
    });
    assert_eq!(
        picture(&surface),
        [".###..", "..###.", "#.....", "#....#", ".....#"]
    );
    let corner = drawn(5, 3, |c| {
        c.set_origin(1, 0);
        c.polyline(&[(0, 0), (3, 0), (3, 2)], INK, 1);
        c.polyline(&[], INK, 1);
    });
    assert_eq!(picture(&corner), [".####", "....#", "....."]);
}

#[test]
fn a_slanted_line_leaves_out_its_last_pixel_too() {
    let surface = drawn(7, 7, |c| c.line((1, 1), (5, 5), INK, 1));
    for step in 1..5 {
        assert_ne!(at(&surface, step, step), 0, "pixel {step}");
    }
    assert_eq!(at(&surface, 0, 0), 0);
    assert_eq!(at(&surface, 5, 5), 0);
    assert_eq!(at(&surface, 1, 5), 0);
}

#[test]
fn a_wide_line_lies_around_its_points() {
    // Two wide: the row above the points and their own.
    let two = drawn(9, 5, |c| c.line((2, 2), (6, 2), INK, 2));
    // Three wide: one row either side.
    let three = drawn(9, 5, |c| c.line((2, 2), (6, 2), INK, 3));
    for x in 3..=5 {
        let column =
            |surface: &Surface| -> Vec<u32> { (0..5).map(|y| at(surface, x, y)).collect() };
        assert_eq!(column(&two), [0, INK_PIXEL, INK_PIXEL, 0, 0]);
        assert_eq!(column(&three), [0, INK_PIXEL, INK_PIXEL, INK_PIXEL, 0]);
    }
}

#[test]
fn a_boxs_outline_is_on_its_last_pixels() {
    let one = drawn(7, 5, |c| c.stroke_rect(rect(1, 1, 5, 4), INK, 1));
    assert_eq!(
        picture(&one),
        [".......", ".####..", ".#..#..", ".####..", "......."]
    );
    let two = drawn(8, 7, |c| c.stroke_rect(rect(2, 2, 7, 6), INK, 2));
    assert_eq!(
        picture(&two),
        [
            "........", ".######.", ".######.", ".##..##.", ".######.", ".######.", "........"
        ]
    );
    let dot = drawn(3, 3, |c| c.stroke_rect(rect(1, 1, 2, 2), INK, 1));
    assert_eq!(picture(&dot), ["...", ".#.", "..."]);
}

#[test]
fn a_dotted_box_has_three_on_and_three_off() {
    let surface = drawn(9, 9, |c| c.dotted_rect(rect(0, 0, 9, 9), INK, 1));
    assert_eq!(
        picture(&surface),
        [
            "###...###",
            "#........",
            "#........",
            ".........",
            "........#",
            "........#",
            "#.......#",
            "#........",
            "#...###..",
        ]
    );
}

#[test]
fn a_wide_dotted_box_stays_dotted() {
    // Unlike GDI's, which turns solid.
    let surface = drawn(13, 13, |c| c.dotted_rect(rect(1, 1, 13, 13), INK, 2));
    assert_eq!(
        picture(&surface),
        [
            "######.......",
            "######.....##",
            "...........##",
            "...........##",
            "##.........##",
            "##.........##",
            "##.........##",
            "##...........",
            "##...........",
            "##...........",
            ".............",
            ".....######..",
            ".....######..",
        ]
    );
}

#[test]
fn boxes_without_end_neither_stop_nor_hang_it() {
    let endless = rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    let wide = rect(i32::MIN, 0, i32::MAX, 9);
    let surface = drawn(12, 9, |c| {
        c.set_origin(5, 5);
        c.clip_to(&[rect(0, 0, 12, 9)]);
        assert!(!c.fully_visible(endless));
        assert!(!c.fully_visible(wide));
        assert!(c.visible(endless));
        for width in [1, 2, 3, i32::MAX] {
            c.dotted_rect(endless, INK, width);
            c.stroke_rect(endless, INK, width);
            c.stroke_round_rect(endless, i32::MAX, INK, width);
            c.line((i32::MIN, i32::MIN), (i32::MAX, i32::MAX), INK, width);
            c.line((i32::MIN, 3), (i32::MAX, 4), INK, width);
        }
        c.rounded_fill(endless, i32::MAX, INK);
        c.gradient(endless, i32::MAX, INK, INK);
        c.ellipse(endless, Some(INK), Some((INK, 1)));
        c.set_origin(0, 0);
        c.fill(endless, 0);
        c.dotted_rect(wide, INK, 1);
    });
    let top = &picture(&surface)[0];
    assert!(top.contains("...") && top.contains("###"), "{top}");
}

/// Whether the pixels of `area` are the same seen in a mirror, either way.
fn assert_symmetric(surface: &Surface, area: Rect) {
    let pixels = pixels(surface);
    let get = |x: i32, y: i32| pixels[(y * surface.width() + x) as usize];
    for y in area.top..area.bottom {
        for x in area.left..area.right {
            let (across, down) = (
                area.left + area.right - 1 - x,
                area.top + area.bottom - 1 - y,
            );
            assert_eq!(get(x, y), get(across, y), "({x}, {y}) and across");
            assert_eq!(get(x, y), get(x, down), "({x}, {y}) and down");
        }
    }
}

#[test]
fn a_rounded_box_ends_a_pixel_before_its_edges() {
    // Too small a corner to round.
    let square = drawn(6, 5, |c| c.rounded_fill(rect(0, 0, 5, 4), 1, INK));
    assert_eq!(
        picture(&square),
        ["####..", "####..", "####..", "......", "......"]
    );

    let surface = drawn(16, 14, |c| c.rounded_fill(rect(1, 1, 14, 12), 6, INK));
    assert_symmetric(&surface, rect(1, 1, 13, 11));
    let picture = picture(&surface);
    // Between the corners, which are half the ellipse: three pixels.
    for row in &picture[4..8] {
        assert_eq!(row, ".############...");
    }
    for row in [&picture[1], &picture[10]] {
        assert_eq!(&row[4..10], "######");
        assert_ne!(&row[1..2], "#", "a corner is cut");
    }
    // The corner's innermost pixel is whole.
    assert_eq!(at(&surface, 3, 3), INK_PIXEL);
    for row in [&picture[0], &picture[11], &picture[12]] {
        assert_eq!(row, "................");
    }
}

#[test]
fn a_round_dot_is_one_shape() {
    let surface = drawn(11, 11, |c| c.rounded_fill(rect(0, 0, 10, 10), 10, INK));
    assert_eq!(at(&surface, 4, 4), INK_PIXEL);
    for (x, y) in [(4, 0), (0, 4), (8, 4), (4, 8)] {
        assert_ne!(at(&surface, x, y), 0, "({x}, {y})");
    }
    for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8), (9, 4), (4, 9)] {
        assert_eq!(at(&surface, x, y), 0, "({x}, {y})");
    }
}

#[test]
fn a_rounded_outline_is_on_its_last_pixels() {
    let surface = drawn(17, 15, |c| {
        c.stroke_round_rect(rect(1, 1, 15, 13), 6, INK, 1);
    });
    assert_symmetric(&surface, rect(1, 1, 15, 13));
    for (x, y) in [(7, 1), (7, 12), (1, 6), (14, 6)] {
        assert_eq!(at(&surface, x, y), INK_PIXEL, "({x}, {y})");
    }
    for (x, y) in [(7, 0), (7, 13), (0, 6), (15, 6), (7, 6), (7, 2), (2, 6)] {
        assert_eq!(at(&surface, x, y), 0, "({x}, {y})");
    }
    assert_ne!(at(&surface, 1, 1), INK_PIXEL, "a corner is cut");
    // No corners to round: a plain box.
    let square = drawn(5, 4, |c| c.stroke_round_rect(rect(0, 0, 4, 3), 0, INK, 1));
    assert_eq!(picture(&square), ["####.", "#..#.", "####.", "....."]);
}

#[test]
fn shapes_keep_to_the_clip_and_the_origin() {
    let whole = drawn(20, 16, |c| {
        c.set_origin(2, 1);
        c.rounded_fill(rect(0, 0, 14, 12), 8, INK);
        c.stroke_ellipse(rect(3, 2, 12, 13), 0xff_ff_ff, 2);
    });
    let parts = drawn(20, 16, |c| {
        c.clip_to(&[rect(0, 0, 9, 7), rect(4, 5, 12, 9)]);
        c.set_origin(2, 1);
        c.rounded_fill(rect(0, 0, 14, 12), 8, INK);
        c.stroke_ellipse(rect(3, 2, 12, 13), 0xff_ff_ff, 2);
    });
    let (whole, parts) = (pixels(&whole), pixels(&parts));
    for y in 0..16 {
        for x in 0..20 {
            let shown = (x < 9 && y < 7) || ((4..12).contains(&x) && (5..9).contains(&y));
            let index = y * 20 + x;
            let expected = if shown { whole[index] } else { 0 };
            assert_eq!(parts[index], expected, "({x}, {y})");
        }
    }
}

#[test]
fn an_ellipse_fits_its_box() {
    let ring = drawn(13, 13, |c| c.stroke_ellipse(rect(0, 0, 11, 11), INK, 1));
    for (x, y) in [(5, 0), (0, 5), (10, 5), (5, 10)] {
        assert_ne!(at(&ring, x, y), 0, "({x}, {y})");
    }
    for (x, y) in [(5, 5), (0, 0), (10, 10), (11, 5), (5, 11)] {
        assert_eq!(at(&ring, x, y), 0, "({x}, {y})");
    }
    // Filled only, it ends a pixel earlier.
    let filled = drawn(13, 13, |c| c.ellipse(rect(0, 0, 11, 11), Some(INK), None));
    assert_eq!(at(&filled, 5, 5), INK_PIXEL);
    assert_ne!(at(&filled, 9, 5), 0);
    assert_eq!(at(&filled, 10, 5), 0);
    assert_eq!(at(&filled, 5, 10), 0);
}

#[test]
fn a_polygon_fills_up_to_its_right_and_bottom() {
    let square = [(1, 1), (5, 1), (5, 4), (1, 4)].map(|(x, y)| Point { x, y });
    let filled = drawn(7, 6, |c| c.polygon(&square, INK));
    assert_eq!(
        picture(&filled),
        [
            ".......", ".####..", ".####..", ".####..", ".......", "......."
        ]
    );
    // An outline is on the points themselves.
    let outlined = drawn(7, 6, |c| c.shape(&square, Some(INK), Some((INK, 1))));
    for (x, y) in [(3, 1), (1, 2), (5, 2), (3, 4), (3, 2)] {
        assert_eq!(at(&outlined, x, y), INK_PIXEL, "({x}, {y})");
    }
    for (x, y) in [(3, 0), (0, 2), (6, 2), (3, 5)] {
        assert_eq!(at(&outlined, x, y), 0, "({x}, {y})");
    }
    drawn(7, 6, |c| c.polygon(&[], INK));
}

#[test]
fn arcs_and_pies_go_counterclockwise() {
    // From the bottom by the right to the top.
    let (start, end) = ((10, 20), (10, 0));
    let arc = drawn(20, 20, |c| c.arc(rect(0, 0, 20, 20), start, end, INK, 1));
    assert_ne!(at(&arc, 19, 10), 0);
    assert_eq!(at(&arc, 0, 10), 0);
    assert_eq!(at(&arc, 10, 10), 0);
    let pie = drawn(20, 20, |c| {
        c.pie(rect(0, 0, 20, 20), start, end, Some(INK), None);
    });
    assert_eq!(at(&pie, 14, 10), INK_PIXEL);
    assert_eq!(at(&pie, 4, 10), 0);
    // The other way round: the left half.
    let pie = drawn(20, 20, |c| {
        c.pie(rect(0, 0, 20, 20), end, start, Some(INK), None);
    });
    assert_eq!(at(&pie, 14, 10), 0);
    assert_eq!(at(&pie, 4, 10), INK_PIXEL);
    // The same ray twice is the whole ellipse.
    let ring = drawn(20, 20, |c| c.arc(rect(0, 0, 20, 20), start, start, INK, 1));
    assert_ne!(at(&ring, 19, 10), 0);
    assert_ne!(at(&ring, 0, 10), 0);
}

#[test]
fn a_part_lands_where_it_is_asked_and_stops_at_the_edges() {
    let surface = Surface::new(3, 2).expect("a surface");
    let canvas = surface.canvas();
    canvas.fill(rect(0, 0, 3, 2), 0x00_00_01);
    canvas.fill(rect(2, 1, 3, 2), 0x00_00_02);
    // 1 and 2 in Windows' order of colors are red.
    let (a, b) = (0x01_00_00, 0x02_00_00);
    let copied = |area, to| {
        let mut target = vec![0; 4 * 3];
        canvas.copy_part_to(area, &mut target, 4, to);
        target
    };
    #[rustfmt::skip]
    assert_eq!(copied(rect(1, 0, 3, 2), (1, 1)), [
        0, 0, 0, 0,
        0, a, a, 0,
        0, a, b, 0,
    ]);
    #[rustfmt::skip]
    assert_eq!(copied(rect(0, 0, 3, 2), (2, 2)), [
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, a, a,
    ]);
    #[rustfmt::skip]
    assert_eq!(copied(rect(0, 0, 3, 2), (-1, -1)), [
        a, b, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 0,
    ]);
    assert_eq!(copied(rect(0, 0, 3, 2), (9, 0)), [0; 12]);
}
