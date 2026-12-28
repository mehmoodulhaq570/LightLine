//! Text: shaping, glyph images and measuring, with `cosmic-text`.
//!
//! Every glyph moves the pen a whole number of pixels, as with GDI. The UI
//! counts on it: a terminal's columns, wrapping and bracket guides multiply
//! one character's width. Pairs of letters are not kerned and don't join
//! into ligatures, as GDI doesn't either, so the width of a text is the sum
//! of its parts'.
//!
//! Most text (`is_plain`) is therefore only its characters side by side.
//! Each character is shaped once per font and kept, and drawing or measuring
//! a row of them allocates nothing. Scripts whose letters change with their
//! neighbours (Arabic, Hindi, Thai, combining marks, joined emoji) are
//! shaped a row at a time, and the rows kept.

use super::fonts::{self, FontPaths, Loaded, family_named};
use super::surface::{Pixels, around, intersection, is_empty, mix};
use crate::geometry::Rect;
use cosmic_text::fontdb::{Family, ID, Query, Stretch, Style, Weight};
use cosmic_text::{
    Attrs, AttrsList, CacheKey, FeatureTag, FontFeatures, FontSystem, Hinting, ShapeLine, Shaping,
    SwashCache, SwashContent, Wrap,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Glyph images kept, in bytes: some 20,000 letters at 200%. Past it all of
/// them are dropped, and made again as they are drawn.
const IMAGE_LIMIT: usize = 8 << 20;

/// Characters and glyphs in the shaped rows kept: several screens of them.
const ROW_LIMIT: usize = 64 << 10;

/// A glyph whose image isn't made yet, and one that has none (a space).
const NOT_DRAWN: u32 = u32::MAX;
const BLANK: u32 = u32::MAX - 1;

thread_local! {
    static TEXT: RefCell<Text> = RefCell::new(Text::new());
}

/// A font: families in order of preference, a size, a weight and italic or
/// not. A small id into this thread's list. The same font asked for again
/// is the same id, so there is nothing to free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Font {
    index: u32,
    _thread: PhantomData<*const ()>,
}

/// Rows of text in a font are `height` apart, or `height` plus `leading`
/// where there is room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontMetrics {
    /// From the top of a row to the line the letters stand on.
    pub ascent: i32,
    /// From there to the bottom of the row.
    pub descent: i32,
    /// The extra space the font asks for between rows.
    pub leading: i32,
}

impl FontMetrics {
    pub fn height(self) -> i32 {
        self.ascent + self.descent
    }
}

impl Font {
    /// The first of `families` that is installed, "monospace" and
    /// "sans-serif" being LightLine's code and UI fonts; the UI font if none
    /// is. `pixels` is the size of the em square, as CreateFontW takes it
    /// when negative. A family that is only found once the other fonts are
    /// loaded is used from then on, by the same id.
    pub fn new(families: &[&str], pixels: i32, weight: u16, italic: bool) -> Self {
        Text::with(|text| text.font(families, pixels, weight, italic))
    }

    pub fn metrics(self) -> FontMetrics {
        Text::with(|text| text.metrics(self))
    }
}

/// Opens the fonts text is drawn with, in place of any opened before. Without
/// it the first text opens `FontPaths::find()`.
pub fn open_fonts(paths: &FontPaths) {
    let system = FontSystem::new_with_locale_and_db(fonts::locale(), fonts::open(paths));
    Text::with(|text| {
        text.arriving = Arriving::NotAsked;
        text.system = Some(system);
        text.forget_everything();
    });
}

/// Starts loading every other installed font on a worker, for characters the
/// opened ones lack. `loaded` runs on that worker: wake the window from it,
/// and call `take_loaded_fonts` there. Only the first call does anything.
pub fn load_other_fonts(loaded: impl FnOnce() + Send + 'static) {
    let fonts = Text::with(|text| {
        if !matches!(text.arriving, Arriving::NotAsked) {
            return None;
        }
        Some(text.system().db().clone())
    });
    let Some(fonts) = fonts else {
        return;
    };
    let (sender, receiver) = channel();
    let worker = std::thread::Builder::new()
        .name("lightline-fonts".into())
        .spawn(move || {
            if sender.send(fonts::load_rest(fonts)).is_ok() {
                loaded();
            }
        });
    // Without a thread the opened fonts have to do.
    if worker.is_ok() {
        Text::with(|text| text.arriving = Arriving::Asked(receiver));
    }
}

/// Uses the fonts `load_other_fonts` brought, if they are here and weren't
/// taken yet. Then everything has to be measured and drawn again: characters
/// that were missing have a glyph now. Returns what to open next time.
pub fn take_loaded_fonts() -> Option<FontPaths> {
    Text::with(|text| {
        let Arriving::Asked(receiver) = &text.arriving else {
            return None;
        };
        let loaded = match receiver.try_recv() {
            Ok(loaded) => Some(loaded),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        text.arriving = Arriving::Done;
        let Loaded { fonts, paths } = loaded?;
        text.system = Some(FontSystem::new_with_locale_and_db(fonts::locale(), fonts));
        // The images stay: fonts that were open kept their ids.
        text.forget_shapes();
        Some(paths)
    })
}

/// Whether `family` is among the fonts opened or loaded so far.
pub fn family_available(family: &str) -> bool {
    Text::with(|text| family_named(text.system().db(), family).is_some())
}

/// The files of `family`, for `FontPaths::others`; none if it isn't among
/// the fonts opened or loaded so far.
pub fn family_files(family: &str) -> Vec<PathBuf> {
    Text::with(|text| fonts::files_of(text.system().db(), family))
}

/// The other installed fonts, on their way from the worker.
enum Arriving {
    NotAsked,
    Asked(Receiver<Loaded>),
    Done,
}

/// What `Font::new` was asked for.
#[derive(PartialEq)]
struct Spec {
    families: Vec<String>,
    pixels: i32,
    weight: u16,
    italic: bool,
}

/// A font as it is drawn: the family that was found for a `Spec`, and its
/// characters so far.
struct Face {
    /// `None` without any font: text then takes up room but shows nothing.
    family: Option<String>,
    weight: Weight,
    style: Style,
    pixels: i32,
    metrics: FontMetrics,
    /// The characters shaped so far, those of ASCII by their number.
    ascii: Vec<Option<Character>>,
    others: HashMap<char, Character>,
    /// The characters' glyphs, one after the other.
    glyphs: Vec<Glyph>,
    /// Texts that were shaped whole.
    rows: HashMap<Box<str>, Rc<Row>>,
}

/// A character on its own: how far it moves the pen, and its glyphs in
/// `Face::glyphs` (nearly always one).
#[derive(Clone, Copy)]
struct Character {
    advance: i32,
    first: u32,
    count: u32,
}

/// A glyph and where it goes, from the pen and the line letters stand on.
struct Glyph {
    key: CacheKey,
    x: i32,
    y: i32,
    /// Which of `Images` it is, once drawn.
    image: Cell<u32>,
}

/// A text shaped whole.
struct Row {
    /// Each glyph, and how many clusters are to the left of it.
    glyphs: Vec<(Glyph, i32)>,
    /// How far each character moves the pen, in the order of the text, and
    /// whether it starts a cluster. The rest of a cluster adds nothing.
    advances: Vec<(i32, bool)>,
}

/// Glyph images, one after the other in `data`.
#[derive(Default)]
struct Images {
    data: Vec<u8>,
    list: Vec<Image>,
    by_key: HashMap<CacheKey, u32>,
}

struct Image {
    start: usize,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    /// Four bytes a pixel (red, green, blue, alpha) for an emoji, else one:
    /// how much of the text's color it gets.
    colored: bool,
}

/// The text of one thread.
pub(super) struct Text {
    /// `None` until something opens the fonts.
    system: Option<FontSystem>,
    arriving: Arriving,
    specs: Vec<Spec>,
    /// The faces of `specs`, those used so far.
    faces: Vec<Option<Face>>,
    scaler: SwashCache,
    images: Images,
    /// What `ROW_LIMIT` counts.
    row_size: usize,
    /// `draw`'s clip, its memory kept.
    parts: Vec<Rect>,
}

/// Whether `ch` only takes up a space's room: control characters, and the
/// paragraph separator, which `cosmic-text` can't have inside a line.
fn is_gap(ch: char) -> bool {
    ch.is_control() || ch == '\u{2029}'
}

/// Whether `ch` looks the same whatever is beside it and is read from left to
/// right, so it can be shaped alone. What isn't known to is left out: that
/// text is shaped whole, which is always right and only slower.
fn is_plain(ch: char) -> bool {
    matches!(u32::from(ch),
        // Latin, Greek, Cyrillic and Armenian, without the combining marks.
        0x20..=0x2ff | 0x370..=0x482 | 0x48a..=0x58f | 0x1e00..=0x1fff
        // Punctuation, currency, arrows, math, box drawing, symbols,
        // braille, without the joiners and direction marks.
        | 0x2010..=0x2027 | 0x202f..=0x205f | 0x2070..=0x20cf | 0x2100..=0x2bff
        // Chinese, Japanese and Korean, without tone and voicing marks.
        | 0x2e80..=0x3029 | 0x3030..=0x3098 | 0x309b..=0xa4cf | 0xac00..=0xd7a3
        | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff
        // Private use (prompt symbols) and the replacement character.
        | 0xe000..=0xf8ff | 0xfffd | 0xf0000..=0x10fffd
        // Emoji, without the letters that make flags and the skin tones.
        | 0x1f000..=0x1f1e5 | 0x1f200..=0x1f3fa | 0x1f400..=0x1faff)
}

/// `text` in runs that are either plain (gaps included) or have to be shaped
/// whole (true).
fn runs(text: &str) -> impl Iterator<Item = (&str, bool)> {
    text.split_inclusive(is_gap)
        .flat_map(|piece| {
            let body = piece.trim_end_matches(is_gap);
            let gap = &piece[body.len()..];
            [(body, !body.chars().all(is_plain)), (gap, false)]
        })
        .filter(|(run, _)| !run.is_empty())
}

impl Text {
    fn new() -> Self {
        let mut text = Self {
            system: None,
            arriving: Arriving::NotAsked,
            specs: Vec::new(),
            faces: Vec::new(),
            scaler: SwashCache::new(),
            images: Images::default(),
            row_size: 0,
            parts: Vec::new(),
        };
        // `Font::default()`: what a new surface draws with.
        text.font(&["sans-serif"], 14, 400, false);
        text
    }

    /// Runs `work` on this thread's text. Only for this module's own work,
    /// never a caller's.
    pub(super) fn with<T>(work: impl FnOnce(&mut Self) -> T) -> T {
        TEXT.with_borrow_mut(work)
    }

    fn font(&mut self, families: &[&str], pixels: i32, weight: u16, italic: bool) -> Font {
        let spec = Spec {
            families: families.iter().map(|name| (*name).to_owned()).collect(),
            pixels: pixels.max(1),
            weight,
            italic,
        };
        let index = self.specs.iter().position(|known| *known == spec);
        let index = index.unwrap_or_else(|| {
            self.specs.push(spec);
            self.faces.push(None);
            self.specs.len() - 1
        });
        Font {
            index: index as u32,
            _thread: PhantomData,
        }
    }

    fn system(&mut self) -> &mut FontSystem {
        self.system.get_or_insert_with(|| {
            let fonts = fonts::open(&FontPaths::find());
            FontSystem::new_with_locale_and_db(fonts::locale(), fonts)
        })
    }

    /// Drops what was shaped. Fonts are looked for again when next used.
    fn forget_shapes(&mut self) {
        self.faces.iter_mut().for_each(|face| *face = None);
        self.row_size = 0;
    }

    fn forget_everything(&mut self) {
        self.forget_shapes();
        self.images = Images::default();
    }

    fn face(&mut self, font: Font) -> &mut Face {
        let index = font.index as usize;
        if self.faces[index].is_none() {
            self.system();
            if let Some(system) = &mut self.system {
                self.faces[index] = Some(Face::find(system, &self.specs[index]));
            }
        }
        self.faces[index].as_mut().expect("the face was just found")
    }

    pub(super) fn metrics(&mut self, font: Font) -> FontMetrics {
        self.face(font).metrics
    }

    /// `ch` on its own. A gap has a space's advance and no glyph.
    #[inline]
    fn character(&mut self, font: Font, ch: char) -> Character {
        let face = self.face(font);
        let known = if ch.is_ascii() {
            face.ascii[ch as usize]
        } else {
            face.others.get(&ch).copied()
        };
        known.unwrap_or_else(|| self.shape_character(font, ch))
    }

    fn shape_character(&mut self, font: Font, ch: char) -> Character {
        let row = if is_gap(ch) {
            let mut space = self.shape(font, " ");
            space.glyphs.clear();
            space
        } else {
            self.shape(font, ch.encode_utf8(&mut [0; 4]))
        };
        let face = self.face(font);
        let character = Character {
            advance: row.advances.iter().map(|(advance, _)| advance).sum(),
            first: face.glyphs.len() as u32,
            count: row.glyphs.len() as u32,
        };
        face.glyphs.extend(row.glyphs.into_iter().map(|(g, _)| g));
        if ch.is_ascii() {
            face.ascii[ch as usize] = Some(character);
        } else {
            face.others.insert(ch, character);
        }
        character
    }

    /// `text` shaped whole, kept for the next time.
    fn row(&mut self, font: Font, text: &str) -> Rc<Row> {
        if let Some(row) = self.face(font).rows.get(text) {
            return row.clone();
        }
        let row = Rc::new(self.shape(font, text));
        let size = row.glyphs.len() + row.advances.len();
        if self.row_size + size > ROW_LIMIT {
            for face in self.faces.iter_mut().flatten() {
                face.rows.clear();
            }
            self.row_size = 0;
        }
        self.row_size += size;
        self.face(font).rows.insert(text.into(), row.clone());
        row
    }

    /// Shapes `text`, which has no gaps, looking for the characters `font`
    /// lacks in the other fonts.
    fn shape(&mut self, font: Font, text: &str) -> Row {
        let face = self.face(font);
        let (pixels, weight, style) = (face.pixels, face.weight, face.style);
        let Some(family) = face.family.clone() else {
            return Row {
                glyphs: Vec::new(),
                advances: text.chars().map(|_| ((pixels / 2).max(1), true)).collect(),
            };
        };
        let mut features = FontFeatures::new();
        features
            .disable(FeatureTag::KERNING)
            .disable(FeatureTag::STANDARD_LIGATURES)
            .disable(FeatureTag::CONTEXTUAL_LIGATURES)
            .disable(FeatureTag::CONTEXTUAL_ALTERNATES);
        let attrs = Attrs::new()
            .family(Family::Name(&family))
            .weight(weight)
            .style(style)
            .font_features(features);
        let line = ShapeLine::new(
            self.system(),
            text,
            &AttrsList::new(&attrs),
            Shaping::Advanced,
            1,
        );
        let lines = line.layout(
            pixels as f32,
            None,
            Wrap::None,
            None,
            None,
            Hinting::Enabled,
        );

        // Text read from right to left is laid out from a width that isn't
        // rounded per glyph, so where it begins has to be looked up.
        let left = lines
            .iter()
            .flat_map(|line| &line.glyphs)
            .map(|glyph| glyph.x.round() as i32)
            .min()
            .unwrap_or(0);
        let mut widths: Vec<Option<i32>> = vec![None; text.len()];
        let mut glyphs = Vec::new();
        let mut before = 0;
        let mut cluster = None;
        for glyph in lines.iter().flat_map(|line| &line.glyphs) {
            if cluster.is_some_and(|start| start != glyph.start) {
                before += 1;
            }
            cluster = Some(glyph.start);
            if let Some(width) = widths.get_mut(glyph.start) {
                *width.get_or_insert(0) += glyph.w.round() as i32;
            }
            let placed = glyph.physical((0.0, 0.0), 1.0);
            let glyph = Glyph {
                key: placed.cache_key,
                x: placed.x - left,
                y: placed.y,
                image: Cell::new(NOT_DRAWN),
            };
            glyphs.push((glyph, before));
        }
        let advances = text
            .char_indices()
            .map(|(at, _)| (widths[at].unwrap_or(0), widths[at].is_some()))
            .collect();
        Row { glyphs, advances }
    }

    /// Calls `visit` with each character of `text` and how wide the text is
    /// up to its end, until that returns false. A tab is `tab` spaces.
    /// Everything that measures goes through here, so it always agrees.
    pub(super) fn each_width(
        &mut self,
        font: Font,
        spacing: i32,
        text: &str,
        tab: i32,
        mut visit: impl FnMut(char, i32) -> bool,
    ) {
        let mut width = 0i32;
        for (run, shaped) in runs(text) {
            if shaped {
                let row = self.row(font, run);
                for (ch, (advance, starts)) in run.chars().zip(&row.advances) {
                    let spacing = if *starts { spacing } else { 0 };
                    width = width.saturating_add(advance + spacing);
                    if !visit(ch, width) {
                        return;
                    }
                }
                continue;
            }
            for ch in run.chars() {
                let advance = self.character(font, ch).advance + spacing;
                let times = if ch == '\t' { tab } else { 1 };
                width = width.saturating_add(advance.saturating_mul(times));
                if !visit(ch, width) {
                    return;
                }
            }
        }
    }

    /// Where the lines of `text` are when wrapped at spaces to `limit`
    /// pixels. A word wider than that has a line of its own.
    pub(super) fn wrap(
        &mut self,
        font: Font,
        spacing: i32,
        text: &str,
        limit: i32,
    ) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        let mut widths = Vec::new();
        let mut paragraph = 0;
        for line in text.split_inclusive('\n') {
            let shown = line.strip_suffix('\n').unwrap_or(line);
            let shown = shown.strip_suffix('\r').unwrap_or(shown);
            widths.clear();
            widths.push(0);
            self.each_width(font, spacing, shown, 1, |ch, after| {
                // Up to each byte's end; only whole characters are asked for.
                widths.extend(std::iter::repeat_n(after, ch.len_utf8()));
                true
            });
            let (mut start, mut end, mut at) = (0, 0, 0);
            for piece in shown.split_inclusive([' ', '\t']) {
                let word = at + piece.trim_end_matches([' ', '\t']).len();
                if word > at {
                    if end > start && widths[word] - widths[start] > limit {
                        lines.push(paragraph + start..paragraph + end);
                        start = at;
                    }
                    end = word;
                }
                at += piece.len();
            }
            lines.push(paragraph + start..paragraph + end);
            paragraph += line.len();
        }
        lines
    }

    /// Draws `text` in `color` (as `pixel` gives it) with its top left at
    /// (`x`, `y`), inside the surface's clip and `clip`, all in the surface's
    /// own pixels.
    pub(super) fn draw(
        &mut self,
        pixels: &mut Pixels,
        (x, y): (i32, i32),
        font: Font,
        color: u32,
        text: &str,
        clip: Rect,
    ) {
        if self.images.data.len() > IMAGE_LIMIT {
            self.forget_everything();
        }
        let mut parts = std::mem::take(&mut self.parts);
        parts.clear();
        parts.extend(
            pixels
                .clip()
                .iter()
                .map(|part| intersection(*part, clip))
                .filter(|part| !is_empty(*part)),
        );
        if !parts.is_empty() {
            self.draw_in(pixels, (x, y), font, color, text, &parts);
        }
        self.parts = parts;
    }

    fn draw_in(
        &mut self,
        pixels: &mut Pixels,
        (x, y): (i32, i32),
        font: Font,
        color: u32,
        text: &str,
        parts: &[Rect],
    ) {
        let face = self.face(font);
        let metrics = face.metrics;
        // Accents, italics and glyphs of other fonts reach out of their
        // cell, but not by more than this.
        let reach = face.pixels.saturating_mul(2);
        let shown = around(parts);
        if y.saturating_sub(reach) >= shown.bottom
            || y.saturating_add(metrics.height()).saturating_add(reach) <= shown.top
        {
            return;
        }
        let spacing = pixels.state.letter_spacing;
        let baseline = y.saturating_add(metrics.ascent);
        let mut pen = x;
        for (run, shaped) in runs(text) {
            if shaped {
                let row = self.row(font, run);
                for (glyph, before) in &row.glyphs {
                    let at = (pen.saturating_add(before * spacing), baseline);
                    self.draw_glyph(pixels, glyph, at, color, parts);
                }
                for (advance, starts) in &row.advances {
                    let spacing = if *starts { spacing } else { 0 };
                    pen = pen.saturating_add(advance + spacing);
                }
                continue;
            }
            for ch in run.chars() {
                if pen.saturating_sub(reach) >= shown.right {
                    return;
                }
                let character = self.character(font, ch);
                let next = pen.saturating_add(character.advance + spacing);
                if next.saturating_add(reach) > shown.left {
                    let glyphs = character.first..character.first + character.count;
                    for index in glyphs {
                        self.draw_character(pixels, font, index, (pen, baseline), color, parts);
                    }
                }
                pen = next;
            }
        }
    }

    /// Draws glyph `index` of `font`'s characters.
    #[inline]
    fn draw_character(
        &mut self,
        pixels: &mut Pixels,
        font: Font,
        index: u32,
        at: (i32, i32),
        color: u32,
        parts: &[Rect],
    ) {
        let Self {
            system: Some(system),
            faces,
            scaler,
            images,
            ..
        } = self
        else {
            return;
        };
        if let Some(face) = &faces[font.index as usize] {
            let glyph = &face.glyphs[index as usize];
            images.draw(system, scaler, pixels, glyph, at, color, parts);
        }
    }

    fn draw_glyph(
        &mut self,
        pixels: &mut Pixels,
        glyph: &Glyph,
        at: (i32, i32),
        color: u32,
        parts: &[Rect],
    ) {
        if let Some(system) = &mut self.system {
            self.images
                .draw(system, &mut self.scaler, pixels, glyph, at, color, parts);
        }
    }
}

impl Face {
    /// The installed font that fits `spec` best.
    fn find(system: &mut FontSystem, spec: &Spec) -> Self {
        let style = if spec.italic {
            Style::Italic
        } else {
            Style::Normal
        };
        let mut face = Self {
            family: None,
            weight: Weight(spec.weight),
            style,
            pixels: spec.pixels,
            metrics: FontMetrics {
                ascent: spec.pixels,
                descent: (spec.pixels + 3) / 4,
                leading: 0,
            },
            ascii: vec![None; 128],
            others: HashMap::new(),
            glyphs: Vec::new(),
            rows: HashMap::new(),
        };
        let fonts = system.db();
        let families = spec.families.iter().map(String::as_str);
        let found = families
            .chain(["sans-serif", "monospace"])
            .find_map(|family| {
                let family = family_named(fonts, family)?;
                let id = fonts.query(&Query {
                    families: &[Family::Name(&family)],
                    weight: Weight(spec.weight),
                    stretch: Stretch::Normal,
                    style,
                })?;
                Some((family, id))
            });
        if let Some((family, id)) = found
            && let Some(weight) = usable_weight(system, id, spec.weight)
            && let Some(font) = system.get_font(id, weight)
        {
            face.family = Some(family);
            face.weight = weight;
            let metrics = font.metrics();
            let scale = spec.pixels as f32 / f32::from(metrics.units_per_em.max(1));
            // Rounded up, so nothing is cut off; not for a rounding error.
            let whole = |units: f32| (units * scale - 0.01).ceil().max(0.0) as i32;
            face.metrics = FontMetrics {
                ascent: whole(metrics.ascent).max(1),
                descent: whole(-metrics.descent),
                leading: (metrics.leading * scale).round().max(0.0) as i32,
            };
        }
        face
    }
}

/// The weight to ask `cosmic-text` for: `wanted` from a font with all
/// weights in one file, else the one the found face has. Asked for a weight
/// the family doesn't have, it would take another family's.
fn usable_weight(system: &mut FontSystem, id: ID, wanted: u16) -> Option<Weight> {
    let own = system.db().face(id)?.weight;
    let font = system.get_font(id, Weight(wanted))?;
    let axis = font
        .as_swash()
        .variations()
        .find_by_tag(u32::from_be_bytes(*b"wght"));
    let varies =
        axis.is_some_and(|axis| (axis.min_value()..=axis.max_value()).contains(&f32::from(wanted)));
    Some(if varies { Weight(wanted) } else { own })
}

impl Images {
    /// Draws `glyph` with the pen and the line letters stand on at (`x`,
    /// `y`), inside `parts`, which are inside the surface.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        system: &mut FontSystem,
        scaler: &mut SwashCache,
        pixels: &mut Pixels,
        glyph: &Glyph,
        (x, y): (i32, i32),
        color: u32,
        parts: &[Rect],
    ) {
        if glyph.image.get() == NOT_DRAWN {
            glyph.image.set(self.add(system, scaler, glyph.key));
        }
        // `BLANK` isn't in the list either.
        let Some(image) = self.list.get(glyph.image.get() as usize) else {
            return;
        };
        let left = x.saturating_add(glyph.x + image.left);
        let top = y.saturating_add(glyph.y - image.top);
        let area = Rect {
            left,
            top,
            right: left.saturating_add(image.width),
            bottom: top.saturating_add(image.height),
        };
        for part in parts {
            let shown = intersection(area, *part);
            if is_empty(shown) {
                continue;
            }
            let first = (shown.left - left) as usize;
            let length = (shown.right - shown.left) as usize;
            for row in shown.top..shown.bottom {
                let start = (row - top) as usize * image.width as usize + first;
                let under = pixels.row(row, shown.left, shown.right);
                if image.colored {
                    let from = image.start + start * 4;
                    let over = self.data[from..from + length * 4].as_chunks::<4>().0;
                    for (under, over) in under.iter_mut().zip(over) {
                        let color = u32::from_be_bytes([0, over[0], over[1], over[2]]);
                        *under = mix(*under, color, u32::from(over[3]));
                    }
                } else {
                    let from = image.start + start;
                    for (under, alpha) in under.iter_mut().zip(&self.data[from..from + length]) {
                        match alpha {
                            0 => {}
                            255 => *under = color,
                            alpha => *under = mix(*under, color, u32::from(*alpha)),
                        }
                    }
                }
            }
        }
    }

    /// The image of `key`, made if it isn't there yet: another row may have
    /// drawn the same glyph.
    fn add(&mut self, system: &mut FontSystem, scaler: &mut SwashCache, key: CacheKey) -> u32 {
        if let Some(index) = self.by_key.get(&key) {
            return *index;
        }
        let image = scaler.get_image_uncached(system, key);
        let index = image.map_or(BLANK, |image| {
            let placement = image.placement;
            let colored = image.content == SwashContent::Color;
            let size = placement.width as usize * placement.height as usize;
            let bytes = if colored { size * 4 } else { size };
            // Images come with one byte a pixel or four, never less.
            if size == 0 || image.data.len() < bytes {
                return BLANK;
            }
            self.list.push(Image {
                start: self.data.len(),
                left: placement.left,
                top: placement.top,
                width: placement.width as i32,
                height: placement.height as i32,
                colored,
            });
            self.data.extend_from_slice(&image.data[..bytes]);
            (self.list.len() - 1) as u32
        });
        self.by_key.insert(key, index);
        index
    }
}
