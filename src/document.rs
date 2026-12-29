use crate::text_search::Matcher;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use unicode_segmentation::GraphemeCursor;

/// Largest file opened as editable text. A document is held in memory as
/// lines, several times its size on disk, so opening a larger file would
/// freeze the editor for seconds or exhaust memory.
pub const MAX_OPEN_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub byte: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub serial: u64,
    pub start: Pos,
    pub end: Pos,
    pub start_utf16: usize,
    pub end_utf16: usize,
    pub text: String,
}

impl TextChange {
    /// Where the inserted text ends, i.e. `end` as it is after the change.
    pub fn new_end(&self) -> Pos {
        Document::end_of(self.start, &self.text)
    }
}

#[derive(Clone, Debug)]
struct Edit {
    start: Pos,
    old: String,
    new: String,
    before: u64,
    after: u64,
    // Made together with the edit before it (see `begin_group`).
    joined: bool,
}

// Hands each Document its `id`.
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Document {
    id: u64,
    lines: Vec<String>,
    pub path: Option<PathBuf>,
    eol: &'static str,
    // Which lines end in CRLF, kept only for a file that mixes CRLF and LF
    // (one entry per line; the last line's is unused). Otherwise every line
    // ends in `eol`, which for a mixed file is the more common ending, used
    // for new line breaks.
    crlf: Option<Vec<bool>>,
    bom: bool,
    last_saved: Option<(SystemTime, u64)>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    revision: u64,
    saved_revision: u64,
    next_revision: u64,
    change_serial: u64,
    last_change: Option<TextChange>,
    // Some while edits are grouped; true once the group has its first edit.
    group: Option<bool>,
    // Zero-based line numbers with a breakpoint set from the gutter.
    breakpoints: BTreeSet<usize>,
    // Collapsed line ranges: (start_line, end_line), inclusive.
    // Lines (start_line + 1)..=end_line are hidden from view.
    folded_ranges: BTreeSet<(usize, usize)>,
    // A background save's copy of a revision, while it's made in parts.
    save_copy: Option<SaveCopy>,
    // A session snapshot's copy of the text, by change_serial, likewise.
    text_copy: Option<(u64, LineCopy)>,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Self {
            id: next_id(),
            lines: vec![String::new()],
            path: None,
            eol: "\n",
            crlf: None,
            bom: false,
            last_saved: None,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            saved_revision: 0,
            next_revision: 1,
            change_serial: 0,
            last_change: None,
            group: None,
            breakpoints: BTreeSet::new(),
            folded_ranges: BTreeSet::new(),
            save_copy: None,
            text_copy: None,
        }
    }

    pub fn open(path: PathBuf) -> io::Result<Self> {
        let mut file = fs::File::open(&path)?;
        let metadata = file.metadata()?;
        // A binary file is recognized from its first bytes (a NUL, the check
        // Git uses), so a large one is never read whole just to be rejected.
        let mut bytes = Vec::new();
        (&mut file).take(8192).read_to_end(&mut bytes)?;
        if bytes.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "This looks like a binary file",
            ));
        }
        if metadata.len() > MAX_OPEN_BYTES {
            const MIB: u64 = 1024 * 1024;
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                format!(
                    "This file is too large to open ({} MiB); LightLine opens text files up to {} MiB",
                    metadata.len() / MIB,
                    MAX_OPEN_BYTES / MIB
                ),
            ));
        }
        file.read_to_end(&mut bytes)?;
        let bom = bytes.starts_with(&[0xef, 0xbb, 0xbf]);
        let text = std::str::from_utf8(if bom { &bytes[3..] } else { &bytes }).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "Only UTF-8 files are supported")
        })?;
        let (lines, eol, crlf) = split_lines(text);
        Ok(Self {
            id: next_id(),
            lines,
            path: Some(path),
            eol,
            crlf,
            bom,
            last_saved: Some((metadata.modified()?, metadata.len())),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            saved_revision: 0,
            next_revision: 1,
            change_serial: 0,
            last_change: None,
            group: None,
            breakpoints: BTreeSet::new(),
            folded_ranges: BTreeSet::new(),
            save_copy: None,
            text_copy: None,
        })
    }

    // Sets the initial content of a fresh, non-file-backed document (e.g. a
    // generated read-only preview) directly, bypassing undo tracking. Only
    // meaningful before any real edit has happened.
    pub fn seed(&mut self, text: &str) {
        self.continue_save_copy(usize::MAX);
        self.continue_text_copy(usize::MAX);
        self.lines = text.split('\n').map(str::to_owned).collect();
        self.crlf = None;
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub fn lines(&self) -> &[String] {
        &self.lines
    }
    pub fn line(&self, index: usize) -> &str {
        &self.lines[index]
    }
    pub fn end(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos {
            line,
            byte: self.lines[line].len(),
        }
    }
    pub fn text_range(&self, start: Pos, end: Pos) -> String {
        let start = self.clamp(start);
        let end = self.clamp(end);
        if start > end {
            return String::new();
        }
        self.slice(start, end)
    }
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    pub fn mark_clean(&mut self) {
        self.saved_revision = self.revision;
    }

    /// True while the file on disk still has the modification time and size
    /// this document last read or wrote, so a watcher event for it is this
    /// document's own save rather than an outside edit.
    pub fn disk_matches_last_save(&self) -> bool {
        let (Some(path), Some((modified, len))) = (&self.path, self.last_saved) else {
            return false;
        };
        fs::metadata(path).is_ok_and(|current| {
            current.len() == len && current.modified().is_ok_and(|time| time == modified)
        })
    }

    pub fn recovery_stamp(&self) -> Option<(u64, u32, u64)> {
        let (modified, len) = self.last_saved?;
        let duration = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some((duration.as_secs(), duration.subsec_nanos(), len))
    }

    /// Restore unsaved text without associating it with a changed/deleted original.
    pub fn recover(path: Option<&Path>, text: &str, stamp: Option<(u64, u32, u64)>) -> Self {
        let mut doc = path
            .and_then(|p| Self::open(p.to_owned()).ok())
            .filter(|doc| stamp.is_some() && doc.recovery_stamp() == stamp)
            .unwrap_or_default();
        doc.replace(Pos::default(), doc.end(), text);
        doc
    }

    /// Snap UI carets to complete characters; protocol positions still use `clamp`.
    pub fn grapheme_position(&self, pos: Pos) -> Pos {
        let pos = self.clamp(pos);
        let line = &self.lines[pos.line];
        let mut cursor = GraphemeCursor::new(pos.byte, line.len(), true);
        if cursor
            .is_boundary(line, 0)
            .expect("complete line provides grapheme context")
        {
            pos
        } else {
            self.previous(pos)
        }
    }

    pub fn breakpoints(&self) -> &BTreeSet<usize> {
        &self.breakpoints
    }

    pub fn has_breakpoint(&self, line: usize) -> bool {
        self.breakpoints.contains(&line)
    }

    // Returns true if the breakpoint is now set, false if it was cleared.
    pub fn toggle_breakpoint(&mut self, line: usize) -> bool {
        if line >= self.lines.len() {
            return false;
        }
        if !self.breakpoints.insert(line) {
            self.breakpoints.remove(&line);
            false
        } else {
            true
        }
    }

    /// If `line` opens a foldable block, returns the block's last line
    /// (inclusive). Brackets are tried first, then indentation.
    pub fn foldable_range(&self, line: usize) -> Option<usize> {
        if line >= self.lines.len() || self.lines[line].trim().is_empty() {
            return None;
        }
        let bracket = self.bracket_fold_end(line);
        // In bracket languages blocks are delimited by brackets; indentation
        // there is layout (a wrapped argument list, a JSON value), so only
        // indentation-structured files fall back to indentation folding.
        if bracket.is_some() || self.is_bracket_language() {
            return bracket.filter(|end| *end > line);
        }
        self.indent_fold_end(line).filter(|end| *end > line)
    }

    fn is_bracket_language(&self) -> bool {
        let extension = self
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        matches!(
            extension.as_str(),
            "rs" | "c"
                | "h"
                | "cc"
                | "cpp"
                | "cxx"
                | "hpp"
                | "hh"
                | "cs"
                | "java"
                | "kt"
                | "kts"
                | "go"
                | "swift"
                | "js"
                | "mjs"
                | "cjs"
                | "jsx"
                | "ts"
                | "mts"
                | "cts"
                | "tsx"
                | "json"
                | "jsonc"
                | "css"
                | "scss"
                | "less"
                | "php"
                | "dart"
                | "scala"
        )
    }

    // Comment syntax is picked from the file extension, so a `#` in CSS or a
    // `//` (floor division) in Python isn't mistaken for a comment.
    fn comment_style(&self) -> (bool, bool) {
        let extension = self
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let hash = matches!(
            extension.as_str(),
            "py" | "pyw" | "toml" | "yaml" | "yml" | "sh" | "bash" | "rb" | "ps1" | "r" | "pl"
        );
        (!hash, hash)
    }

    // Follows the outermost bracket left open on `line` to the line that
    // closes it. Brackets inside strings and comments are ignored, and a
    // closer of the wrong type (a sign of broken code) gives up instead of
    // guessing a range.
    fn bracket_fold_end(&self, line: usize) -> Option<usize> {
        const MAX_SCAN_LINES: usize = 5_000;
        let (slash_comments, hash_comments) = self.comment_style();
        // Rust lifetimes ('a) would open a never-closed "string".
        let rust = self
            .path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
        let mut stack: Vec<u8> = Vec::new();
        let mut in_block_comment = false;
        let last = self.lines.len().min(line + MAX_SCAN_LINES);
        for (index, text) in self.lines[line..last].iter().enumerate() {
            let current = line + index;
            let bytes = text.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if in_block_comment {
                    if bytes[i..].starts_with(b"*/") {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                match bytes[i] {
                    b'/' if slash_comments && bytes.get(i + 1) == Some(&b'/') => break,
                    b'/' if slash_comments && bytes.get(i + 1) == Some(&b'*') => {
                        in_block_comment = true;
                        i += 2;
                        continue;
                    }
                    b'#' if hash_comments => break,
                    quote @ (b'"' | b'`' | b'\'') if quote != b'\'' || !rust => {
                        i += 1;
                        while i < bytes.len() && bytes[i] != quote {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    open @ (b'{' | b'[' | b'(') => stack.push(open),
                    close @ (b'}' | b']' | b')') => {
                        let open = match close {
                            b'}' => b'{',
                            b']' => b'[',
                            _ => b'(',
                        };
                        match stack.last() {
                            // A closer on the first line with nothing open
                            // belongs to an earlier block (`} else {`).
                            None if current == line => {}
                            Some(top) if *top == open => {
                                stack.pop();
                                if stack.is_empty() && current > line {
                                    return Some(current);
                                }
                            }
                            _ => return None,
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            if current == line && stack.is_empty() {
                return None;
            }
        }
        None
    }

    // Python/YAML-style blocks: the run of following lines indented deeper
    // than `line` (blank lines inside the run are included).
    fn indent_fold_end(&self, line: usize) -> Option<usize> {
        let indent = |s: &str| -> usize {
            s.chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum()
        };
        let base = indent(&self.lines[line]);
        let mut end = None;
        for (offset, text) in self.lines[line + 1..].iter().enumerate() {
            if text.trim().is_empty() {
                continue;
            }
            if indent(text) <= base {
                break;
            }
            end = Some(line + 1 + offset);
        }
        end
    }

    /// Returns the end line if `line` is currently the start of a folded range.
    pub fn is_folded_start(&self, line: usize) -> Option<usize> {
        self.folded_ranges
            .range((line, 0)..=(line, usize::MAX))
            .next()
            .map(|(_, end)| *end)
    }

    /// Checks if a line is hidden inside any currently folded range.
    pub fn is_line_hidden(&self, line: usize) -> bool {
        self.folded_ranges
            .iter()
            .any(|(start, end)| line > *start && line <= *end)
    }

    /// The line that is shown in place of `line`: `line` itself if visible,
    /// otherwise the start line of the outermost fold hiding it.
    pub fn visible_line_for(&self, line: usize) -> usize {
        self.folded_ranges
            .iter()
            .filter(|(start, end)| line > *start && line <= *end)
            .map(|(start, _)| *start)
            .min()
            .unwrap_or(line)
    }

    pub fn has_folds(&self) -> bool {
        !self.folded_ranges.is_empty()
    }

    // The hidden line runs of all folds, merged so nested and overlapping
    // folds count each hidden line once: (first hidden, last hidden).
    fn hidden_runs(&self) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for &(start, end) in &self.folded_ranges {
            let (first, last) = (start + 1, end);
            match runs.last_mut() {
                Some(run) if first <= run.1 + 1 => run.1 = run.1.max(last),
                _ => runs.push((first, last)),
            }
        }
        runs
    }

    /// Number of rows the document takes on screen: lines minus hidden ones.
    pub fn visible_line_count(&self) -> usize {
        let hidden: usize = self
            .hidden_runs()
            .iter()
            .map(|(first, last)| last + 1 - first)
            .sum();
        self.lines.len() - hidden.min(self.lines.len())
    }

    /// The screen row of `line` counted from the top of the document, for
    /// the scrollbar. A hidden line reports its fold's row.
    pub fn visual_index(&self, line: usize) -> usize {
        let line = self.visible_line_for(line);
        let hidden_before: usize = self
            .hidden_runs()
            .iter()
            .filter(|(first, _)| *first <= line)
            .map(|(first, last)| (*last).min(line) + 1 - first)
            .sum();
        line - hidden_before
    }

    /// The document line shown on screen row `row` (counted from the top of
    /// the document); the inverse of `visual_index`.
    pub fn line_at_visual_index(&self, row: usize) -> usize {
        let mut line = row;
        for (first, last) in self.hidden_runs() {
            if first <= line {
                line += last + 1 - first;
            } else {
                break;
            }
        }
        line.min(self.lines.len().saturating_sub(1))
    }

    /// Toggles the fold state for `line`.
    /// Returns true if toggled.
    pub fn toggle_fold(&mut self, line: usize) -> bool {
        if let Some(end) = self.is_folded_start(line) {
            self.folded_ranges.remove(&(line, end));
            return true;
        }
        if let Some(end) = self.foldable_range(line) {
            self.folded_ranges.insert((line, end));
            return true;
        }
        false
    }

    /// Unfolds every fold that hides `line`, so a cursor that lands there
    /// (search, go to definition, undo) is never inside collapsed text.
    /// Returns true if anything was unfolded.
    pub fn unfold_to_reveal(&mut self, line: usize) -> bool {
        let before = self.folded_ranges.len();
        self.folded_ranges
            .retain(|(start, end)| !(line > *start && line <= *end));
        self.folded_ranges.len() != before
    }

    // Keeps folds attached to their text across an edit that replaced lines
    // `start..=old_end` with lines `start..=new_end`: folds after the edit
    // move with it, folds before it stay, and a fold the edit reached into
    // is dropped rather than left covering the wrong lines. Typing on a
    // fold's own (visible) first line keeps the fold.
    fn shift_folds(&mut self, start: usize, old_end: usize, new_end: usize) {
        if self.folded_ranges.is_empty() {
            return;
        }
        let single_line_edit = start == old_end && old_end == new_end;
        self.folded_ranges = std::mem::take(&mut self.folded_ranges)
            .into_iter()
            .filter_map(|(s, e)| {
                if e < start || (single_line_edit && s == start) {
                    Some((s, e))
                } else if s > old_end {
                    Some((s - old_end + new_end, e - old_end + new_end))
                } else {
                    None
                }
            })
            .collect();
    }

    /// Skips past any folded ranges to the next visible line after `line`.
    pub fn next_visible_line(&self, line: usize) -> usize {
        let count = self.line_count();
        if count == 0 {
            return 0;
        }
        let line = self.visible_line_for(line);
        let mut cur = match self.is_folded_start(line) {
            Some(end) => end + 1,
            None => line + 1,
        };
        while cur < count && self.is_line_hidden(cur) {
            cur += 1;
        }
        if cur >= count { line } else { cur }
    }

    /// Skips backward past any folded ranges to the previous visible line before `line`.
    pub fn prev_visible_line(&self, line: usize) -> usize {
        let line = self.visible_line_for(line);
        self.visible_line_for(line.saturating_sub(1))
    }

    /// Moves `rows` visible lines down (positive) or up (negative) from
    /// `line`, stopping at the first or last line.
    pub fn step_visible_lines(&self, line: usize, rows: isize) -> usize {
        let mut current = self.visible_line_for(line);
        for _ in 0..rows.unsigned_abs() {
            let next = if rows > 0 {
                self.next_visible_line(current)
            } else {
                self.prev_visible_line(current)
            };
            if next == current {
                break;
            }
            current = next;
        }
        current
    }

    /// The screen row of `line` when the view starts at `first_line`, or
    /// None if it is above the view or more than `max_rows` rows below it.
    /// A hidden line reports the row of the fold that hides it.
    pub fn visual_row_of(&self, first_line: usize, line: usize, max_rows: usize) -> Option<usize> {
        let first = self.visible_line_for(first_line);
        let target = self.visible_line_for(line);
        if target < first {
            return None;
        }
        if !self.has_folds() {
            return (target - first <= max_rows).then_some(target - first);
        }
        let mut current = first;
        for row in 0..=max_rows {
            if current == target {
                return Some(row);
            }
            let next = self.next_visible_line(current);
            if next == current {
                break;
            }
            current = next;
        }
        None
    }

    /// Maps a visual row offset (from `first_line`) to the actual document line index,
    /// skipping collapsed lines. Returns None if row goes past the document end.
    pub fn visual_row_to_doc_line(&self, first_line: usize, row: usize) -> Option<usize> {
        let count = self.line_count();
        if count == 0 || first_line >= count {
            return None;
        }
        if !self.has_folds() {
            return (first_line + row < count).then_some(first_line + row);
        }
        let mut current = self.visible_line_for(first_line);
        for _ in 0..row {
            let next = self.next_visible_line(current);
            if next == current {
                return None;
            }
            current = next;
        }
        Some(current)
    }

    pub fn change_serial(&self) -> u64 {
        self.change_serial
    }

    /// Unique to this document in this process: unlike `change_serial`, it
    /// tells a reloaded file's new document from the one it replaced.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn last_change(&self) -> Option<&TextChange> {
        self.last_change.as_ref()
    }

    pub fn byte_len(&self) -> usize {
        self.lines.iter().map(String::len).sum::<usize>() + self.lines.len() - 1
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Where `pos` is in `text()`, in bytes; the inverse of `pos_at`.
    pub fn offset_of(&self, pos: Pos) -> usize {
        let pos = self.clamp(pos);
        self.lines[..pos.line]
            .iter()
            .map(|line| line.len() + 1)
            .sum::<usize>()
            + pos.byte
    }

    /// The position `offset` bytes into `text()`, clamped to the document.
    pub fn pos_at(&self, mut offset: usize) -> Pos {
        for (line, text) in self.lines.iter().enumerate() {
            if offset <= text.len() {
                return self.clamp(Pos { line, byte: offset });
            }
            offset -= text.len() + 1;
        }
        self.end()
    }

    pub fn utf16_column(&self, pos: Pos) -> usize {
        let pos = self.clamp(pos);
        let before = &self.lines[pos.line][..pos.byte];
        // Every edit asks for two of these. ASCII is one UTF-16 unit a byte,
        // and checking for it is far quicker than encoding: on a 512 KiB
        // minified line, encoding made each keystroke cost about 0.3 ms.
        if before.is_ascii() {
            before.len()
        } else {
            before.encode_utf16().count()
        }
    }

    fn record_change(&mut self, start: Pos, end: Pos, text: String) {
        let start_utf16 = self.utf16_column(start);
        let end_utf16 = self.utf16_column(end);
        self.change_serial += 1;
        self.last_change = Some(TextChange {
            serial: self.change_serial,
            start,
            end,
            start_utf16,
            end_utf16,
            text,
        });
    }

    pub fn clamp(&self, mut pos: Pos) -> Pos {
        pos.line = pos.line.min(self.lines.len() - 1);
        pos.byte = pos.byte.min(self.lines[pos.line].len());
        while !self.lines[pos.line].is_char_boundary(pos.byte) {
            pos.byte -= 1;
        }
        pos
    }

    pub fn previous(&self, pos: Pos) -> Pos {
        let pos = self.clamp(pos);
        if pos.byte > 0 {
            let line = &self.lines[pos.line];
            let byte = GraphemeCursor::new(pos.byte, line.len(), true)
                .prev_boundary(line, 0)
                .expect("complete line provides grapheme context")
                .unwrap_or(0);
            Pos {
                line: pos.line,
                byte,
            }
        } else if pos.line > 0 {
            Pos {
                line: pos.line - 1,
                byte: self.lines[pos.line - 1].len(),
            }
        } else {
            pos
        }
    }

    pub fn next(&self, pos: Pos) -> Pos {
        let pos = self.clamp(pos);
        if pos.byte < self.lines[pos.line].len() {
            let line = &self.lines[pos.line];
            let byte = GraphemeCursor::new(pos.byte, line.len(), true)
                .next_boundary(line, 0)
                .expect("complete line provides grapheme context")
                .unwrap_or(line.len());
            Pos {
                line: pos.line,
                byte,
            }
        } else if pos.line + 1 < self.lines.len() {
            Pos {
                line: pos.line + 1,
                byte: 0,
            }
        } else {
            pos
        }
    }

    fn char_before(&self, pos: Pos) -> Option<char> {
        let pos = self.clamp(pos);
        if pos.byte > 0 {
            self.lines[pos.line][..pos.byte].chars().next_back()
        } else if pos.line > 0 {
            Some('\n')
        } else {
            None
        }
    }

    fn char_at(&self, pos: Pos) -> Option<char> {
        let pos = self.clamp(pos);
        self.lines[pos.line][pos.byte..]
            .chars()
            .next()
            .or_else(|| (pos.line + 1 < self.lines.len()).then_some('\n'))
    }

    pub fn previous_word(&self, pos: Pos) -> Pos {
        let mut pos = self.clamp(pos);
        while self.char_before(pos).is_some_and(char::is_whitespace) {
            pos = self.previous(pos);
        }
        let Some(first) = self.char_before(pos) else {
            return pos;
        };
        let word = first.is_alphanumeric() || first == '_';
        while self
            .char_before(pos)
            .is_some_and(|ch| !ch.is_whitespace() && (ch.is_alphanumeric() || ch == '_') == word)
        {
            pos = self.previous(pos);
        }
        pos
    }

    pub fn next_word(&self, pos: Pos) -> Pos {
        let mut pos = self.clamp(pos);
        if let Some(first) = self.char_at(pos)
            && !first.is_whitespace()
        {
            let word = first.is_alphanumeric() || first == '_';
            while self.char_at(pos).is_some_and(|ch| {
                !ch.is_whitespace() && (ch.is_alphanumeric() || ch == '_') == word
            }) {
                pos = self.next(pos);
            }
        }
        while self.char_at(pos).is_some_and(char::is_whitespace) {
            pos = self.next(pos);
        }
        pos
    }

    /// The next match of `matcher` from `origin`, wrapping round the end of
    /// the document as `find_forward` does: (start, end).
    pub fn find_next(&self, origin: Pos, matcher: &Matcher) -> Option<(Pos, Pos)> {
        self.find_next_within(origin, matcher, usize::MAX)
    }

    /// `find_next`, looking through at most `lines` lines from `origin`'s:
    /// None when there's no match in them, whatever lies further on.
    pub fn find_next_within(
        &self,
        origin: Pos,
        matcher: &Matcher,
        lines: usize,
    ) -> Option<(Pos, Pos)> {
        let origin = self.clamp(origin);
        let count = self.line_count();
        (0..=count.min(lines.saturating_sub(1))).find_map(|step| {
            let line = (origin.line + step) % count;
            let text = self.line(line);
            let (start, end) = if step == count {
                // Back on the first line: only what ends before the origin.
                matcher
                    .find_at(text, 0)
                    .filter(|(_, end)| *end <= origin.byte)?
            } else {
                matcher.find_at(text, if step == 0 { origin.byte } else { 0 })?
            };
            Some((Pos { line, byte: start }, Pos { line, byte: end }))
        })
    }

    /// The previous match of `matcher` before `origin`, wrapping round the
    /// start of the document as `find_backward` does.
    pub fn find_previous(&self, origin: Pos, matcher: &Matcher) -> Option<(Pos, Pos)> {
        let origin = self.clamp(origin);
        let count = self.line_count();
        (0..=count).find_map(|step| {
            let line = (origin.line + count - step % count) % count;
            let text = self.line(line);
            let mut found = matcher.matches(text).filter(|(start, end)| {
                if step == 0 {
                    *end <= origin.byte
                } else if step == count {
                    *start >= origin.byte
                } else {
                    true
                }
            });
            let (start, end) = found.by_ref().last()?;
            Some((Pos { line, byte: start }, Pos { line, byte: end }))
        })
    }

    /// Every match of `matcher` from the top of the document down.
    pub fn find_matches(&self, matcher: &Matcher) -> Vec<(Pos, Pos)> {
        (0..self.line_count())
            .flat_map(|line| {
                matcher
                    .matches(self.line(line))
                    .map(move |(start, end)| (Pos { line, byte: start }, Pos { line, byte: end }))
            })
            .collect()
    }

    pub fn find_forward(&self, origin: Pos, query: &str) -> Option<Pos> {
        if query.is_empty() {
            return None;
        }
        let origin = self.clamp(origin);
        let count = self.line_count();
        (0..=count).find_map(|step| {
            let line = (origin.line + step) % count;
            let text = self.line(line);
            let from = if step == 0 { origin.byte } else { 0 };
            let to = if step == count {
                origin.byte
            } else {
                text.len()
            };
            text.get(from..to)?.find(query).map(|offset| Pos {
                line,
                byte: from + offset,
            })
        })
    }

    /// Every non-overlapping match of `query` from the top of the document
    /// down, without wrapping around the way `find_forward` does.
    pub fn find_all(&self, query: &str) -> Vec<Pos> {
        if query.is_empty() {
            return Vec::new();
        }
        self.lines
            .iter()
            .enumerate()
            .flat_map(|(line, text)| {
                text.match_indices(query)
                    .map(move |(byte, _)| Pos { line, byte })
            })
            .collect()
    }

    pub fn find_backward(&self, origin: Pos, query: &str) -> Option<Pos> {
        if query.is_empty() {
            return None;
        }
        let origin = self.clamp(origin);
        let count = self.line_count();
        (0..=count).find_map(|step| {
            let line = (origin.line + count - step % count) % count;
            let text = self.line(line);
            let from = if step == count { origin.byte } else { 0 };
            let to = if step == 0 { origin.byte } else { text.len() };
            text.get(from..to)?.rfind(query).map(|offset| Pos {
                line,
                byte: from + offset,
            })
        })
    }

    fn slice(&self, start: Pos, end: Pos) -> String {
        if start.line == end.line {
            return self.lines[start.line][start.byte..end.byte].to_owned();
        }
        let mut text = self.lines[start.line][start.byte..].to_owned();
        for line in start.line + 1..end.line {
            text.push('\n');
            text.push_str(&self.lines[line]);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.byte]);
        text
    }

    fn replace_raw(&mut self, start: Pos, end: Pos, replacement: &str) -> Pos {
        if self.save_copy.is_none() && self.text_copy.is_none() {
            return self.edit_lines(start, end, replacement);
        }
        let mut save = self.save_copy.take();
        let mut text = self.text_copy.take();
        let copies = save
            .iter_mut()
            .map(|save| &mut save.copy)
            .chain(text.iter_mut().map(|(_, copy)| copy));
        for copy in copies {
            self.copy_before_edit(copy, start.line, end.line);
        }
        let count = self.lines.len();
        let cursor = self.edit_lines(start, end, replacement);
        let delta = self.lines.len() as isize - count as isize;
        let copies = save
            .iter_mut()
            .map(|save| &mut save.copy)
            .chain(text.iter_mut().map(|(_, copy)| copy));
        for copy in copies {
            copy.shift_after(end.line, delta);
        }
        (self.save_copy, self.text_copy) = (save, text);
        cursor
    }

    fn edit_lines(&mut self, start: Pos, end: Pos, replacement: &str) -> Pos {
        // Typing, deleting or pasting within one line: edited in place, which
        // moves only the text after the edit. Copying the line's two halves
        // and rebuilding it cost each keystroke the whole line, about 0.2 ms
        // on a 512 KiB minified line. The line count doesn't change, so line
        // endings stay as they are; folds and breakpoints are updated the
        // same way as below.
        if start.line == end.line && !replacement.contains('\n') {
            self.lines[start.line].replace_range(start.byte..end.byte, replacement);
            self.shift_folds(start.line, end.line, start.line);
            self.shift_breakpoints(start, end, start.line);
            return Pos {
                line: start.line,
                byte: start.byte + replacement.len(),
            };
        }
        let prefix = self.lines[start.line][..start.byte].to_owned();
        let suffix = self.lines[end.line][end.byte..].to_owned();
        let parts: Vec<&str> = replacement.split('\n').collect();
        let cursor = if parts.len() == 1 {
            Pos {
                line: start.line,
                byte: prefix.len() + parts[0].len(),
            }
        } else {
            Pos {
                line: start.line + parts.len() - 1,
                byte: parts.last().unwrap().len(),
            }
        };
        let mut new_lines: Vec<String> = parts.iter().map(|s| (*s).to_owned()).collect();
        new_lines[0].insert_str(0, &prefix);
        new_lines.last_mut().unwrap().push_str(&suffix);
        let new_end = start.line + new_lines.len() - 1;
        if let Some(crlf) = &mut self.crlf {
            // The line holding what followed the edit keeps its ending, and
            // line breaks the edit made use the file's usual one. Enter at
            // the end of a line leaves that line as it was and ends the new
            // one the usual way, so only the new line shows in a diff.
            let usual = self.eol == "\r\n";
            let mut endings = vec![usual; new_lines.len()];
            let keeper = if suffix.is_empty() && !prefix.is_empty() {
                0
            } else {
                endings.len() - 1
            };
            endings[keeper] = crlf[end.line];
            crlf.splice(start.line..=end.line, endings);
        }
        self.lines.splice(start.line..=end.line, new_lines);
        self.shift_folds(start.line, end.line, new_end);
        self.shift_breakpoints(start, end, new_end);
        cursor
    }

    // Keeps breakpoints on their code across an edit that replaced `start..end`
    // and now ends on line `new_end`. A breakpoint stays on the first line if
    // text before the edit is left there, follows the last line's remaining
    // text, moves with lines after the edit, and goes away with lines the edit
    // removed whole.
    fn shift_breakpoints(&mut self, start: Pos, end: Pos, new_end: usize) {
        if self.breakpoints.is_empty() || (start.line == end.line && end.line == new_end) {
            return;
        }
        self.breakpoints = std::mem::take(&mut self.breakpoints)
            .into_iter()
            .filter_map(|line| {
                if line < start.line || (line == start.line && start.byte > 0) {
                    Some(line)
                } else if line == end.line {
                    Some(new_end)
                } else if line > end.line {
                    Some(line - end.line + new_end)
                } else {
                    None
                }
            })
            .collect();
    }

    pub fn replace(&mut self, start: Pos, end: Pos, replacement: &str) -> Pos {
        let (start, end) = (self.clamp(start), self.clamp(end));
        if start.line > end.line || (start.line == end.line && start.byte > end.byte) {
            return start;
        }
        let replacement = replacement.replace("\r\n", "\n").replace('\r', "\n");
        let old = self.slice(start, end);
        if old == replacement {
            return end;
        }
        self.record_change(start, end, replacement.clone());
        let new_end = self.replace_raw(start, end, &replacement);
        let after = self.next_revision;
        self.next_revision += 1;
        let joined = match &mut self.group {
            Some(started) => std::mem::replace(started, true),
            None => false,
        };
        self.undo.push(Edit {
            start,
            old,
            new: replacement,
            before: self.revision,
            after,
            joined,
        });
        self.redo.clear();
        self.revision = after;
        new_end
    }

    fn end_of(start: Pos, text: &str) -> Pos {
        let count = text.bytes().filter(|b| *b == b'\n').count();
        if count == 0 {
            Pos {
                line: start.line,
                byte: start.byte + text.len(),
            }
        } else {
            Pos {
                line: start.line + count,
                byte: text.rsplit('\n').next().unwrap().len(),
            }
        }
    }

    /// Edits made from here until `end_group` are undone and redone as one:
    /// after each step of that, `undo_continues` or `redo_continues` is true
    /// until the whole group is done.
    pub fn begin_group(&mut self) {
        self.group = Some(false);
    }

    pub fn end_group(&mut self) {
        self.group = None;
    }

    /// After `undo`: the edit just undone was grouped with the one now next
    /// to undo.
    pub fn undo_continues(&self) -> bool {
        self.redo.last().is_some_and(|edit| edit.joined)
    }

    /// After `redo`: the edit now next to redo is grouped with the one just
    /// redone.
    pub fn redo_continues(&self) -> bool {
        self.redo.last().is_some_and(|edit| edit.joined)
    }

    pub fn undo(&mut self) -> Option<(Pos, usize)> {
        if let Some(edit) = self.undo.pop() {
            let line = edit.start.line;
            let end = Self::end_of(edit.start, &edit.new);
            self.record_change(edit.start, end, edit.old.clone());
            let cursor = self.replace_raw(edit.start, end, &edit.old);
            self.revision = edit.before;
            self.redo.push(edit);
            Some((cursor, line))
        } else {
            None
        }
    }

    pub fn redo(&mut self) -> Option<(Pos, usize)> {
        if let Some(edit) = self.redo.pop() {
            let line = edit.start.line;
            let end = Self::end_of(edit.start, &edit.old);
            self.record_change(edit.start, end, edit.new.clone());
            let cursor = self.replace_raw(edit.start, end, &edit.new);
            self.revision = edit.after;
            self.undo.push(edit);
            Some((cursor, line))
        } else {
            None
        }
    }

    /// True when this document's file was changed (or deleted) by something
    /// else since it was last read or written here.
    pub fn changed_on_disk(&self) -> bool {
        let (Some(path), Some((modified, len))) = (&self.path, self.last_saved) else {
            return false;
        };
        fs::metadata(path)
            .is_ok_and(|current| current.len() != len || current.modified().ok() != Some(modified))
            || !path.exists()
    }

    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        self.check_unchanged_on_disk(path)?;
        self.save_over_disk_changes(path)
    }

    /// The check `save` makes before writing: an error when `path` is this
    /// document's file and it changed on disk since it was read or written.
    pub fn check_unchanged_on_disk(&self, path: &Path) -> io::Result<()> {
        if self.path.as_deref() == Some(path)
            && let Some((modified, len)) = self.last_saved
        {
            let current = fs::metadata(path)?;
            if current.modified()? != modified || current.len() != len {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "File changed on disk; save to a different path",
                ));
            }
        }
        Ok(())
    }

    /// Like `save`, but writes even if the file changed on disk since it was
    /// read: for when the user chose to keep their version over that change.
    pub fn save_over_disk_changes(&mut self, path: &Path) -> io::Result<()> {
        let stamp = write_file(path, |writer| self.write_contents(writer))?;
        self.finish_save(path, stamp, self.revision);
        Ok(())
    }

    /// The bytes `save` would write, with this revision, for writing on
    /// another thread (`SaveSnapshot::write`, then `finish_save`). It makes
    /// no disk check: call `check_unchanged_on_disk` first where `save` would.
    /// Starts copying this revision's file contents for a background save a
    /// part at a time (`continue_save_copy`), so the copy never holds the UI
    /// thread for long. Edits made meanwhile first copy the lines they change
    /// that aren't copied yet, so the copy keeps this revision's text.
    /// Replaces a copy already under way.
    pub fn start_save_copy(&mut self, path: &Path) {
        self.save_copy = Some(SaveCopy {
            path: path.to_owned(),
            revision: self.revision,
            copy: self.new_copy(true),
        });
    }

    /// Copies up to `lines` more lines of the save copy under way. True once
    /// all of it is copied, or when there is none.
    pub fn continue_save_copy(&mut self, lines: usize) -> bool {
        let Some(mut save) = self.save_copy.take() else {
            return true;
        };
        self.copy_more(&mut save.copy, lines);
        let done = save.copy.lines_left() == 0;
        self.save_copy = Some(save);
        done
    }

    /// Lines the save copy under way still has to copy, if there is one.
    pub fn save_copy_lines_left(&self) -> Option<usize> {
        self.save_copy.as_ref().map(|save| save.copy.lines_left())
    }

    /// Finishes the save copy under way, copying what is left now, and hands
    /// it over to write.
    pub fn take_save_copy(&mut self) -> Option<SaveSnapshot> {
        let mut save = self.save_copy.take()?;
        self.copy_more(&mut save.copy, usize::MAX);
        Some(SaveSnapshot {
            path: save.path,
            revision: save.revision,
            parts: save.copy.into_parts(),
        })
    }

    /// Drops the save copy under way, if any.
    pub fn cancel_save_copy(&mut self) {
        self.save_copy = None;
    }

    /// Starts copying the text as it is now (lines joined by `\n`, as
    /// `text` has it) a part at a time, like `start_save_copy`: for a session
    /// snapshot. Replaces a text copy already under way.
    pub fn start_text_copy(&mut self) {
        self.text_copy = Some((self.change_serial, self.new_copy(false)));
    }

    /// Copies up to `lines` more lines of the text copy under way. True once
    /// all of it is copied, or when there is none.
    pub fn continue_text_copy(&mut self, lines: usize) -> bool {
        let Some((serial, mut copy)) = self.text_copy.take() else {
            return true;
        };
        self.copy_more(&mut copy, lines);
        let done = copy.lines_left() == 0;
        self.text_copy = Some((serial, copy));
        done
    }

    /// The `change_serial` the text copy under way is of, if there is one.
    pub fn text_copy_serial(&self) -> Option<u64> {
        self.text_copy.as_ref().map(|(serial, _)| *serial)
    }

    /// Finishes the text copy under way, copying what is left now: its
    /// `change_serial` and the pieces that join into the text.
    pub fn take_text_copy(&mut self) -> Option<(u64, Vec<String>)> {
        let (serial, mut copy) = self.text_copy.take()?;
        self.copy_more(&mut copy, usize::MAX);
        Some((serial, copy.into_parts()))
    }

    // A copy of every line, nothing copied yet: as the file has them (`file`)
    // or as `text` has them.
    fn new_copy(&self, file: bool) -> LineCopy {
        let mut parts = Vec::with_capacity(2);
        if file && self.bom {
            parts.push(CopyPart::Copied("\u{feff}".to_owned()));
        }
        parts.push(CopyPart::Lines(0, self.lines.len()));
        LineCopy { file, parts }
    }

    // Copies up to `lines` more lines of `copy`, first to last.
    fn copy_more(&self, copy: &mut LineCopy, lines: usize) {
        let mut budget = lines;
        while budget > 0 {
            let Some(index) = copy
                .parts
                .iter()
                .position(|part| matches!(part, CopyPart::Lines(..)))
            else {
                break;
            };
            let CopyPart::Lines(start, end) = copy.parts[index] else {
                unreachable!()
            };
            let upto = end.min(start.saturating_add(budget));
            budget -= upto - start;
            let copied = CopyPart::Copied(self.copy_lines(start, upto, copy.file));
            if upto < end {
                copy.parts[index] = CopyPart::Lines(upto, end);
                copy.parts.insert(index, copied);
            } else {
                copy.parts[index] = copied;
            }
        }
    }

    // Before an edit of lines `first..=last`: copies those of them `copy`
    // hasn't copied yet, as they are now.
    fn copy_before_edit(&self, copy: &mut LineCopy, first: usize, last: usize) {
        let mut index = 0;
        while index < copy.parts.len() {
            if let CopyPart::Lines(start, end) = copy.parts[index]
                && start <= last
                && end > first
            {
                let (from, to) = (start.max(first), end.min(last + 1));
                let mut replacement = Vec::with_capacity(3);
                if start < from {
                    replacement.push(CopyPart::Lines(start, from));
                }
                replacement.push(CopyPart::Copied(self.copy_lines(from, to, copy.file)));
                if to < end {
                    replacement.push(CopyPart::Lines(to, end));
                }
                let added = replacement.len();
                copy.parts.splice(index..=index, replacement);
                index += added;
            } else {
                index += 1;
            }
        }
    }

    // Lines `start..end`, each followed by its line ending except the
    // document's last line: the file's endings (`file`), or `\n`.
    fn copy_lines(&self, start: usize, end: usize, file: bool) -> String {
        let ending = |line: usize| match &self.crlf {
            _ if !file => "\n",
            Some(crlf) if crlf[line] => "\r\n",
            Some(_) => "\n",
            None => self.eol,
        };
        let last = self.lines.len().saturating_sub(1);
        let size: usize = (start..end)
            .map(|line| self.lines[line].len() + if line < last { ending(line).len() } else { 0 })
            .sum();
        let mut text = String::with_capacity(size);
        for line in start..end {
            text.push_str(&self.lines[line]);
            if line < last {
                text.push_str(ending(line));
            }
        }
        text
    }

    /// Records a finished write of revision `revision` to `path`, with the
    /// file's modification time and length after it. The document stays
    /// dirty if it was edited since that revision.
    pub fn finish_save(&mut self, path: &Path, stamp: SaveStamp, revision: u64) {
        self.path = Some(path.to_owned());
        self.last_saved = Some(stamp);
        self.saved_revision = revision;
    }

    /// Whether lines end in CRLF (true), LF (false), or a mix (None).
    pub fn line_ending(&self) -> Option<bool> {
        match &self.crlf {
            Some(_) => None,
            None => Some(self.eol == "\r\n"),
        }
    }

    /// Ends every line with CRLF (`crlf`) or LF from the next save on; a
    /// file that mixes them becomes uniform. True when that changes what a
    /// save writes. Not an edit: it isn't undone with Ctrl+Z.
    pub fn set_line_ending(&mut self, crlf: bool) -> bool {
        if self.line_ending() == Some(crlf) {
            return false;
        }
        // A save under way keeps the endings it started with.
        self.continue_save_copy(usize::MAX);
        self.eol = if crlf { "\r\n" } else { "\n" };
        self.crlf = None;
        true
    }

    /// The revision the text is at; `start_save_copy` records it.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    // The file's bytes: the BOM, then each line with its ending.
    fn write_contents(&self, writer: &mut impl Write) -> io::Result<()> {
        if self.bom {
            writer.write_all(&[0xef, 0xbb, 0xbf])?;
        }
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                let crlf = self.crlf.as_ref().map(|crlf| crlf[i - 1]);
                let ending = match crlf {
                    Some(true) => "\r\n",
                    Some(false) => "\n",
                    None => self.eol,
                };
                writer.write_all(ending.as_bytes())?;
            }
            writer.write_all(line.as_bytes())?;
        }
        Ok(())
    }
}

/// A file's modification time and length right after LightLine wrote it.
pub type SaveStamp = (SystemTime, u64);

/// A document's file contents as of one revision (`Document::take_save_copy`),
/// to be written off the UI thread.
pub struct SaveSnapshot {
    pub path: PathBuf,
    pub revision: u64,
    // The file's contents, in order.
    parts: Vec<String>,
}

impl SaveSnapshot {
    pub fn len(&self) -> usize {
        self.parts.iter().map(String::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Writes the file exactly as `Document::save_over_disk_changes` does,
    /// and returns the stamp to pass to `Document::finish_save`.
    pub fn write(&self) -> io::Result<SaveStamp> {
        write_file(&self.path, |writer| {
            for part in &self.parts {
                writer.write_all(part.as_bytes())?;
            }
            Ok(())
        })
    }
}

/// A revision's file contents being copied a part at a time for a
/// background save (`Document::start_save_copy`).
struct SaveCopy {
    path: PathBuf,
    // The revision whose text is copied.
    revision: u64,
    copy: LineCopy,
}

// The document's lines being copied a part at a time. Edits tell it first
// (`Document::copy_before_edit`, `shift_after`), so it keeps the text it
// started from.
struct LineCopy {
    // With the file's line endings and BOM, or as `Document::text` has it.
    file: bool,
    // The text in order: copied, and lines still to copy (start, end),
    // numbered as the document has them now.
    parts: Vec<CopyPart>,
}

enum CopyPart {
    Copied(String),
    Lines(usize, usize),
}

impl LineCopy {
    fn lines_left(&self) -> usize {
        self.parts
            .iter()
            .map(|part| match part {
                CopyPart::Lines(start, end) => end - start,
                CopyPart::Copied(_) => 0,
            })
            .sum()
    }

    // After an edit that ended at old line `last` and changed the line count
    // by `delta`: the lines still to copy below it move with it.
    fn shift_after(&mut self, last: usize, delta: isize) {
        if delta == 0 {
            return;
        }
        for part in &mut self.parts {
            if let CopyPart::Lines(start, end) = part
                && *start > last
            {
                *start = start.saturating_add_signed(delta);
                *end = end.saturating_add_signed(delta);
            }
        }
    }

    // The copied pieces, in order; every line must be copied.
    fn into_parts(self) -> Vec<String> {
        self.parts
            .into_iter()
            .map(|part| match part {
                CopyPart::Copied(text) => text,
                CopyPart::Lines(..) => unreachable!("all lines were copied"),
            })
            .collect()
    }
}

// Writes `path` safely: into a new temporary file beside it, flushed to the
// disk, then moved over it, so a failure at any point leaves the old file
// whole. Returns the written file's modification time and length.
fn write_file(
    path: &Path,
    contents: impl FnOnce(&mut io::BufWriter<fs::File>) -> io::Result<()>,
) -> io::Result<SaveStamp> {
    // Written next to the file a symbolic link points at, then moved over
    // that file: moving it over the link replaced the link with a copy.
    let target = resolve_links(path);
    crate::local_history::before_save(path);
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // The new file takes the old one's place, so it gets its permissions; until
    // then only the user can read it.
    #[cfg(not(windows))]
    let replaced = replaced_file(&target)?;
    #[cfg(not(windows))]
    if replaced.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut temporary = None;
    for n in 0..100 {
        let name = format!(".lightline-{}-{n}.tmp", std::process::id());
        let candidate = parent.join(name);
        match options.open(&candidate) {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let (temp_path, file) = temporary.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Could not create temporary save file",
        )
    })?;
    // Buffered: writing each line and line ending straight to the file
    // was one system call apiece, which took seconds on large files.
    let write_result = (|| -> io::Result<()> {
        #[cfg(not(windows))]
        if let Some(replaced) = &replaced {
            keep_permissions(&file, replaced);
        }
        let mut writer = io::BufWriter::with_capacity(256 * 1024, file);
        contents(&mut writer)?;
        writer
            .into_inner()
            .map_err(|error| error.into_error())?
            .sync_all()
    })();
    let result = write_result.and_then(|_| replace_file(&temp_path, &target));
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result?;
    crate::local_history::after_save(path);
    let metadata = fs::metadata(path)?;
    Ok((metadata.modified()?, metadata.len()))
}

// A file's text as lines without their endings, the ending to use, and, when
// it mixes CRLF and LF, which lines end in CRLF.
fn split_lines(text: &str) -> (Vec<String>, &'static str, Option<Vec<bool>>) {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let mut crlf = Vec::with_capacity(lines.len());
    let last = lines.len() - 1;
    for (index, line) in lines.iter_mut().enumerate() {
        let ends_crlf = index < last && line.ends_with('\r');
        if ends_crlf {
            line.pop();
        }
        crlf.push(ends_crlf);
    }
    let with_crlf = crlf.iter().filter(|crlf| **crlf).count();
    let eol = if with_crlf * 2 > last { "\r\n" } else { "\n" };
    // Only a file with both endings keeps the list.
    let mixed = with_crlf > 0 && with_crlf < last;
    (lines, eol, mixed.then_some(crlf))
}

// Where the file at `path` really is, following symbolic links.
fn resolve_links(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..32 {
        let is_link =
            fs::symlink_metadata(&current).is_ok_and(|meta| meta.file_type().is_symlink());
        let Some(target) = is_link.then(|| fs::read_link(&current).ok()).flatten() else {
            break;
        };
        current = if target.is_absolute() {
            target
        } else {
            current.parent().unwrap_or(Path::new(".")).join(target)
        };
    }
    current
}

/// The file a save replaces, if there is one. A read-only file is refused,
/// as Windows refuses it: a rename asks only the folder.
#[cfg(not(windows))]
fn replaced_file(target: &Path) -> io::Result<Option<fs::Metadata>> {
    let metadata = match fs::metadata(target) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if metadata.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "The file is read-only",
        ));
    }
    Ok(Some(metadata))
}

/// Gives `file` the group and permissions of the file it replaces, as far as
/// the system allows. Not being allowed is no reason to fail the save: on a
/// shared or FAT drive every file can belong to someone else, whatever its
/// permissions.
#[cfg(not(windows))]
fn keep_permissions(file: &fs::File, replaced: &fs::Metadata) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Ok(new) = file.metadata() else {
        return;
    };
    let mut mode = replaced.mode() & 0o7777;
    // Before the permissions, which it can take away from.
    let same_group = new.gid() == replaced.gid()
        || std::os::unix::fs::fchown(file, None, Some(replaced.gid())).is_ok();
    if !same_group {
        // What the old group could do isn't for another one.
        mode &= !0o070;
    }
    if !same_group || new.uid() != replaced.uid() {
        // Nor does it run as someone else now.
        mode &= 0o777;
    }
    let _ = file.set_permissions(fs::Permissions::from_mode(mode));
}

/// Writes a small file of LightLine's own (settings, run configurations): the
/// file is the old one or the new one, also after a full disk or a crash. A
/// link stays a link.
pub(crate) fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = resolve_links(path);
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temporary = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        if let Ok(old) = fs::metadata(&target) {
            let _ = file.set_permissions(old.permissions());
        }
        file.sync_all()?;
        drop(file);
        // Another program (a virus scanner, the search indexer) can hold the
        // old file open for a moment; that passes, so try again shortly.
        let mut attempt = 0;
        loop {
            match replace_file(&temporary, &target) {
                Err(error)
                    if cfg!(windows)
                        && attempt < 5
                        && matches!(error.raw_os_error(), Some(5 | 32)) =>
                {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                result => break result,
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Moves `from` over `to` in one step: `to` is the old file or the new one,
/// never part of either.
#[cfg(windows)]
pub(crate) fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let wide = |p: &Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (from, to) = (wide(from), wide(to));
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// The same on Linux and macOS, where a rename replaces. Syncing the folder
/// makes the rename itself last, as MOVEFILE_WRITE_THROUGH does; a file
/// system that can't is no reason to call the save failed.
#[cfg(not(windows))]
pub(crate) fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    if let Some(folder) = to.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        let _ = fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_whole_write_replaces_the_file_and_leaves_nothing_else() {
        let folder = std::env::temp_dir().join(format!("lightline-whole-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        write_whole(&path, b"{}").unwrap();
        write_whole(&path, b"{\"a\": 1}").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"{\"a\": 1}");
        #[cfg(unix)]
        {
            let link = folder.join("link.json");
            std::os::unix::fs::symlink("settings.json", &link).unwrap();
            write_whole(&link, b"[]").unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(fs::read(&path).unwrap(), b"[]");
            fs::remove_file(&link).unwrap();
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn movement_deletion_and_undo_preserve_complete_graphemes() {
        for grapheme in ["e\u{301}", "👩‍💻", "🇵🇰", "👍🏽", "क्‍ष"] {
            let mut doc = Document::new();
            let source = format!("a{grapheme}b");
            doc.seed(&source);
            let start = Pos { line: 0, byte: 1 };
            let end = Pos {
                line: 0,
                byte: 1 + grapheme.len(),
            };
            assert_eq!(doc.next(start), end, "{grapheme}");
            assert_eq!(doc.previous(end), start, "{grapheme}");
            for (byte, _) in grapheme.char_indices().skip(1) {
                assert_eq!(
                    doc.grapheme_position(Pos {
                        line: 0,
                        byte: byte + 1
                    }),
                    start
                );
            }
            doc.replace(doc.previous(end), end, "");
            assert_eq!(doc.text(), "ab");
            doc.undo();
            assert_eq!(doc.text(), source);
            doc.replace(start, doc.next(start), "");
            assert_eq!(doc.text(), "ab");
            doc.undo();
            assert_eq!(doc.text(), source);
        }
    }
    #[test]
    fn grapheme_movement_crosses_lines_and_handles_long_ascii_lines() {
        let mut doc = Document::new();
        doc.seed(&format!("{}\n👩‍💻", "x".repeat(1_000_000)));
        let end = Pos {
            line: 0,
            byte: 1_000_000,
        };
        assert_eq!(doc.previous(end).byte, 999_999);
        assert_eq!(doc.next(end), Pos { line: 1, byte: 0 });
        assert_eq!(doc.previous(Pos { line: 1, byte: 0 }), end);
    }
    #[test]
    fn recovery_keeps_unsaved_text_and_protects_changed_originals() {
        let path =
            std::env::temp_dir().join(format!("lightline-recover-{}.txt", std::process::id()));
        fs::write(&path, "original\r\ntext").unwrap();
        let original = Document::open(path.clone()).unwrap();
        let stamp = original.recovery_stamp();
        let recovered = Document::recover(Some(&path), "unsaved\ntext", stamp);
        assert_eq!(recovered.path.as_ref(), Some(&path));
        assert!(recovered.is_dirty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original\r\ntext");
        fs::write(&path, "external change with different size").unwrap();
        let recovered = Document::recover(Some(&path), "unsaved\ntext", stamp);
        assert!(recovered.path.is_none());
        assert!(recovered.is_dirty());
        assert_eq!(recovered.text(), "unsaved\ntext");
        fs::remove_file(&path).unwrap();
        assert!(
            Document::recover(Some(&path), "unsaved", stamp)
                .path
                .is_none()
        );
        assert_eq!(
            Document::recover(None, "untitled 🦀", None).text(),
            "untitled 🦀"
        );
    }

    #[test]
    fn edit_records_utf16_ranges_for_replace_undo_and_redo() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "a🦀z");
        let start = Pos { line: 0, byte: 5 };
        let end = Pos { line: 0, byte: 6 };
        doc.replace(start, end, "é");
        let change = doc.last_change().unwrap();
        assert_eq!((change.start_utf16, change.end_utf16), (3, 4));
        assert_eq!(change.text, "é");
        let serial = change.serial;
        doc.undo();
        let undone = doc.last_change().unwrap();
        assert_eq!((undone.start_utf16, undone.end_utf16), (3, 4));
        assert_eq!(undone.text, "z");
        assert!(undone.serial > serial);
        doc.redo();
        assert_eq!(doc.last_change().unwrap().text, "é");
    }

    #[test]
    fn edits_within_a_line_keep_endings_and_utf16_columns() {
        let path =
            std::env::temp_dir().join(format!("lightline-inline-{}.txt", std::process::id()));
        std::fs::write(&path, "one\r\ntwo 🦀 two\nthree\r\nfour").unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        // ASCII before the edit: the UTF-16 column is the byte offset.
        doc.replace(Pos { line: 0, byte: 1 }, Pos { line: 0, byte: 2 }, "N");
        let change = doc.last_change().unwrap();
        assert_eq!((change.start_utf16, change.end_utf16), (1, 2));
        // After the crab (4 bytes, 2 UTF-16 units).
        let after_crab = Pos { line: 1, byte: 8 };
        assert_eq!(
            doc.replace(after_crab, after_crab, "é"),
            Pos { line: 1, byte: 10 }
        );
        let change = doc.last_change().unwrap();
        assert_eq!((change.start_utf16, change.end_utf16), (6, 6));
        // Delete within a line, and type at the end of the last one.
        doc.replace(Pos { line: 2, byte: 0 }, Pos { line: 2, byte: 2 }, "");
        doc.replace(Pos { line: 3, byte: 4 }, Pos { line: 3, byte: 4 }, "!");
        assert_eq!(doc.text(), "oNe\ntwo 🦀é two\nree\nfour!");
        doc.save(&path).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "oNe\r\ntwo 🦀é two\nree\r\nfour!"
        );
        // Undo walks back through the same in-place edits.
        for _ in 0..4 {
            doc.undo();
        }
        assert_eq!(doc.text(), "one\ntwo 🦀 two\nthree\nfour");
        let change = doc.last_change().unwrap();
        assert_eq!((change.start_utf16, change.end_utf16), (1, 2));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn multiline_edit_undo_and_redo() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "alpha\nbeta\ngamma");
        assert_eq!(
            doc.replace(Pos { line: 0, byte: 2 }, Pos { line: 1, byte: 2 }, "X\nY"),
            Pos { line: 1, byte: 1 }
        );
        assert_eq!(doc.lines, ["alX", "Yta", "gamma"]);
        assert_eq!(doc.undo(), Some((Pos { line: 1, byte: 2 }, 0)));
        assert_eq!(doc.lines, ["alpha", "beta", "gamma"]);
        assert_eq!(doc.redo(), Some((Pos { line: 1, byte: 1 }, 0)));
        assert_eq!(doc.lines, ["alX", "Yta", "gamma"]);
    }

    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lightline-doc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.txt");
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn line_endings_survive_saving_mixed_and_uniform_files() {
        for original in [
            &b"a\r\nb\nc\r\nd"[..],
            b"a\r\nb\r\n",
            b"a\nb\n",
            b"one line",
        ] {
            let path = temp_file("eol-roundtrip", original);
            let mut doc = Document::open(path.clone()).unwrap();
            doc.save(&path).unwrap();
            assert_eq!(fs::read(&path).unwrap(), original);
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn a_chosen_line_ending_makes_the_file_uniform() {
        let path = temp_file("eol-chosen", b"a\r\nb\nc\r\nd");
        let mut doc = Document::open(path.clone()).unwrap();
        assert_eq!(doc.line_ending(), None);
        assert!(doc.set_line_ending(false));
        assert_eq!(doc.line_ending(), Some(false));
        assert!(!doc.set_line_ending(false));
        doc.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\nb\nc\nd");
        assert!(doc.set_line_ending(true));
        doc.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\r\nb\r\nc\r\nd");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn edits_keep_each_lines_ending_in_a_mixed_file() {
        let path = temp_file("eol-mixed", b"a\r\nb\nc\r\nd");
        let mut doc = Document::open(path.clone()).unwrap();
        assert_eq!(doc.text(), "a\nb\nc\nd");
        // A break typed at the end of the LF line: that line keeps its LF,
        // the new one takes the file's usual ending (CRLF, 2 of 3).
        doc.replace(Pos { line: 1, byte: 1 }, Pos { line: 1, byte: 1 }, "X\nY");
        doc.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"a\r\nbX\nY\r\nc\r\nd");
        // Mid-line, the text after the break keeps the line's ending.
        doc.replace(Pos { line: 0, byte: 0 }, Pos { line: 0, byte: 0 }, "\n");
        doc.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\r\na\r\nbX\nY\r\nc\r\nd");
        // Joining lines keeps the ending of the last one joined.
        doc.replace(Pos { line: 1, byte: 1 }, Pos { line: 3, byte: 0 }, "");
        doc.save(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\r\naY\r\nc\r\nd");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn saving_through_a_symbolic_link_keeps_the_link() {
        let target = temp_file("symlink", b"old\n");
        let link = target.with_file_name("link.txt");
        // Creating links needs Developer Mode or elevation.
        if std::os::windows::fs::symlink_file(&target, &link).is_err() {
            eprintln!("skipped: can't create symbolic links here");
            return;
        }
        let mut doc = Document::open(link.clone()).unwrap();
        doc.replace(Pos::default(), Pos { line: 0, byte: 3 }, "new");
        doc.save(&link).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&target).unwrap(), b"new\n");
        // Saved again without a "changed on disk" complaint.
        doc.replace(Pos::default(), Pos { line: 0, byte: 3 }, "end");
        doc.save(&link).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"end\n");
        fs::remove_dir_all(target.parent().unwrap()).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn saving_keeps_a_files_permissions_and_refuses_a_read_only_one() {
        use std::os::unix::fs::PermissionsExt;
        for mode in [0o755, 0o600] {
            let path = temp_file(&format!("mode-{mode:o}"), b"old\n");
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let mut doc = Document::open(path.clone()).unwrap();
            doc.replace(Pos::default(), Pos { line: 0, byte: 3 }, "new");
            doc.save(&path).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"new\n");
            let saved = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(saved, mode);
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
        let path = temp_file("mode-read-only", b"old\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        doc.replace(Pos::default(), Pos { line: 0, byte: 3 }, "new");
        assert!(doc.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old\n");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn grouped_edits_undo_and_redo_together() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "foo(foo, foo)");
        doc.mark_clean();
        let at = |byte| Pos { line: 0, byte };
        // A rename, last place first so earlier places keep their offsets.
        doc.begin_group();
        for start in [9, 4, 0] {
            doc.replace(at(start), at(start + 3), "bar");
        }
        doc.end_group();
        doc.replace(at(13), at(13), ";");
        assert_eq!(doc.lines, ["bar(bar, bar);"]);

        // The edit after the group is a step of its own.
        doc.undo();
        assert!(!doc.undo_continues());
        assert_eq!(doc.lines, ["bar(bar, bar)"]);
        let mut steps = 0;
        while doc.undo().is_some() {
            steps += 1;
            if !doc.undo_continues() {
                break;
            }
        }
        assert_eq!(steps, 3);
        assert_eq!(doc.lines, ["foo(foo, foo)"]);
        assert!(!doc.is_dirty());

        let mut steps = 0;
        while doc.redo().is_some() {
            steps += 1;
            if !doc.redo_continues() {
                break;
            }
        }
        assert_eq!(steps, 3);
        assert_eq!(doc.lines, ["bar(bar, bar)"]);
        doc.redo();
        assert_eq!(doc.lines, ["bar(bar, bar);"]);
    }

    #[test]
    fn dirty_state_stays_correct_after_branching_history() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "a");
        doc.saved_revision = doc.revision;
        doc.replace(doc.end(), doc.end(), "b");
        let cursor = doc.undo().unwrap().0;
        assert!(!doc.is_dirty());
        doc.replace(cursor, cursor, "c");
        assert!(doc.is_dirty());
        assert_eq!(doc.line(0), "ac");
    }

    #[test]
    fn save_round_trip_preserves_crlf_and_bom() {
        let path = std::env::temp_dir().join(format!("lightline-test-{}.txt", std::process::id()));
        std::fs::write(&path, b"\xef\xbb\xbfhello\r\nworld").unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        doc.replace(Pos { line: 1, byte: 5 }, Pos { line: 1, byte: 5 }, "!");
        doc.save(&path).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"\xef\xbb\xbfhello\r\nworld!"
        );
        std::fs::remove_file(path).unwrap();
    }

    // A folder of its own per test, removed when the test ends.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "lightline-{name}-{}-{}",
                std::process::id(),
                next_id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // A save copy made `lines` lines at a time.
    fn sliced_copy(doc: &mut Document, path: &Path, lines: usize) -> SaveSnapshot {
        doc.start_save_copy(path);
        while !doc.continue_save_copy(lines) {}
        doc.take_save_copy().unwrap()
    }

    // The bytes a synchronous save writes.
    fn file_bytes(doc: &Document) -> Vec<u8> {
        let mut bytes = Vec::new();
        doc.write_contents(&mut bytes).unwrap();
        bytes
    }

    const SAVE_CASES: [&[u8]; 9] = [
        b"",
        b"one line",
        b"lf\nlines\n",
        b"crlf\r\nlines\r\nno final newline",
        b"\xef\xbb\xbfbom\r\nand crlf\r\n",
        b"\xef\xbb\xbf",
        b"mixed\r\nendings\nkept\r\nper line\n",
        b"\n\n\r\n",
        b"unicode \xf0\x9f\x98\x80\r\n\xc3\xa9\n",
    ];

    // A document holding `bytes` as read from a file.
    fn opened(dir: &TempDir, n: usize, bytes: &[u8]) -> (Document, PathBuf) {
        let path = dir.0.join(format!("open-{n}-{}.txt", next_id()));
        std::fs::write(&path, bytes).unwrap();
        (Document::open(path.clone()).unwrap(), path)
    }

    #[test]
    fn a_save_copied_in_slices_matches_one_copied_at_once() {
        let dir = TempDir::new("slices");
        for (n, original) in SAVE_CASES.iter().enumerate() {
            let (mut doc, path) = opened(&dir, n, original);
            for lines in [1, 2, 3, usize::MAX] {
                let snapshot = sliced_copy(&mut doc, &path, lines);
                assert_eq!(
                    snapshot.parts.concat().as_bytes(),
                    *original,
                    "case {n}, {lines}"
                );
                assert_eq!(snapshot.revision, doc.revision());
            }
            // No copy under way: nothing to take.
            assert!(doc.take_save_copy().is_none());
            assert!(doc.continue_save_copy(1));
        }
    }

    #[test]
    fn edits_during_a_save_copy_leave_the_copied_revision() {
        let dir = TempDir::new("copy-edits");
        let text = |count: usize, crlf_every: usize| {
            let mut text = String::new();
            for line in 0..count {
                text.push_str(&format!("line {line}"));
                text.push_str(if crlf_every > 0 && line % crlf_every == 0 {
                    "\r\n"
                } else {
                    "\n"
                });
            }
            text
        };
        // Uniform LF, uniform CRLF with a BOM and no final newline, mixed.
        let files = [
            text(40, 0),
            format!("\u{feff}{}", text(40, 1).trim_end()),
            text(40, 3),
        ];
        type Edit = fn(&mut Document);
        let edits: [(&str, Edit); 12] = [
            ("type above", |doc| {
                doc.replace(Pos { line: 2, byte: 0 }, Pos { line: 2, byte: 0 }, "x");
            }),
            ("type below", |doc| {
                doc.replace(Pos { line: 35, byte: 1 }, Pos { line: 35, byte: 1 }, "y");
            }),
            ("enter below", |doc| {
                doc.replace(Pos { line: 30, byte: 2 }, Pos { line: 30, byte: 2 }, "\n\n");
            }),
            ("join lines across the copied part", |doc| {
                doc.replace(Pos { line: 5, byte: 1 }, Pos { line: 25, byte: 3 }, "");
            }),
            ("paste lines above", |doc| {
                doc.replace(
                    Pos { line: 1, byte: 0 },
                    Pos { line: 1, byte: 0 },
                    "a\nb\nc\n",
                );
            }),
            ("delete to the end", |doc| {
                let end = doc.end();
                doc.replace(Pos { line: 12, byte: 0 }, end, "");
            }),
            ("delete everything", |doc| {
                let end = doc.end();
                doc.replace(Pos::default(), end, "");
            }),
            ("append after the last line", |doc| {
                let end = doc.end();
                doc.replace(end, end, "\nmore\nlines");
            }),
            ("undo and redo", |doc| {
                doc.replace(Pos { line: 33, byte: 0 }, Pos { line: 36, byte: 0 }, "z");
                doc.undo();
                doc.undo();
                doc.redo();
            }),
            ("grouped edits", |doc| {
                doc.begin_group();
                for line in (0..doc.line_count()).step_by(4) {
                    doc.replace(Pos { line, byte: 0 }, Pos { line, byte: 0 }, "\n");
                }
                doc.end_group();
            }),
            ("line endings changed", |doc| {
                let crlf = doc.line_ending() != Some(true);
                doc.set_line_ending(crlf);
                doc.replace(Pos { line: 20, byte: 0 }, Pos { line: 20, byte: 0 }, "\n");
            }),
            ("seeded", |doc| doc.seed("other\ntext")),
        ];
        for (n, original) in files.iter().enumerate() {
            for (name, edit) in edits {
                for copied_first in [0, 10, 18, 40] {
                    let (mut doc, path) = opened(&dir, n, original.as_bytes());
                    doc.replace(Pos { line: 0, byte: 0 }, Pos { line: 0, byte: 0 }, "saved ");
                    let expected = file_bytes(&doc);
                    let (expected_text, serial) = (doc.text(), doc.change_serial());
                    let revision = doc.revision();
                    doc.start_save_copy(&path);
                    doc.continue_save_copy(copied_first);
                    // A session snapshot's copy at the same time, further on.
                    doc.start_text_copy();
                    doc.continue_text_copy(copied_first + 5);
                    edit(&mut doc);
                    edit(&mut doc);
                    let after = file_bytes(&doc);
                    while !doc.continue_save_copy(7) {}
                    let snapshot = doc.take_save_copy().unwrap();
                    let (text_serial, text) = doc.take_text_copy().unwrap();
                    assert_eq!(text_serial, serial);
                    assert_eq!(text.concat(), expected_text, "{name}, text copy");
                    let at = format!("file {n}, {name}, {copied_first} lines copied first");
                    assert_eq!(
                        snapshot.parts.concat(),
                        String::from_utf8_lossy(&expected),
                        "{at}"
                    );
                    assert_eq!(snapshot.revision, revision, "{at}");
                    // The edits themselves are kept as made.
                    assert_eq!(file_bytes(&doc), after, "{at}");
                }
            }
        }
    }

    #[test]
    fn a_cancelled_save_copy_leaves_nothing_to_take() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "a\nb\nc");
        doc.start_save_copy(Path::new("unused"));
        doc.continue_save_copy(1);
        assert_eq!(doc.save_copy_lines_left(), Some(2));
        doc.cancel_save_copy();
        assert_eq!(doc.save_copy_lines_left(), None);
        assert!(doc.take_text_copy().is_none());
        assert_eq!(doc.text_copy_serial(), None);
        assert!(doc.take_save_copy().is_none());
        // Edits after it don't copy anything.
        doc.replace(Pos::default(), Pos::default(), "x");
        assert_eq!(doc.text(), "xa\nb\nc");
    }

    #[test]
    fn a_background_save_writes_the_same_bytes_as_a_synchronous_one() {
        let dir = TempDir::new("snapshot");
        let cases = SAVE_CASES;
        for (n, original) in cases.iter().enumerate() {
            let sync_path = dir.0.join(format!("sync-{n}.txt"));
            let background_path = dir.0.join(format!("background-{n}.txt"));
            std::fs::write(&sync_path, original).unwrap();
            std::fs::write(&background_path, original).unwrap();
            let mut sync = Document::open(sync_path.clone()).unwrap();
            let mut background = Document::open(background_path.clone()).unwrap();
            // Unchanged, then with a line typed in the middle.
            for edit in [false, true] {
                if edit {
                    for doc in [&mut sync, &mut background] {
                        let line = doc.line_count() / 2;
                        doc.replace(Pos { line, byte: 0 }, Pos { line, byte: 0 }, "typed\n");
                    }
                }
                sync.save(&sync_path).unwrap();
                background
                    .check_unchanged_on_disk(&background_path)
                    .unwrap();
                let snapshot = sliced_copy(&mut background, &background_path, 1);
                let stamp = snapshot.write().unwrap();
                background.finish_save(&background_path, stamp, snapshot.revision);
                let expected = std::fs::read(&sync_path).unwrap();
                if !edit {
                    assert_eq!(&expected, original, "case {n}");
                }
                assert_eq!(snapshot.len(), expected.len(), "case {n}");
                assert_eq!(
                    std::fs::read(&background_path).unwrap(),
                    expected,
                    "case {n}"
                );
                assert!(!background.is_dirty(), "case {n}");
                assert!(background.disk_matches_last_save(), "case {n}");
                assert!(!background.changed_on_disk(), "case {n}");
            }
        }
        // Nothing but the files themselves is left behind.
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), cases.len() * 2);
    }

    #[test]
    fn edits_made_during_a_background_save_stay_unsaved() {
        let dir = TempDir::new("revision");
        let path = dir.0.join("file.txt");
        std::fs::write(&path, "start").unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        doc.replace(Pos::default(), Pos::default(), "saved ");
        let snapshot = sliced_copy(&mut doc, &path, 1);
        assert_eq!(snapshot.revision, doc.revision());
        // Typed while the worker writes.
        doc.replace(doc.end(), doc.end(), " typed");
        let stamp = snapshot.write().unwrap();
        doc.finish_save(&path, stamp, snapshot.revision);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved start");
        assert!(doc.is_dirty(), "the typing isn't on disk");
        assert_eq!(doc.text(), "saved start typed");
        // The file on disk is the document's own write, not an outside change.
        assert!(!doc.changed_on_disk());
        // Undoing the typing gets back to exactly what was saved.
        doc.undo();
        assert!(!doc.is_dirty());
        // And a later save picks up from there.
        doc.redo();
        doc.save(&path).unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved start typed");
    }

    #[cfg(windows)]
    #[test]
    fn a_background_save_into_a_locked_file_fails_and_keeps_it() {
        let dir = TempDir::new("locked");
        let path = dir.0.join("file.txt");
        std::fs::write(&path, "on disk").unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        doc.replace(Pos::default(), Pos::default(), "edited ");
        let snapshot = sliced_copy(&mut doc, &path, 1);
        {
            // Opened by another program with no sharing, as an editor or a
            // virus scanner might.
            use std::os::windows::fs::OpenOptionsExt;
            let _lock = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap();
            assert!(snapshot.write().is_err());
        }
        // Not marked saved, the file untouched, no temporary file left.
        assert!(doc.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "on disk");
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
        assert!(!doc.changed_on_disk());
        // Once the other program lets go, saving works.
        doc.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited on disk");
    }

    #[test]
    fn an_outside_change_blocks_save_until_the_user_overwrites_it() {
        let path =
            std::env::temp_dir().join(format!("lightline-conflict-{}.txt", std::process::id()));
        std::fs::write(&path, "original").unwrap();
        let mut doc = Document::open(path.clone()).unwrap();
        assert!(!doc.changed_on_disk());
        doc.replace(Pos::default(), Pos::default(), "mine ");
        std::fs::write(&path, "theirs, longer than before").unwrap();
        assert!(doc.changed_on_disk());
        assert_eq!(
            doc.save(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        doc.save_over_disk_changes(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine original");
        assert!(!doc.changed_on_disk());
        std::fs::remove_file(&path).unwrap();
        assert!(doc.changed_on_disk(), "a deleted file counts as changed");
    }

    #[test]
    fn binary_files_are_rejected_from_their_first_bytes() {
        let path =
            std::env::temp_dir().join(format!("lightline-binary-{}.bin", std::process::id()));
        // Valid UTF-8 throughout, but the NUL marks it as binary.
        std::fs::write(&path, b"MZ\x00\x01 header then text").unwrap();
        let error = Document::open(path.clone()).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn word_navigation_crosses_punctuation_and_lines() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "one.two\nthree four");
        assert_eq!(
            doc.previous_word(Pos { line: 1, byte: 5 }),
            Pos { line: 1, byte: 0 }
        );
        assert_eq!(
            doc.previous_word(Pos { line: 1, byte: 0 }),
            Pos { line: 0, byte: 4 }
        );
        assert_eq!(
            doc.next_word(Pos { line: 0, byte: 0 }),
            Pos { line: 0, byte: 3 }
        );
        assert_eq!(
            doc.next_word(Pos { line: 0, byte: 7 }),
            Pos { line: 1, byte: 0 }
        );
    }

    #[test]
    fn search_wraps_and_keeps_utf8_byte_positions() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "αbc\nsecond αbc");
        assert_eq!(
            doc.find_forward(Pos { line: 0, byte: 2 }, "bc"),
            Some(Pos { line: 0, byte: 2 })
        );
        assert_eq!(doc.find_forward(doc.end(), "αbc"), Some(Pos::default()));
        assert_eq!(
            doc.find_backward(Pos::default(), "αbc"),
            Some(Pos { line: 1, byte: 7 })
        );
        assert_eq!(doc.find_forward(Pos::default(), "ABC"), None);
    }

    #[test]
    fn pattern_search_wraps_both_ways_with_match_ends() {
        use crate::text_search::{Matcher, SearchOptions};
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "id 7\nnone\nid 42");
        let digits = Matcher::new(
            r"\d+",
            SearchOptions {
                regex: true,
                ..SearchOptions::default()
            },
        )
        .unwrap();
        let at = |line, byte| Pos { line, byte };
        assert_eq!(doc.find_next(at(0, 4), &digits), Some((at(2, 3), at(2, 5))));
        assert_eq!(doc.find_next(at(2, 5), &digits), Some((at(0, 3), at(0, 4))));
        assert_eq!(
            doc.find_previous(at(2, 3), &digits),
            Some((at(0, 3), at(0, 4)))
        );
        assert_eq!(
            doc.find_previous(at(0, 3), &digits),
            Some((at(2, 3), at(2, 5)))
        );
        assert_eq!(doc.find_matches(&digits).len(), 2);
        // Bounded: two lines from line 0 don't reach line 2's match.
        assert_eq!(doc.find_next_within(at(0, 4), &digits, 2), None);
        assert_eq!(
            doc.find_next_within(at(0, 4), &digits, 3),
            Some((at(2, 3), at(2, 5)))
        );
    }

    #[test]
    fn test_code_folding_bracket_and_indentation() {
        let mut doc = Document::new();
        let code = "fn main() {\n    let x = 1;\n    let y = 2;\n}\n\ndef python_func():\n    a = 10\n    b = 20\n\nlet single = 5;\n";
        doc.replace(Pos::default(), Pos::default(), code);

        // 1. Rust function bracket block
        assert_eq!(doc.foldable_range(0), Some(3));
        assert!(doc.toggle_fold(0));
        assert!(doc.is_folded_start(0).is_some());
        assert!(doc.is_line_hidden(1));
        assert!(doc.is_line_hidden(2));
        assert!(doc.is_line_hidden(3));
        assert!(!doc.is_line_hidden(0));
        assert!(!doc.is_line_hidden(4));

        // Visual mapping: row 0 is line 0, row 1 is line 4 (lines 1..3 hidden)
        assert_eq!(doc.visual_row_to_doc_line(0, 0), Some(0));
        assert_eq!(doc.visual_row_to_doc_line(0, 1), Some(4));

        // Navigation
        assert_eq!(doc.next_visible_line(0), 4);
        assert_eq!(doc.prev_visible_line(4), 0);

        // Toggle back to unfold
        assert!(doc.toggle_fold(0));
        assert!(doc.is_folded_start(0).is_none());
        assert!(!doc.is_line_hidden(1));

        // 2. Python indentation block
        assert_eq!(doc.foldable_range(5), Some(7));

        // 3. Single line statement (no fold)
        assert_eq!(doc.foldable_range(9), None);
    }

    fn doc_with(path: &str, text: &str) -> Document {
        let mut doc = Document::new();
        doc.path = Some(PathBuf::from(path));
        doc.replace(Pos::default(), Pos::default(), text);
        doc
    }

    #[test]
    fn folding_ignores_brackets_in_strings_and_comments_and_matches_types() {
        let doc = doc_with(
            "main.js",
            "function f() {\n  const s = \"}\";\n  // } not a close\n  /* ) */ call(')');\n}\nafter();\n",
        );
        assert_eq!(doc.foldable_range(0), Some(4));

        // Rust lifetimes are not strings.
        let rust = doc_with("lib.rs", "fn get<'a>(x: &'a str) -> &'a str {\n    x\n}\n");
        assert_eq!(rust.foldable_range(0), Some(2));

        // `} else {` folds the else block, and a wrong-type closer gives up.
        let branches = doc_with("a.c", "if (a) {\n  x();\n} else {\n  y();\n}\n");
        assert_eq!(branches.foldable_range(2), Some(4));
        let broken = doc_with("a.c", "f({\n  x\n)}\n");
        assert_eq!(broken.bracket_fold_end(0), None);

        // In Python `#` starts a comment, so its bracket doesn't count.
        let python = doc_with("a.py", "x = 1  # {\ny = 2\n");
        assert_eq!(python.foldable_range(0), None);

        // Non-ASCII text inside comments and strings must not panic.
        let unicode = doc_with("a.js", "f({ /* ü ñ */ s: \"é\",\n  /* ß\n ö */ x: 1\n})\n");
        assert_eq!(unicode.foldable_range(0), Some(3));
    }

    #[test]
    fn nested_folds_count_hidden_lines_once() {
        let mut doc = doc_with("a.rs", "a {\n  b {\n    1\n  }\n}\nz\n");
        assert!(doc.toggle_fold(1));
        assert!(doc.toggle_fold(0));
        assert_eq!(doc.visible_line_count(), 3); // "a {", "z", ""
        assert_eq!(doc.visual_index(5), 1);
        assert_eq!(doc.line_at_visual_index(1), 5);
    }

    #[test]
    fn indentation_folds_only_outside_bracket_languages() {
        // JSON: an indented continuation is layout, not a block.
        let json = doc_with("a.json", "{\"a\": 1,\n\"b\": [1, 2],\n  \"c\": 3\n}\n");
        assert_eq!(json.foldable_range(1), None);
        assert_eq!(json.foldable_range(0), Some(3));
        // YAML and Python fold by indentation.
        let yaml = doc_with("a.yml", "key:\n  child: 1\n  other: 2\nnext: 3\n");
        assert_eq!(yaml.foldable_range(0), Some(2));
        let python = doc_with("a.py", "def f():\n    return 1\n");
        assert_eq!(python.foldable_range(0), Some(1));
    }

    #[test]
    fn folds_move_with_edits_above_and_drop_when_edited_inside() {
        let mut doc = doc_with("a.rs", "fn a() {\n    1\n}\nfn b() {\n    2\n}\n");
        assert!(doc.toggle_fold(3));
        // Insert two lines at the top: the fold moves down with its text.
        doc.replace(Pos::default(), Pos::default(), "// x\n// y\n");
        assert_eq!(doc.is_folded_start(5), Some(7));
        assert!(doc.is_line_hidden(6));
        // Typing on the fold's own first line keeps it.
        doc.replace(Pos { line: 5, byte: 0 }, Pos { line: 5, byte: 0 }, "pub ");
        assert_eq!(doc.is_folded_start(5), Some(7));
        // Undo the typing and the two inserted lines: the fold follows back.
        doc.undo();
        doc.undo();
        assert_eq!(doc.is_folded_start(3), Some(5));
        // An edit that reaches into the folded block drops the fold.
        doc.replace(Pos { line: 2, byte: 0 }, Pos { line: 4, byte: 0 }, "");
        assert!(!doc.has_folds());
    }

    #[test]
    fn breakpoints_follow_their_lines_through_edits() {
        let mut doc = doc_with("a.py", "a\nb\nc\nd\n");
        doc.toggle_breakpoint(2);
        // A line inserted above moves it down; undoing moves it back.
        doc.replace(Pos::default(), Pos::default(), "new\n");
        assert_eq!(doc.breakpoints().iter().copied().collect::<Vec<_>>(), [3]);
        doc.undo();
        assert_eq!(doc.breakpoints().iter().copied().collect::<Vec<_>>(), [2]);
        // Enter at the end of its line leaves it; Enter at the start moves it.
        doc.replace(Pos { line: 2, byte: 1 }, Pos { line: 2, byte: 1 }, "\n");
        assert!(doc.has_breakpoint(2));
        doc.undo();
        doc.replace(Pos { line: 2, byte: 0 }, Pos { line: 2, byte: 0 }, "\n");
        assert!(doc.has_breakpoint(3) && !doc.has_breakpoint(2));
        doc.undo();
        // Joining it onto the line above takes it along.
        doc.replace(Pos { line: 1, byte: 1 }, Pos { line: 2, byte: 0 }, "");
        assert_eq!(doc.breakpoints().iter().copied().collect::<Vec<_>>(), [1]);
        doc.undo();
        assert!(doc.has_breakpoint(1));
        // Deleting its whole line (and the ones around it) removes it.
        let mut doc = doc_with("a.py", "a\nb\nc\nd\n");
        doc.toggle_breakpoint(2);
        doc.toggle_breakpoint(3);
        doc.replace(Pos { line: 1, byte: 0 }, Pos { line: 3, byte: 0 }, "");
        assert_eq!(doc.breakpoints().iter().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(doc.line(1), "d");
    }

    #[test]
    fn offsets_map_to_positions() {
        let doc = doc_with("a.txt", "ab\n\ncd");
        assert_eq!(doc.pos_at(0), Pos { line: 0, byte: 0 });
        assert_eq!(doc.pos_at(2), Pos { line: 0, byte: 2 });
        assert_eq!(doc.pos_at(3), Pos { line: 1, byte: 0 });
        assert_eq!(doc.pos_at(4), Pos { line: 2, byte: 0 });
        assert_eq!(doc.pos_at(6), Pos { line: 2, byte: 2 });
        assert_eq!(doc.pos_at(99), doc.end());
        for offset in 0..=6 {
            assert_eq!(doc.offset_of(doc.pos_at(offset)), offset);
        }
    }

    #[test]
    fn visual_rows_skip_folded_lines() {
        let mut doc = doc_with("a.rs", "a {\n1\n2\n}\nb\nc {\n3\n}\nd\n");
        assert!(doc.toggle_fold(0));
        assert!(doc.toggle_fold(5));
        // Rows: a{ b c{ d ""
        assert_eq!(doc.visual_row_of(0, 4, 50), Some(1));
        assert_eq!(doc.visual_row_of(0, 8, 50), Some(3));
        assert_eq!(doc.visual_row_of(0, 8, 2), None);
        assert_eq!(doc.visual_row_to_doc_line(0, 2), Some(5));
        // A hidden line reports its fold's row, and scrolling to it snaps.
        assert_eq!(doc.visible_line_for(2), 0);
        assert_eq!(doc.step_visible_lines(0, 2), 5);
        assert_eq!(doc.step_visible_lines(8, -2), 4);
        assert_eq!(doc.step_visible_lines(0, -5), 0);
        // Scrollbar math: 10 lines, 3 + 2 hidden.
        assert_eq!(doc.visible_line_count(), 5);
        assert_eq!(doc.visual_index(0), 0);
        assert_eq!(doc.visual_index(4), 1);
        assert_eq!(doc.visual_index(8), 3);
        assert_eq!(doc.visual_index(2), 0);
        for row in 0..doc.visible_line_count() {
            assert_eq!(doc.visual_index(doc.line_at_visual_index(row)), row);
        }
        assert_eq!(doc.line_at_visual_index(3), 8);
        // Revealing a hidden line opens only the fold around it.
        assert!(doc.unfold_to_reveal(6));
        assert!(doc.is_folded_start(0).is_some());
        assert!(doc.is_folded_start(5).is_none());
    }
}
