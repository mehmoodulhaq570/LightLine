//! Text by its widths and by which pixels it touches, in whatever font the
//! machine has. Without any, the tests that need one say so and pass, but
//! fail where CI is set: portable.yml installs one.

use super::fonts::{fallback_locale, gtk_family, setting};
use super::runs::{is_plain, split, unbreakable};
use super::tests::{INK, INK_PIXEL, at, pixels, rect, surface};
use super::text::{families_in_use, family_with, kept_rows, open_faces, take_for_test};
use super::*;
use std::sync::mpsc::channel;
use std::time::Duration;

/// The scales LightLine is checked at, in percent.
const SCALES: [i32; 4] = [100, 125, 150, 200];

/// Opens the usual fonts afresh. False, saying so, if there are none.
fn fonts_installed() -> bool {
    let paths = FontPaths::find();
    if paths.code.is_empty() || paths.ui.is_empty() {
        assert!(
            std::env::var_os("CI").is_none(),
            "CI has no code or UI font: the text tests would check nothing"
        );
        println!("SKIPPED: no code or UI font in the usual folders (install fonts-dejavu-core)");
        return false;
    }
    open_fonts(&paths);
    true
}

/// `pixels` at `scale`, rounded as the UI's sizes are.
fn scaled(pixels: i32, scale: i32) -> i32 {
    (pixels * scale + 50) / 100
}

fn code(scale: i32) -> Font {
    Font::new(&["monospace"], scaled(14, scale), 400, false)
}

fn ui_font(scale: i32) -> Font {
    Font::new(&["sans-serif"], scaled(14, scale), 400, false)
}

fn width(font: Font, text: &str) -> i32 {
    measuring(Some(font), |c| c.measure(None, text).0)
}

#[test]
fn code_characters_are_all_one_whole_width() {
    if !fonts_installed() {
        return;
    }
    for scale in SCALES {
        for (weight, italic) in [(400, false), (700, false), (400, true)] {
            let font = Font::new(&["monospace"], scaled(14, scale), weight, italic);
            let one = width(font, "0");
            assert!(one > 0);
            for ch in ' '..='~' {
                assert_eq!(width(font, &ch.to_string()), one, "{ch:?} at {scale}%");
            }
            for count in [2, 3, 80, 500] {
                let text = "Wi".repeat(count);
                assert_eq!(width(font, &text), 2 * count as i32 * one, "at {scale}%");
            }
        }
    }
}

#[test]
fn widths_add_up_wherever_text_is_cut() {
    if !fonts_installed() {
        return;
    }
    let texts = [
        "AVATAR To. Wa, fi ffl -> != => |> www",
        "naïve – “quoted” … Ελλάδα Привет → │ 漢字 \u{e0b0}\ttab",
    ];
    for scale in SCALES {
        for font in [code(scale), ui_font(scale)] {
            for text in texts {
                let whole = width(font, text);
                for (cut, _) in text.char_indices() {
                    let (before, after) = text.split_at(cut);
                    assert_eq!(
                        width(font, before) + width(font, after),
                        whole,
                        "{before:?} and {after:?} at {scale}%"
                    );
                }
            }
        }
    }
}

#[test]
fn prefix_widths_are_what_measure_says() {
    if !fonts_installed() {
        return;
    }
    let text = "a\tbç → 漢 \t.";
    for scale in SCALES {
        for font in [code(scale), ui_font(scale)] {
            for spacing in [0, 2] {
                measuring(Some(font), |c| {
                    c.letter_spacing(spacing);
                    let widths = c.prefix_widths(None, text, 4);
                    assert_eq!(widths.len(), text.len() + 1);
                    let mut last = 0;
                    for (byte, width) in widths.iter().enumerate() {
                        if text.is_char_boundary(byte) {
                            let spaces = text[..byte].replace('\t', "    ");
                            assert_eq!(*width, c.measure(None, &spaces).0, "to byte {byte}");
                            last = *width;
                        } else {
                            // Inside a character: the width before it.
                            assert_eq!(*width, last, "at byte {byte}");
                        }
                    }
                });
            }
        }
    }
    assert_eq!(measuring(None, |c| c.prefix_widths(None, "", 4)), [0]);
}

#[test]
fn unit_widths_go_up_to_each_units_end() {
    if !fonts_installed() {
        return;
    }
    // The emoji is two units, and the last one is half a pair.
    let mut units: Vec<u16> = "aç→😀b".encode_utf16().collect();
    units.push(0xd83d);
    measuring(Some(ui_font(125)), |c| {
        let widths = c.unit_widths(None, &units);
        assert_eq!(widths.len(), units.len());
        for end in [1, 2, 3, 5, 6, 7] {
            assert_eq!(widths[end - 1], c.measure_wide(None, &units[..end]).0);
        }
        // Both halves of a pair have the whole character's.
        assert_eq!(widths[3], widths[4]);
        assert!(c.unit_widths(None, &[]).is_empty());
    });
}

#[test]
fn letter_spacing_is_after_every_letter() {
    if !fonts_installed() {
        return;
    }
    let font = ui_font(100);
    measuring(Some(font), |c| {
        let plain = c.measure(None, "CHANGES").0;
        c.letter_spacing(3);
        assert_eq!(c.measure(None, "CHANGES").0, plain + 7 * 3);
        c.letter_spacing(0);
        assert_eq!(c.measure(None, "CHANGES").0, plain);
    });
}

#[test]
fn the_longest_prefix_that_fits() {
    if !fonts_installed() {
        return;
    }
    let text = "Fits, ça ✓ or not";
    measuring(Some(ui_font(125)), |c| {
        for budget in -1..=c.measure(None, text).0 + 1 {
            let end = c.fitting_prefix(None, text, budget);
            assert!(c.measure(None, &text[..end]).0 <= budget.max(0));
            if let Some(next) = text[end..].chars().next() {
                let more = c.measure(None, &text[..end + next.len_utf8()]).0;
                assert!(more > budget, "{next:?} fits in {budget} too");
            }
        }
    });
}

#[test]
fn text_that_is_shaped_whole_is_measured_whole() {
    if !fonts_installed() {
        return;
    }
    // Combining marks, Hebrew, Arabic, Hindi, a joined emoji and a flag, in
    // most fonts missing: it must still add up, and not stop anything.
    let texts = [
        "cafe\u{301} x",
        "say שלום now",
        "مرحبا بالعالم a",
        "नमस्ते\tx",
        "👩\u{200d}💻 🇵🇰 ok",
        "one\u{2029}שלום\r\ntwo",
    ];
    for font in [code(100), ui_font(150)] {
        for text in texts {
            measuring(Some(font), |c| {
                let widths = c.prefix_widths(None, text, 1);
                assert!(widths.is_sorted(), "{text:?}");
                assert_eq!(widths.last(), Some(&c.measure(None, text).0), "{text:?}");
                assert_eq!(c.fitting_prefix(None, text, i32::MAX), text.len());
                let wide: Vec<u16> = text.encode_utf16().collect();
                assert_eq!(c.measure(None, text), c.measure_wide(None, &wide));
            });
            let surface = surface(400, 40);
            let c = surface.canvas();
            c.text_unclipped(5, 5, Some(font), INK, text);
            assert!(pixels(&surface).iter().any(|pixel| *pixel != 0), "{text:?}");
        }
    }
}

#[test]
fn text_is_drawn_where_it_is_measured() {
    if !fonts_installed() {
        return;
    }
    for scale in SCALES {
        for font in [code(scale), ui_font(scale)] {
            let metrics = font.metrics();
            let (width, height) = measuring(Some(font), |c| c.measure(None, "HEH"));
            assert_eq!(height, metrics.height());
            let surface = surface(200, 80);
            surface
                .canvas()
                .text_unclipped(20, 10, Some(font), INK, "HEH");
            let pixels = pixels(&surface);
            let touched: Vec<(i32, i32)> = (0..200 * 80)
                .filter(|index| pixels[*index as usize] != 0)
                .map(|index| (index % 200, index / 200))
                .collect();
            assert!(!touched.is_empty());
            // An H stands on the line and has no part below it.
            let baseline = 10 + metrics.ascent;
            assert_eq!(touched.iter().map(|(_, y)| *y).max(), Some(baseline - 1));
            for (x, y) in &touched {
                assert!((19..=20 + width).contains(x), "column {x} at {scale}%");
                assert!(*y >= 10, "row {y} at {scale}%");
            }
        }
    }
}

#[test]
fn solid_parts_of_a_letter_have_the_texts_color() {
    if !fonts_installed() {
        return;
    }
    let font = Font::new(&["sans-serif"], 60, 700, false);
    let surface = surface(100, 100);
    surface.canvas().text_unclipped(10, 5, Some(font), INK, "H");
    assert!(pixels(&surface).contains(&INK_PIXEL));
}

#[test]
fn a_row_drawn_in_pieces_is_the_row() {
    if !fonts_installed() {
        return;
    }
    let text = "let AV = fi(\"→ ç\");";
    for font in [code(125), ui_font(125)] {
        let whole = surface(300, 40);
        whole.canvas().text_unclipped(4, 3, Some(font), INK, text);
        let pieces = surface(300, 40);
        let c = pieces.canvas();
        let widths = c.prefix_widths(Some(font), text, 4);
        for (byte, ch) in text.char_indices() {
            let piece = &text[byte..byte + ch.len_utf8()];
            c.text_unclipped(4 + widths[byte], 3, Some(font), INK, piece);
        }
        assert_eq!(pixels(&whole), pixels(&pieces));
        // And again, from the cache, in UTF-16 and by an origin.
        let again = surface(300, 40);
        let c = again.canvas();
        c.set_origin(3, 1);
        c.use_font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        c.text_wide(1, 2, None, INK, &wide, rect(-9, -9, 999, 999));
        assert_eq!(pixels(&whole), pixels(&again));
    }
}

#[test]
fn text_is_cut_off_at_its_clip() {
    if !fonts_installed() {
        return;
    }
    let font = ui_font(200);
    let white = 0xff_ff_ff;
    let draw = |c: SkiaCanvas, clip: Rect| {
        c.fill(rect(0, 0, 120, 50), white);
        c.text(-3, 2, Some(font), INK, "Clipped wW", clip);
    };
    let whole = surface(120, 50);
    draw(whole.canvas(), rect(-99, -99, 999, 999));
    let one = surface(120, 50);
    draw(one.canvas(), rect(10, 12, 60, 25));
    // The surface's clip as well, of two parts that overlap.
    let two = surface(120, 50);
    two.canvas().fill(rect(0, 0, 120, 50), white);
    two.canvas()
        .clip_to(&[rect(5, 0, 50, 20), rect(30, 10, 90, 40)]);
    draw(two.canvas(), rect(10, 12, 60, 25));
    let (whole, one, two) = (pixels(&whole), pixels(&one), pixels(&two));
    for y in 0..50 {
        for x in 0..120 {
            let index = y * 120 + x;
            let inside = (10..60).contains(&x) && (12..25).contains(&y);
            let first = (5..50).contains(&x) && y < 20;
            let second = (30..90).contains(&x) && (10..40).contains(&y);
            let expected = |shown: bool| if shown { whole[index] } else { white };
            assert_eq!(one[index], expected(inside), "({x}, {y})");
            let shown = inside && (first || second);
            assert_eq!(two[index], expected(shown), "({x}, {y})");
        }
    }
}

#[test]
fn text_wraps_between_words() {
    if !fonts_installed() {
        return;
    }
    let font = code(100);
    let one = width(font, "0");
    measuring(Some(font), |c| {
        let height = c.measure(None, "0").1;
        let lines = |text: &str, columns: i32| {
            let height_of_all = c.wrapped_height(None, text, columns * one);
            assert_eq!(height_of_all % height, 0);
            height_of_all / height
        };
        assert_eq!(lines("", 10), 0);
        assert_eq!(lines("aaa bbb", 7), 1);
        assert_eq!(lines("aaa bbb ", 7), 1);
        assert_eq!(lines("aaa bbb", 6), 2);
        assert_eq!(lines("aaa  bbb ccc", 8), 2);
        // A word is never cut.
        assert_eq!(lines("aaaaaaaaa b", 3), 2);
        assert_eq!(lines("a\n\r\nb", 10), 3);
        assert_eq!(lines("a\n", 10), 1);
    });
}

#[test]
fn wrapped_text_stays_in_its_box() {
    if !fonts_installed() {
        return;
    }
    let font = code(100);
    let one = width(font, "0");
    let height = font.metrics().height();
    let surface = surface(100, 100);
    let c = surface.canvas();
    let area = rect(5, 5, 5 + 3 * one, 5 + 2 * height);
    c.wrapped_text(area, Some(font), INK, "HHH HH HHH");
    // The same as its first two lines; the third is outside.
    let lines = super::tests::surface(100, 100);
    let c = lines.canvas();
    c.text(5, 5, Some(font), INK, "HHH", area);
    c.text(5, 5 + height, Some(font), INK, "HH", area);
    assert_eq!(pixels(&surface), pixels(&lines));
    assert!(pixels(&surface).iter().any(|pixel| *pixel != 0));
}

#[test]
fn a_font_asked_for_again_is_the_same_font() {
    if !fonts_installed() {
        return;
    }
    let small = Font::new(&["No such font", "monospace"], 14, 400, false);
    assert_eq!(
        small,
        Font::new(&["No such font", "monospace"], 14, 400, false)
    );
    let large = Font::new(&["monospace"], 28, 400, false);
    assert_ne!(small, large);
    assert_eq!(width(small, "ab"), width(code(100), "ab"));
    assert!(large.metrics().height() > small.metrics().height());
    assert!(!family_available("No such font"));
    assert!(family_available("monospace"));
    assert_eq!(
        family_files("monospace").first(),
        FontPaths::find().code.first()
    );
}

#[test]
fn a_canvas_keeps_its_font() {
    if !fonts_installed() {
        return;
    }
    let (small, large) = (code(100), code(200));
    measuring(Some(small), |c| {
        let width = c.measure(None, "ab").0;
        // Another one inside, on the same surface underneath.
        let inner = measuring(Some(large), |c| c.measure(None, "ab").0);
        assert!(inner > width);
        assert_eq!(c.measure(None, "ab").0, width);
        assert_eq!(c.measure(Some(large), "ab").0, inner);
        assert_eq!(c.swap_font(large), small);
        assert_eq!(c.measure(None, "ab").0, inner);
        let saved = c.save();
        c.use_font(small);
        c.restore(saved);
        assert_eq!(c.measure(None, "ab").0, inner);
    });
}

/// What `text` looks like in `font`.
fn drawn(font: Font, text: &str) -> Vec<u32> {
    let surface = surface(300, 60);
    surface.canvas().text_unclipped(5, 5, Some(font), INK, text);
    pixels(&surface)
}

/// What `pieces` look like one after the other, each drawn on its own.
fn drawn_apart(font: Font, pieces: &[&str]) -> Vec<u32> {
    let surface = surface(300, 60);
    let mut x = 5;
    for piece in pieces {
        surface
            .canvas()
            .text_unclipped(x, 5, Some(font), INK, piece);
        x += width(font, piece);
    }
    pixels(&surface)
}

#[test]
fn text_read_from_the_right_keeps_its_place_in_the_row() {
    if !fonts_installed() {
        return;
    }
    // DejaVu Sans has Hebrew letters. Where it isn't installed the letters
    // may all be the same box, and only their places are checked.
    let mut paths = FontPaths::find();
    let hebrew = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";
    paths.others.push(hebrew.into());
    open_fonts(&paths);
    let font = Font::new(&["DejaVu Sans", "sans-serif"], 21, 400, false);
    if family_available("DejaVu Sans") {
        assert_ne!(drawn(font, "א"), drawn(font, "ב"));
    }
    for (text, from_the_left) in [
        ("a אב c", &["a ", "ב", "א", " c"][..]),
        // A row that starts with it still starts at the left.
        ("אב c", &["ב", "א", " c"]),
        ("אב", &["ב", "א"]),
        // A number after it goes with it, one before it doesn't.
        ("אב 12 c", &["12", " ", "ב", "א", " c"]),
        ("5 אב", &["5 ", "ב", "א"]),
        // Two of them stay in the order of the row.
        ("אב x גד", &["ב", "א", " x ", "ד", "ג"]),
    ] {
        assert_eq!(
            drawn(font, text),
            drawn_apart(font, from_the_left),
            "{text:?}"
        );
        let sum: i32 = from_the_left.iter().map(|piece| width(font, piece)).sum();
        assert_eq!(width(font, text), sum, "{text:?}");
    }
    // Widths go in the order of the text.
    let widths = measuring(Some(font), |c| c.prefix_widths(None, "אב", 4));
    let first = width(font, "א");
    assert_eq!(widths, [0, 0, first, first, first + width(font, "ב")]);
}

#[test]
fn an_accent_is_on_its_letter_and_takes_no_room() {
    if !fonts_installed() {
        return;
    }
    for scale in SCALES {
        let font = code(scale);
        let one = width(font, "0");
        let text = "xe\u{301}y";
        assert_eq!(drawn(font, text), drawn(font, "x\u{e9}y"), "at {scale}%");
        let widths = measuring(Some(font), |c| c.prefix_widths(None, text, 4));
        assert_eq!(widths, [0, one, 2 * one, 2 * one, 2 * one, 3 * one]);
        // A break that shows nothing.
        assert_eq!(drawn(font, "x\u{200b}y"), drawn(font, "xy"));
        assert_eq!(width(font, "x\u{200b}y"), 2 * one);
    }
}

#[test]
fn only_what_changes_with_its_neighbours_is_shaped_together() {
    let runs = |text: &'static str| -> Vec<(&'static str, bool)> {
        let mut runs = Vec::new();
        split(text, |ch| !is_plain(ch), &mut runs);
        runs.into_iter()
            .map(|(run, shaped)| (&text[run], shaped))
            .collect()
    };
    assert_eq!(runs(""), []);
    assert_eq!(runs("plain → 漢\tonly"), [("plain → 漢\tonly", false)]);
    assert_eq!(
        runs("let cafe\u{301} = 1"),
        [("let caf", false), ("e\u{301}", true), (" = 1", false)]
    );
    assert_eq!(
        runs("a👩\u{200d}💻b"),
        [("a", false), ("👩\u{200d}💻", true), ("b", false)]
    );
    assert_eq!(runs("x\u{200b}y"), [("x\u{200b}", true), ("y", false)]);
    assert_eq!(
        runs("one\tनमस्ते two"),
        [
            ("one", false),
            ("\t", false),
            ("नमस्ते", true),
            (" two", false)
        ]
    );
    // From the first word read from the right to the last.
    assert_eq!(
        runs("say שלום now, then"),
        [("say ", false), ("שלום", true), (" now, then", false)]
    );
    assert_eq!(
        runs("a שלום b עולם c"),
        [("a ", false), ("שלום b עולם", true), (" c", false)]
    );
    assert_eq!(
        runs("ab שלום 12 x"),
        [("ab ", false), ("שלום 12", true), (" x", false)]
    );
    assert_eq!(runs("\u{202e}abc def"), [("\u{202e}abc def", true)]);
}

#[test]
fn nothing_past_the_edge_is_shaped() {
    if !fonts_installed() {
        return;
    }
    let text = "a".repeat(100) + "e\u{301}";
    let surface = surface(50, 30);
    let draw = |text: &str| {
        surface
            .canvas()
            .text_unclipped(0, 0, Some(code(100)), INK, text);
    };
    draw(&text);
    assert_eq!(kept_rows(), 0);
    draw(&text[98..]);
    assert_eq!(kept_rows(), 1);
}

#[test]
fn a_large_text_leaves_the_others_kept() {
    if !fonts_installed() {
        return;
    }
    let font = code(100);
    width(font, "e\u{301}");
    assert_eq!(kept_rows(), 1);
    let large = "אב ".repeat(6000);
    let first = width(font, &large);
    assert_eq!(kept_rows(), 1);
    assert_eq!(width(font, &large), first);
}

#[test]
fn lines_end_beside_east_asian_characters() {
    let words =
        |text: &'static str| -> Vec<&str> { unbreakable(text).map(|word| &text[word]).collect() };
    assert_eq!(words("  two words "), ["two", "words"]);
    assert_eq!(words("ab 漢字。c"), ["ab", "漢", "字。", "c"]);
    assert_eq!(words("「漢字」x한"), ["「漢", "字」", "x", "한"]);
    if !fonts_installed() {
        return;
    }
    measuring(Some(ui_font(100)), |c| {
        let height = c.measure(None, "0").1;
        let lines = |text: &str, limit: &str| {
            let limit = c.measure(None, limit).0;
            c.wrapped_height(None, text, limit) / height
        };
        assert_eq!(lines("漢漢漢漢", "漢漢漢漢"), 1);
        assert_eq!(lines("漢漢漢漢", "漢漢"), 2);
        assert_eq!(lines("ab漢cd", "ab漢"), 2);
        assert_eq!(lines("漢漢。", "漢漢"), 2);
    });
}

#[test]
fn the_other_fonts_change_nothing_that_was_there() {
    if !fonts_installed() {
        return;
    }
    let text = "let value = 42; // done";
    let font = code(100);
    let before = (width(font, text), drawn(font, text));
    let open = open_faces();
    assert_eq!(take_loaded_fonts(), None);
    let (sender, receiver) = channel();
    load_other_fonts(move || sender.send(()).expect("the test waits for it"));
    receiver
        .recv_timeout(Duration::from_secs(180))
        .expect("the fonts are loaded");
    let paths = take_loaded_fonts().expect("the fonts are here");
    assert!(!paths.code.is_empty() && !paths.ui.is_empty());
    assert!(
        paths
            .code
            .iter()
            .chain(&paths.ui)
            .all(|path| path.is_file())
    );
    // None is opened before a character needs it.
    assert_eq!(open_faces(), open);
    assert_eq!((width(font, text), drawn(font, text)), before);
    assert_eq!(open_faces(), open);
    assert_eq!(take_loaded_fonts(), None);

    // Only the first call does anything: the second's closure is dropped
    // without being run.
    let (sender, receiver) = channel();
    load_other_fonts(move || {
        let _ = sender.send(());
    });
    assert!(receiver.recv().is_err(), "they were loaded twice");
}

#[test]
fn a_character_no_font_has_opens_none() {
    if !fonts_installed() {
        return;
    }
    take_for_test((None, None)).expect("the fonts are here");
    let missing = ['\u{10fffd}', '\u{10ff01}', '\u{ffff1}']
        .into_iter()
        .find(|ch| family_with(*ch).is_none())
        .expect("no font has all of these");
    let missing = missing.to_string();
    let open = open_faces();
    for font in [code(100), code(200), ui_font(125)] {
        assert!(width(font, &missing) > 0);
    }
    assert_eq!(open_faces(), open);
    // One that any font has isn't shown as missing.
    let font = code(200);
    let shown = ["漢", "ש", "न", "ع", "😀", "⚡"]
        .into_iter()
        .filter(|text| text.chars().all(|ch| family_with(ch).is_some()));
    for text in shown {
        assert_ne!(drawn(font, text), drawn(font, &missing), "{text}");
    }
}

#[test]
fn the_fonts_to_open_next_time_are_those_in_use() {
    if !fonts_installed() {
        return;
    }
    let mut opened = FontPaths::find();
    opened.others.push("/no/such/font.ttf".into());
    open_fonts(&opened);
    let in_use = families_in_use();
    assert_eq!(take_for_test((None, None)), Some(opened.clone()));
    assert_eq!(families_in_use(), in_use);

    // Unless the desktop is set to others: those are for the next start.
    let paths = take_for_test((in_use.1.clone(), None)).expect("the fonts are here");
    let ui = in_use.1.clone().expect("a UI font is open");
    assert_eq!(paths.code, family_files(&ui));
    assert_eq!(paths.ui, opened.ui);
    assert_eq!(families_in_use(), in_use);
}

#[test]
fn a_missing_font_is_taken_from_the_loaded_ones() {
    if !fonts_installed() {
        return;
    }
    let found = FontPaths::find();
    let monospaced = |font: Font| width(font, "iiii") == width(font, "WWWW");
    open_fonts(&FontPaths {
        code: Vec::new(),
        ..found.clone()
    });
    // Until then the UI font stands in.
    assert!(!monospaced(code(100)));
    let paths = take_for_test((None, None)).expect("the fonts are here");
    assert!(monospaced(code(100)) && !monospaced(ui_font(100)));
    assert!(!paths.code.is_empty());
    assert_eq!(paths.ui, found.ui);

    open_fonts(&FontPaths {
        ui: Vec::new(),
        ..found.clone()
    });
    assert!(monospaced(ui_font(100)));
    let paths = take_for_test((None, None)).expect("the fonts are here");
    assert!(monospaced(code(100)) && !monospaced(ui_font(100)));
    assert!(!paths.ui.is_empty());
    assert_eq!(paths.code, found.code);
}

#[test]
fn without_a_font_text_takes_up_room_and_shows_nothing() {
    open_fonts(&FontPaths::default());
    let font = Font::new(&["monospace"], 14, 400, false);
    let size = measuring(Some(font), |c| c.measure(None, "aב"));
    assert_eq!(size, (14, 18));
    let surface = surface(20, 20);
    surface.canvas().text_unclipped(0, 0, Some(font), INK, "aב");
    assert_eq!(at(&surface, 3, 9), 0);
    assert!(pixels(&surface).iter().all(|pixel| *pixel == 0));
}

#[test]
fn desktop_settings_are_read() {
    let settings = "font=Outside,9\n[General]\n fixed = Hack,10,-1,5,50\n[Other]\nfont=No,9\n";
    assert_eq!(
        setting(settings, "General", "fixed"),
        Some("Hack,10,-1,5,50")
    );
    assert_eq!(setting(settings, "General", "font"), None);
    let known = |name: &str| {
        ["Noto Sans", "Ubuntu"]
            .contains(&name)
            .then(|| name.to_owned())
    };
    assert_eq!(
        gtk_family("Noto Sans Bold 10", known).as_deref(),
        Some("Noto Sans")
    );
    assert_eq!(gtk_family("Ubuntu, 11", known).as_deref(), Some("Ubuntu"));
    assert_eq!(gtk_family("Cantarell 11", known), None);
}

#[test]
fn a_locale_is_spelled_as_the_fallback_lists_do() {
    for (name, locale) in [
        ("ja_JP.UTF-8", "ja"),
        ("ko_KR", "ko"),
        ("zh_TW.UTF-8", "zh-TW"),
        ("de_DE@euro", "de-DE"),
        ("C.UTF-8", "en-US"),
        ("POSIX", "en-US"),
        ("", "en-US"),
    ] {
        assert_eq!(fallback_locale(name), locale, "{name}");
    }
}
