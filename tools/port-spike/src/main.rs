//! Step 0.1 of docs/port/PLAN.md: can tiny-skia + cosmic-text draw LightLine's
//! code area about as fast as GDI?
//!
//! Draws the visible rows of a Rust file (line numbers, syntax colors, tabs,
//! non-ASCII) into an offscreen buffer, the way the code area does, and times:
//!
//! - `startup`: loading fonts (the whole system, and one file);
//! - `first paint`: every visible row, nothing cached;
//! - `full repaint`: every visible row, glyphs and shapes cached;
//! - `keystroke`: one row changed, reshaped and redrawn (what typing costs);
//! - `scroll`: three new rows shaped and drawn.
//!
//! On Windows the same rows are also drawn with GDI (ExtTextOutW into a DIB,
//! one GetTextExtentExPointW per row, as LightLine does), on the same machine.
//!
//! Usage: port-spike <file.rs> [font file]

use cosmic_text::{
    Attrs, Buffer, CacheKey, Color, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    fontdb,
};
use std::collections::HashMap;
use std::time::Instant;

const WIDTH: u32 = 1400;
const HEIGHT: u32 = 940;
const FONT_PX: f32 = 14.0;
const LINE_PX: f32 = 19.0;
const GUTTER: f32 = 56.0;
const FIRST_LINE: usize = 100;
const BACKGROUND: u32 = 0x1e1e2e;
const GUTTER_COLOR: u32 = 0x6c7086;
const TEXT_COLOR: u32 = 0xcdd6f4;

#[cfg(windows)]
mod gdi;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: port-spike <file.rs> [font file]");
    let font_file = args.next().or_else(default_font_file);
    let source = std::fs::read_to_string(&path).expect("read the source file");
    let lines: Vec<String> = source
        .lines()
        .map(|line| line.replace('\t', "    "))
        .collect();
    let rows = (HEIGHT as f32 / LINE_PX) as usize;
    assert!(
        lines.len() > FIRST_LINE + rows + 10,
        "the file is too short"
    );

    let mut report = Report::default();
    let busiest = busiest_row(&lines, rows);
    report.note(format!(
        "Keystroke row: line {}, {} characters",
        FIRST_LINE + busiest + 1,
        lines[FIRST_LINE + busiest].chars().count()
    ));
    report.note(format!(
        "{} rows of {} ({} lines), {}x{} px, {} px font",
        rows,
        path,
        lines.len(),
        WIDTH,
        HEIGHT,
        FONT_PX
    ));

    skia_run(&lines, rows, font_file.as_deref(), &mut report);
    #[cfg(windows)]
    gdi::run(&lines, rows, &mut report);

    report.print();
}

fn default_font_file() -> Option<String> {
    let candidates: &[&str] = if cfg!(windows) {
        &["C:\\Windows\\Fonts\\consola.ttf"]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Monaco.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ]
    };
    candidates
        .iter()
        .find(|path| std::path::Path::new(path).exists())
        .map(|path| path.to_string())
}

// ---------------------------------------------------------------------------
// Syntax colors: a rough Rust tokenizer, close to the density of real spans.

pub fn color_runs(line: &str) -> Vec<(usize, usize, u32)> {
    const KEYWORDS: &[&str] = &[
        "fn", "let", "mut", "pub", "use", "impl", "struct", "enum", "match", "if", "else", "for",
        "in", "while", "loop", "return", "self", "Self", "super", "crate", "mod", "const",
        "static", "where", "as", "ref", "move", "true", "false", "type", "trait", "unsafe",
        "break", "continue",
    ];
    let bytes = line.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        let color = if line[i..].starts_with("//") {
            i = bytes.len();
            0x6c7086
        } else if c == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += if bytes[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(bytes.len());
            0xa6e3a1
        } else if c.is_ascii_digit() {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            0xfab387
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            if KEYWORDS.contains(&word) {
                0xcba6f7
            } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
                0xf9e2af
            } else if bytes.get(i) == Some(&b'(') {
                0x89b4fa
            } else {
                TEXT_COLOR
            }
        } else {
            // Punctuation, spaces and non-ASCII, a whole character at a time.
            i += line[i..].chars().next().map_or(1, char::len_utf8);
            while i < bytes.len()
                && !bytes[i].is_ascii_alphanumeric()
                && !matches!(bytes[i], b'"' | b'_')
                && !line[i..].starts_with("//")
            {
                i += line[i..].chars().next().map_or(1, char::len_utf8);
            }
            TEXT_COLOR
        };
        runs.push((start, i, color));
    }
    runs
}

/// The visible row with the longest line: the one typing costs most on.
pub fn busiest_row(lines: &[String], rows: usize) -> usize {
    (0..rows)
        .max_by_key(|row| lines[FIRST_LINE + row].len())
        .unwrap_or(0)
}

/// The line as typing changes it: one character inserted, or not.
pub fn typed(line: &str, round: usize) -> String {
    if round % 2 == 0 {
        line.to_owned()
    } else {
        let at = line
            .char_indices()
            .nth(8)
            .map_or(line.len(), |(index, _)| index);
        format!("{}x{}", &line[..at], &line[at..])
    }
}

// ---------------------------------------------------------------------------
// Timing.

#[derive(Default)]
pub struct Report {
    notes: Vec<String>,
    rows: Vec<(String, String, f64, Option<f64>)>,
}

impl Report {
    pub fn note(&mut self, text: String) {
        self.notes.push(text);
    }

    /// Runs `work` `rounds` times and records the median time, and on
    /// Windows the median thread cycles too.
    pub fn time(&mut self, backend: &str, what: &str, rounds: usize, mut work: impl FnMut(usize)) {
        let mut times = Vec::with_capacity(rounds);
        let mut cycles = Vec::with_capacity(rounds);
        for round in 0..rounds {
            let cycles_before = thread_cycles();
            let before = Instant::now();
            work(round);
            times.push(before.elapsed().as_secs_f64() * 1e6);
            if let (Some(a), Some(b)) = (cycles_before, thread_cycles()) {
                cycles.push((b - a) as f64);
            }
        }
        self.rows.push((
            backend.to_owned(),
            what.to_owned(),
            median(&mut times),
            (!cycles.is_empty()).then(|| median(&mut cycles)),
        ));
    }

    fn print(&self) {
        let os = std::env::consts::OS;
        let arch = std::env::consts::ARCH;
        let mut out = format!("### Text drawing on {os} {arch}\n\n");
        for note in &self.notes {
            out.push_str(&format!("- {note}\n"));
        }
        out.push_str("\n| Backend | What | Median | Cycles |\n| --- | --- | ---: | ---: |\n");
        for (backend, what, micros, cycles) in &self.rows {
            let time = if *micros >= 1000.0 {
                format!("{:.1} ms", micros / 1000.0)
            } else {
                format!("{micros:.0} µs")
            };
            let cycles = cycles.map_or("".to_owned(), |c| format!("{:.2} M", c / 1e6));
            out.push_str(&format!("| {backend} | {what} | {time} | {cycles} |\n"));
        }
        print!("{out}");
        if let Ok(summary) = std::env::var("GITHUB_STEP_SUMMARY") {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(summary) {
                let _ = writeln!(file, "{out}");
            }
        }
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

#[cfg(windows)]
fn thread_cycles() -> Option<u64> {
    gdi::thread_cycles()
}

#[cfg(not(windows))]
fn thread_cycles() -> Option<u64> {
    None
}

// ---------------------------------------------------------------------------
// tiny-skia + cosmic-text.

struct Skia {
    fonts: FontSystem,
    glyphs: SwashCache,
    pixmap: tiny_skia::Pixmap,
    family: String,
    // Shaped rows by line number, as an editor would keep them.
    shaped: HashMap<usize, Buffer>,
}

fn skia_run(lines: &[String], rows: usize, font_file: Option<&str>, report: &mut Report) {
    // Startup: the whole system's fonts, then one file.
    let before = Instant::now();
    let everything = FontSystem::new();
    report.note(format!(
        "Loading every system font: {:.1} ms ({} faces)",
        before.elapsed().as_secs_f64() * 1e3,
        everything.db().len()
    ));
    drop(everything);

    let before = Instant::now();
    let mut db = fontdb::Database::new();
    match font_file {
        Some(path) => db.load_font_file(path).expect("load the font file"),
        None => db.load_system_fonts(),
    }
    let fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
    report.note(format!(
        "Loading one font file ({}): {:.1} ms",
        font_file.unwrap_or("none found, all system fonts"),
        before.elapsed().as_secs_f64() * 1e3
    ));
    let family = fonts
        .db()
        .faces()
        .find(|face| face.monospaced)
        .or_else(|| fonts.db().faces().next())
        .and_then(|face| face.families.first().map(|(name, _)| name.clone()))
        .expect("a font");
    report.note(format!("Font: {family}"));

    let mut skia = Skia {
        fonts,
        glyphs: SwashCache::new(),
        pixmap: tiny_skia::Pixmap::new(WIDTH, HEIGHT).expect("pixmap"),
        family,
        shaped: HashMap::new(),
    };

    for shaping in [Shaping::Advanced, Shaping::Basic] {
        let name = match shaping {
            Shaping::Advanced => "skia (advanced shaping)",
            _ => "skia (basic shaping)",
        };
        skia.glyphs = SwashCache::new();
        skia.shaped.clear();

        let before = Instant::now();
        skia.paint_rows(lines, FIRST_LINE, 0..rows, shaping);
        report.note(format!(
            "{name}: first paint, nothing cached: {:.1} ms",
            before.elapsed().as_secs_f64() * 1e3
        ));

        report.time(name, "full repaint (cached)", 40, |_| {
            skia.paint_rows(lines, FIRST_LINE, 0..rows, shaping);
        });
        report.time(name, "full repaint (reshaped)", 20, |_| {
            skia.shaped.clear();
            skia.paint_rows(lines, FIRST_LINE, 0..rows, shaping);
        });
        let row = busiest_row(lines, rows);
        let line_index = FIRST_LINE + row;
        report.time(name, "keystroke (1 row)", 400, |round| {
            let text = typed(&lines[line_index], round);
            skia.shaped.remove(&line_index);
            skia.paint_row(line_index, &text, row, shaping);
        });
        let mut top = FIRST_LINE;
        report.time(name, "scroll (3 new rows)", 200, |_| {
            top += 3;
            if top + rows + 3 >= lines.len() {
                top = FIRST_LINE;
                skia.shaped.clear();
            }
            skia.paint_rows(lines, top, rows - 3..rows, shaping);
        });
    }
}

impl Skia {
    fn paint_rows(
        &mut self,
        lines: &[String],
        top: usize,
        rows: std::ops::Range<usize>,
        shaping: Shaping,
    ) {
        for row in rows {
            let line = top + row;
            self.paint_row(line, &lines[line], row, shaping);
        }
    }

    fn paint_row(&mut self, line: usize, text: &str, row: usize, shaping: Shaping) {
        let y = row as f32 * LINE_PX;
        fill(&mut self.pixmap, 0.0, y, WIDTH as f32, LINE_PX, BACKGROUND);
        if !self.shaped.contains_key(&line) {
            let number = format!("{:>5}", line + 1);
            let family = Family::Name(&self.family);
            let mut spans: Vec<(&str, Attrs)> = vec![(
                number.as_str(),
                Attrs::new().family(family).color(rgb(GUTTER_COLOR)),
            )];
            spans.push(("  ", Attrs::new().family(family)));
            for (start, end, color) in color_runs(text) {
                spans.push((
                    &text[start..end],
                    Attrs::new().family(family).color(rgb(color)),
                ));
            }
            let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(FONT_PX, LINE_PX));
            buffer.set_size(Some(WIDTH as f32), Some(LINE_PX));
            buffer.set_rich_text(spans, &Attrs::new().family(family), shaping, None);
            buffer.shape_until_scroll(&mut self.fonts, false);
            self.shaped.insert(line, buffer);
        }
        let buffer = &self.shaped[&line];
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let physical = glyph.physical((GUTTER - 48.0, y + run.line_y), 1.0);
                let color = glyph.color_opt.unwrap_or(rgb(TEXT_COLOR));
                draw_glyph(
                    &mut self.pixmap,
                    &mut self.glyphs,
                    &mut self.fonts,
                    physical.cache_key,
                    physical.x,
                    physical.y,
                    color,
                );
            }
        }
    }
}

fn rgb(color: u32) -> Color {
    Color::rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
}

fn fill(pixmap: &mut tiny_skia::Pixmap, x: f32, y: f32, w: f32, h: f32, color: u32) {
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255);
        pixmap.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
    }
}

/// Blends a cached glyph image onto opaque pixels: what a real backend does.
fn draw_glyph(
    pixmap: &mut tiny_skia::Pixmap,
    cache: &mut SwashCache,
    fonts: &mut FontSystem,
    key: CacheKey,
    x: i32,
    y: i32,
    color: Color,
) {
    let Some(image) = cache.get_image(fonts, key) else {
        return;
    };
    let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
    let left = x + image.placement.left;
    let top = y - image.placement.top;
    let (w, h) = (image.placement.width as i32, image.placement.height as i32);
    let [r, g, b, _] = color.as_rgba();
    let pixels = pixmap.data_mut();
    for row in 0..h {
        let py = top + row;
        if py < 0 || py >= height {
            continue;
        }
        for col in 0..w {
            let px = left + col;
            if px < 0 || px >= width {
                continue;
            }
            let at = ((py * width + px) * 4) as usize;
            let (alpha, sr, sg, sb) = match image.content {
                SwashContent::Mask => (image.data[(row * w + col) as usize] as u32, r, g, b),
                SwashContent::Color => {
                    let i = ((row * w + col) * 4) as usize;
                    let d = &image.data[i..i + 4];
                    (d[3] as u32, d[0], d[1], d[2])
                }
                SwashContent::SubpixelMask => {
                    let i = ((row * w + col) * 4) as usize;
                    let d = &image.data[i..i + 3];
                    ((d[0] as u32 + d[1] as u32 + d[2] as u32) / 3, r, g, b)
                }
            };
            if alpha == 0 {
                continue;
            }
            let blend =
                |src: u8, dst: u8| ((src as u32 * alpha + dst as u32 * (255 - alpha)) / 255) as u8;
            pixels[at] = blend(sr, pixels[at]);
            pixels[at + 1] = blend(sg, pixels[at + 1]);
            pixels[at + 2] = blend(sb, pixels[at + 2]);
            pixels[at + 3] = 255;
        }
    }
}
