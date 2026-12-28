//! Text by its widths and by which pixels it touches, in whatever font the
//! machine has. CI installs one (portable.yml); without any, the tests that
//! need it say so and pass.

use super::fonts::{fallback_locale, gtk_family, setting};
use super::tests::{INK, INK_PIXEL, at, pixels, rect, surface};
use super::*;
use std::time::Duration;

/// The scales LightLine is checked at, in percent.
const SCALES: [i32; 4] = [100, 125, 150, 200];

/// Opens the usual fonts afresh. False, saying so, if there are none.
fn fonts_installed() -> bool {
    let paths = FontPaths::find();
    if paths.code.is_empty() || paths.ui.is_empty() {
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

#[test]
fn the_other_fonts_change_nothing_that_was_there() {
    if !fonts_installed() {
        return;
    }
    let text = "let value = 42; // done";
    let font = code(100);
    let draw = || {
        let surface = surface(260, 30);
        surface.canvas().text_unclipped(2, 2, Some(font), INK, text);
        pixels(&surface)
    };
    let before = (width(font, text), draw());
    assert_eq!(take_loaded_fonts(), None);
    let (sender, receiver) = std::sync::mpsc::channel();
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
    assert_eq!((width(font, text), draw()), before);
    assert_eq!(take_loaded_fonts(), None);
    load_other_fonts(|| panic!("they are loaded once"));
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
