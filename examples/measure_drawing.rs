//! What drawing the code area costs on Linux and macOS, as the table of
//! Step 0.1 in docs/port/PROGRESS.md: 49 rows of `src/lsp.rs` at 1400×940 in
//! a 14 px font, medians.
//!
//! `cargo run --release --example measure_drawing [file.rs]`

#[cfg(windows)]
fn main() {
    println!("Windows draws with GDI: tools/perf_check.py measures it.");
}

#[cfg(not(windows))]
fn main() {
    linux_and_macos::main();
}

#[cfg(not(windows))]
mod linux_and_macos {
    use lightline::canvas::Canvas;
    use lightline::geometry::Rect;
    use lightline::skia_canvas::{
        Font, FontPaths, Surface, load_other_fonts, open_fonts, take_loaded_fonts,
    };
    use std::sync::mpsc::channel;
    use std::time::Instant;

    const WIDTH: i32 = 1400;
    const HEIGHT: i32 = 940;
    const ROW: i32 = 19;
    const ROWS: usize = (HEIGHT / ROW) as usize;
    const GUTTER: i32 = 56;
    const FIRST_LINE: usize = 100;

    // 0x00BBGGRR, as the UI has them.
    const BACKGROUND: u32 = 0x2e_1e_1e;
    const NUMBERS: u32 = 0x86_70_6c;
    const WORDS: u32 = 0xf4_d6_cd;
    const NAMES: u32 = 0xaf_e2_f9;
    const DIGITS: u32 = 0x87_b3_fa;
    const COMMENTS: u32 = 0xa1_e3_a6;

    pub fn main() {
        let path = std::env::args().nth(1);
        let path =
            path.unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/src/lsp.rs").into());
        let source = std::fs::read_to_string(&path).expect("read the source file");
        let lines: Vec<String> = source
            .lines()
            .map(|line| line.replace('\t', "    "))
            .collect();
        assert!(
            lines.len() > FIRST_LINE + ROWS + 10,
            "the file is too short"
        );

        let paths = FontPaths::find();
        println!(
            "{} {}, release={}, code font {:?}\n",
            std::env::consts::OS,
            std::env::consts::ARCH,
            !cfg!(debug_assertions),
            paths.code.first()
        );
        let surface = Surface::new(WIDTH, HEIGHT).expect("a surface");
        println!("| | Time |\n| --- | ---: |");

        let every_row = |top: usize| {
            for (row, line) in lines[top..top + ROWS].iter().enumerate() {
                draw_row(&surface, row, top + row + 1, line);
            }
        };
        let busiest = (0..ROWS)
            .max_by_key(|row| lines[FIRST_LINE + row].len())
            .unwrap_or(0);
        let line = &lines[FIRST_LINE + busiest];
        let at = line.char_indices().nth(8).map_or(line.len(), |(at, _)| at);
        let typed = format!("{}x{}", &line[..at], &line[at..]);
        print_median("Keystroke (1 row)", 400, |round| {
            let text = if round % 2 == 0 { line } else { &typed };
            draw_row(&surface, busiest, FIRST_LINE + busiest + 1, text);
        });

        let mut top = FIRST_LINE;
        print_median("Scroll (3 new rows)", 200, |_| {
            top += 3;
            if top + ROWS + 3 >= lines.len() {
                top = FIRST_LINE;
            }
            let kept = Rect {
                left: 0,
                top: 0,
                right: WIDTH,
                bottom: (ROWS as i32 - 3) * ROW,
            };
            surface.move_rows(kept, -3 * ROW);
            for row in ROWS - 3..ROWS {
                draw_row(&surface, row, top + row + 1, &lines[top + row]);
            }
        });
        print_median("Full repaint", 40, |_| every_row(FIRST_LINE));
        // Both are shaped together with what is before them.
        print_median("A row with an accent and an emoji", 200, |round| {
            let text = format!("    // cafe\u{301} {round} \u{1f44d}\u{1f3fd} {line}");
            draw_row(&surface, 0, 1, &text);
        });
        print_median("Opening the fonts", 20, |_| open_fonts(&paths));
        print_median("Opening the fonts and the first paint", 20, |_| {
            open_fonts(&paths);
            every_row(FIRST_LINE);
        });

        let (sender, receiver) = channel();
        let before = Instant::now();
        load_other_fonts(move || {
            let _ = sender.send(());
        });
        receiver.recv().expect("the other fonts are loaded");
        println!(
            "| Loading the others, on the worker | {} |",
            time_of(before)
        );
        let before = Instant::now();
        take_loaded_fonts().expect("the other fonts are here");
        println!("| Taking them | {} |", time_of(before));
        let before = Instant::now();
        every_row(FIRST_LINE);
        println!("| The first paint after that | {} |", time_of(before));
        // Characters for private use, which no font has at this end.
        let missing = |round: usize| {
            let ch = char::from_u32(0x10_f000 + round as u32).unwrap_or('?');
            format!("    // {ch} {line}")
        };
        let before = Instant::now();
        draw_row(&surface, 0, 1, &missing(0));
        println!(
            "| The first row with a character no font has | {} |",
            time_of(before)
        );
        print_median("Each with another such character", 200, |round| {
            draw_row(&surface, 0, 1, &missing(round + 1));
        });
        let before = Instant::now();
        draw_row(&surface, 0, 1, "    // 漢字 नमस्ते שלום ⚡");
        println!("| The first row with other scripts | {} |", time_of(before));
    }

    /// Draws a row as the code pane does: measured once, then each color on
    /// its own.
    fn draw_row(surface: &Surface, row: usize, number: usize, text: &str) {
        let c = surface.canvas();
        let y = row as i32 * ROW;
        let area = Rect {
            left: 0,
            top: y,
            right: WIDTH,
            bottom: y + ROW,
        };
        c.fill(area, BACKGROUND);
        c.use_font(Font::new(&["monospace"], 14, 400, false));
        c.text(8, y, None, NUMBERS, &format!("{number:>5}"), area);
        let widths = c.prefix_widths(None, text, 4);
        for (start, end, color) in color_runs(text) {
            let x = GUTTER + widths[start];
            c.text(x, y, None, color, &text[start..end], area);
        }
    }

    /// Rough syntax colors, about as many as real ones.
    fn color_runs(line: &str) -> Vec<(usize, usize, u32)> {
        let kind = |ch: char| match ch {
            '0'..='9' => DIGITS,
            'A'..='Z' => NAMES,
            'a'..='z' | '_' => WORDS,
            '"' | '\'' | '/' => COMMENTS,
            _ => NUMBERS,
        };
        let mut runs: Vec<(usize, usize, u32)> = Vec::new();
        for (at, ch) in line.char_indices() {
            let (end, color) = (at + ch.len_utf8(), kind(ch));
            match runs.last_mut() {
                // An accent has its letter's color.
                Some(run) if run.2 == color || !ch.is_ascii() => run.1 = end,
                _ => runs.push((at, end, color)),
            }
        }
        runs
    }

    fn time_of(before: Instant) -> String {
        in_words(before.elapsed().as_secs_f64() * 1e6)
    }

    fn in_words(micros: f64) -> String {
        if micros >= 1000.0 {
            format!("{:.1} ms", micros / 1000.0)
        } else {
            format!("{micros:.0} µs")
        }
    }

    fn print_median(what: &str, rounds: usize, mut work: impl FnMut(usize)) {
        // Once before, so only the first paint counts what is done once.
        work(0);
        let mut times: Vec<f64> = (0..rounds)
            .map(|round| {
                let before = Instant::now();
                work(round);
                before.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("| {what} | {} |", in_words(times[times.len() / 2]));
    }
}
