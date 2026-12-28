//! What a text is made of: which parts have to be shaped together, and where
//! a line may end.

use std::ops::Range;

/// Whether `ch` only takes up a space's room: control characters, and the
/// paragraph separator, which `cosmic-text` can't have inside a line.
pub(super) fn is_gap(ch: char) -> bool {
    ch.is_control() || ch == '\u{2029}'
}

/// Whether `ch` looks the same whatever is beside it and is read from left to
/// right, so it can be shaped alone. What isn't known to is left out: that
/// text is shaped with its neighbours, which is always right and only slower.
pub(super) fn is_plain(ch: char) -> bool {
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

/// Whether `ch` shows nothing itself, with or without a glyph: joiners,
/// direction marks and variation selectors.
pub(super) fn is_invisible(ch: char) -> bool {
    matches!(u32::from(ch),
        0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f
        | 0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x206f | 0x3164
        | 0xfe00..=0xfe0f | 0xfeff | 0xffa0 | 0xe0000..=0xe0fff)
}

/// Whether `ch` is, or makes its neighbours, read from right to left.
pub(super) fn is_right_to_left(ch: char) -> bool {
    changes_direction(ch)
        || matches!(u32::from(ch),
            0x590..=0x8ff | 0x200f | 0xfb1d..=0xfdff | 0xfe70..=0xfefe
            | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

/// Whether `ch` sets the direction of all that follows, up to its end mark.
fn changes_direction(ch: char) -> bool {
    matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Adds the runs of `text` to `runs`: which part, and whether it has to be
/// shaped as a whole. The others (gaps included) are characters side by
/// side. `shaped` says it of one character.
pub(super) fn split(
    text: &str,
    shaped: impl Fn(char) -> bool,
    runs: &mut Vec<(Range<usize>, bool)>,
) {
    if !text.chars().any(|ch| shaped(ch) && !is_gap(ch)) {
        add(runs, 0..text.len(), false);
        return;
    }
    let mut start = 0;
    for piece in text.split_inclusive(is_gap) {
        let body = piece.trim_end_matches(is_gap);
        if body.chars().any(|ch| is_right_to_left(ch) && shaped(ch)) {
            split_both_ways(body, start, &shaped, runs);
        } else {
            split_one_way(body, start, &shaped, runs);
        }
        add(runs, start + body.len()..start + piece.len(), false);
        start += piece.len();
    }
}

fn add(runs: &mut Vec<(Range<usize>, bool)>, run: Range<usize>, shaped: bool) {
    if !run.is_empty() {
        runs.push((run, shaped));
    }
}

/// `split` for `body`, which starts at `base` and is all read from left to
/// right: what has to be shaped, with the character before it (an accent's
/// letter) and the one a joiner ties to it.
fn split_one_way(
    body: &str,
    base: usize,
    shaped: impl Fn(char) -> bool,
    runs: &mut Vec<(Range<usize>, bool)>,
) {
    let mut done = 0;
    let mut open = None;
    let mut before = (0, ' ');
    for (at, ch) in body.char_indices() {
        if shaped(ch) || (open.is_some() && before.1 == '\u{200d}') {
            if open.is_none() {
                add(runs, base + done..base + before.0, false);
                open = Some(before.0);
            }
        } else if let Some(start) = open.take() {
            add(runs, base + start..base + at, true);
            done = at;
        }
        before = (at, ch);
    }
    match open {
        Some(start) => add(runs, base + start..base + body.len(), true),
        None => add(runs, base + done..base + body.len(), false),
    }
}

/// `split` for `body` with text read from right to left in it. Where such a
/// text goes depends on what is around it, so it's shaped from its first word
/// to its last.
fn split_both_ways(
    body: &str,
    base: usize,
    shaped: impl Fn(char) -> bool,
    runs: &mut Vec<(Range<usize>, bool)>,
) {
    let first = body.find(&shaped).unwrap_or(0);
    let last = body.rfind(&shaped).unwrap_or(0);
    let start = body[..first].rfind(' ').map_or(0, |space| space + 1);
    let word_end = |at: usize| body[at..].find(' ').map_or(body.len(), |space| at + space);
    let mut end = word_end(last);
    if body.chars().any(changes_direction) {
        end = body.len();
    } else {
        // Numbers after it belong to it, up to the next letter.
        for (at, ch) in body[last..].char_indices().skip(1) {
            if ch.is_alphabetic() {
                break;
            }
            if ch.is_numeric() {
                end = end.max(word_end(last + at));
            }
        }
    }
    add(runs, base..base + start, false);
    add(runs, base + start..base + end, true);
    add(runs, base + end..base + body.len(), false);
}

/// Whether `ch` is East Asian text, where a line may end on either side.
fn is_wide(ch: char) -> bool {
    matches!(u32::from(ch),
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f | 0xff01..=0xff60 | 0xffe0..=0xffe6 | 0x20000..=0x3ffff)
}

/// Punctuation that no line starts with.
fn closes(ch: char) -> bool {
    "!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕〗〞・ーヽヾゝゞ！％），．：；？］｝｡｣､･ﾞﾟ￠".contains(ch)
}

/// Punctuation that no line ends with.
fn opens(ch: char) -> bool {
    "$([{£¥‘“〈《「『【〔〖〝＄（［｛｢￡￥".contains(ch)
}

/// The parts of `line` that are never cut, without the spaces between them:
/// words, and each East Asian character with its punctuation.
pub(super) fn unbreakable(line: &str) -> impl Iterator<Item = Range<usize>> {
    let is_space = |ch: char| matches!(ch, ' ' | '\t');
    let mut chars = line.char_indices().peekable();
    std::iter::from_fn(move || {
        while chars.next_if(|(_, ch)| is_space(*ch)).is_some() {}
        let (start, mut before) = chars.next()?;
        let mut end = start + before.len_utf8();
        while let Some((at, ch)) = chars.next_if(|(_, ch)| {
            let may_end = (is_wide(before) || is_wide(*ch)) && !closes(*ch) && !opens(before);
            !is_space(*ch) && !may_end
        }) {
            before = ch;
            end = at + ch.len_utf8();
        }
        Some(start..end)
    })
}
