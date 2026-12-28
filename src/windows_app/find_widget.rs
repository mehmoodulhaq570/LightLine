// The find / replace box floating at the top-right of the editor (Ctrl+F,
// Ctrl+H). Painting and clicks both use `find_layout`, so the box can't be
// drawn somewhere clicks don't follow.
//
// It used to be a "Find: ..." prompt in the status bar, which faded after a
// few seconds while typing still went into it: pressing Ctrl+F looked like
// nothing happened (#55).

use super::*;
use lightline::text_search::SearchOptions;

const WIDTH: i32 = 400;
const MIN_WIDTH: i32 = 260;
const ROW: i32 = 30;
const INSET: i32 = 6;
const ROW_GAP: i32 = 4;
const SIDE_WIDTH: i32 = 96;

/// The timer that counts a big file's matches a slice at a time. Timer
/// messages come after keyboard input, so the find box keeps up with typing
/// while the count catches up.
/// Files up to this many lines are counted at once: about 3 ms for 50,000
/// lines of code. Counting a 1M-line file took 59 ms per typed character.
const COUNT_AT_ONCE_LINES: usize = 50_000;
/// Lines counted per timer message.
const COUNT_SLICE_LINES: usize = 50_000;
/// In a big file, how many lines from the caret are searched for the first
/// match while typing; past that the count finds it.
const SEEK_AT_ONCE_LINES: usize = 50_000;

/// A count of the find box's matches still going through a big file.
pub(super) struct FindCounting {
    document: u64,
    serial: u64,
    query: String,
    options: SearchOptions,
    matcher: Matcher,
    current: Option<(Pos, Pos)>,
    // The lines to look at, ascending: those listed, then every line from
    // `then_from` on. A whole count lists none and goes on from 0.
    listed: Vec<u32>,
    then_from: usize,
    // How many of those lines have been counted.
    next_line: usize,
    counted: (usize, usize),
    // Each line with matches, and how many matches come before it.
    found: Vec<(u32, u32)>,
    // Where the find box's first match is still being looked for, and the
    // first matches (with their numbers) at or after it and before it.
    seek: Option<Pos>,
    before_seek: Option<((Pos, Pos), usize)>,
    at_seek: Option<((Pos, Pos), usize)>,
}

/// A finished count's matches, kept while the document, query and options
/// stay the same: Enter and F3 read "i of N" from it, and a query typed
/// longer only looks at the lines it lists (a line can't contain `self.l`
/// without `self.`). One at a time, an entry per line with matches.
pub(super) struct FindIndex {
    document: u64,
    serial: u64,
    query: String,
    options: SearchOptions,
    matcher: Matcher,
    // Each line with matches and how many matches come before it.
    lines: Vec<(u32, u32)>,
    total: usize,
}

impl FindIndex {
    fn is_for(&self, doc: &Document, query: &str, options: SearchOptions) -> bool {
        self.document == doc.id()
            && self.serial == doc.change_serial()
            && self.options == options
            && self.query == query
    }

    /// The 1-based number of the match that is exactly `current`, or 0.
    fn ordinal(&self, doc: &Document, current: Option<(Pos, Pos)>) -> usize {
        let Some((start, end)) = current.filter(|(start, end)| start.line == end.line) else {
            return 0;
        };
        let Ok(at) = self
            .lines
            .binary_search_by_key(&(start.line as u32), |&(line, _)| line)
        else {
            return 0;
        };
        let before = self.lines[at].1 as usize;
        self.matcher
            .matches(doc.line(start.line))
            .position(|range| range == (start.byte, end.byte))
            .map_or(0, |index| before + index + 1)
    }
}

/// True when `query` with `options` only adds plain text to the query of a
/// count of `document` at `serial`, so its matches can only be on lines that
/// count found.
fn extends(
    doc: &Document,
    document: u64,
    serial: u64,
    counted: &str,
    counted_options: SearchOptions,
    query: &str,
    options: SearchOptions,
) -> bool {
    document == doc.id()
        && serial == doc.change_serial()
        && counted_options == options
        && !options.regex
        && !options.whole_word
        && query.len() > counted.len()
        && query.starts_with(counted)
}

pub(super) struct FindLayout {
    card: Rect,
    find: Rect,
    replace: Option<Rect>,
    // Right of each field: the match count, then the Replace All hint.
    count: Rect,
    hint: Option<Rect>,
}

impl App {
    /// Opens the find box, with the replace row when `replace` is set. The
    /// query starts from the selected text when it's on one line, and shows
    /// as selected so typing replaces it.
    pub(super) fn open_find(&mut self, hwnd: Win, replace: bool) {
        if self.welcome || self.tab().is_placeholder() || self.tab().read_only() {
            return;
        }
        let selected = self
            .selection_range()
            .filter(|(start, end)| start.line == end.line)
            .map(|(start, end)| self.doc().text_range(start, end));
        match selected {
            Some(text) => self.find_query = text,
            None if !self.find_mode => self.find_query.clear(),
            None => {}
        }
        if replace && !self.replace_mode {
            self.replace_query.clear();
        }
        self.search_input = false;
        self.panel_focus = false;
        self.find_mode = true;
        self.replace_mode = replace;
        self.replace_field = 0;
        self.find_text_selected = !self.find_query.is_empty();
        self.find_origin = self
            .selection_range()
            .map_or(self.view().cursor, |(start, _)| start);
        self.update_find_count();
        hwnd.invalidate();
    }

    pub(super) fn close_find(&mut self, hwnd: Win) {
        self.find_mode = false;
        self.replace_mode = false;
        self.find_index = None;
        hwnd.invalidate();
    }

    /// Types `text` into the focused field of the find box; `None` is
    /// Backspace. Selected find text is replaced as a whole.
    pub(super) fn find_box_input(&mut self, hwnd: Win, text: Option<&str>) {
        if self.replace_mode && self.replace_field == 1 {
            match text {
                Some(text) => self.replace_query.push_str(text),
                None => {
                    self.replace_query.pop();
                }
            }
            hwnd.invalidate();
            return;
        }
        if std::mem::take(&mut self.find_text_selected) {
            self.find_query.clear();
        } else if text.is_none() {
            self.find_query.pop();
        }
        if let Some(text) = text {
            self.find_query.push_str(text);
        }
        self.find_query_changed(hwnd);
    }

    /// Deletes the last word of the focused field, or `all` of it: its caret is
    /// always at the end. Selected find text goes as a whole.
    #[cfg(target_os = "macos")]
    pub(super) fn delete_in_find_box(&mut self, hwnd: Win, all: bool) {
        let replacing = self.replace_mode && self.replace_field == 1;
        let all = all || (!replacing && std::mem::take(&mut self.find_text_selected));
        let field = if replacing {
            &mut self.replace_query
        } else {
            &mut self.find_query
        };
        let kept = if all {
            0
        } else {
            super::ai_composer::previous_word(field, field.len())
        };
        field.truncate(kept);
        if replacing {
            hwnd.invalidate();
        } else {
            self.find_query_changed(hwnd);
        }
    }

    /// After the query changes, selects its first match from where the search
    /// started, so matches show while typing.
    pub(super) fn find_query_changed(&mut self, hwnd: Win) {
        let origin = self.find_origin;
        let matcher = self.find_matcher().ok();
        // In a big file only the lines near the caret are searched now: a
        // query with no match there would read the whole file on each key.
        // The count, going through it a slice at a time, selects the first
        // match when it gets to it.
        let big = self.doc().line_count() > COUNT_AT_ONCE_LINES;
        let reach = if big { SEEK_AT_ONCE_LINES } else { usize::MAX };
        // When the count will look at only a few lines (see FindIndex), it
        // finds the first match itself, wherever it is.
        let narrowed = self
            .narrowed_lines()
            .is_some_and(|lines| lines <= COUNT_AT_ONCE_LINES);
        let found = matcher
            .as_ref()
            .filter(|_| !narrowed)
            .and_then(|matcher| self.doc().find_next_within(origin, matcher, reach));
        let seek = ((big || narrowed) && found.is_none() && matcher.is_some()).then_some(origin);
        match found {
            Some((start, end)) => {
                self.view_mut().selection_anchor = Some(start);
                self.view_mut().cursor = end;
            }
            None => {
                self.view_mut().selection_anchor = None;
                self.view_mut().cursor = origin;
            }
        }
        self.start_find_count(seek);
        self.refresh(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn update_find_count(&mut self) {
        self.start_find_count(None);
    }

    /// After Enter or F3 moved to another match: its number from the last
    /// count, without counting again, when nothing changed since.
    pub(super) fn update_find_position(&mut self) {
        let current = self.selection_range();
        let doc = &self.tabs[self.active].document;
        let known = self
            .find_index
            .as_ref()
            .filter(|index| index.is_for(doc, &self.find_query, self.find_options))
            .map(|index| (index.ordinal(doc, current), index.total));
        match known {
            Some(count) if self.find_counting.is_none() => self.find_count = count,
            _ => self.update_find_count(),
        }
    }

    // How many lines a count of the query would look at, when the last count
    // (finished or still going) lets it skip the rest. None: every line.
    fn narrowed_lines(&self) -> Option<usize> {
        let doc = self.doc();
        let (query, options) = (self.find_query.as_str(), self.find_options);
        if let Some(c) = &self.find_counting {
            return extends(
                doc, c.document, c.serial, &c.query, c.options, query, options,
            )
            .then(|| c.found.len() + c.to_visit(doc) - c.next_line);
        }
        let index = self.find_index.as_ref()?;
        extends(
            doc,
            index.document,
            index.serial,
            &index.query,
            index.options,
            query,
            options,
        )
        .then_some(index.lines.len())
    }

    // The lines a count of the query must look at, as (listed, then every
    // line from), taken from the last count when it narrows the query; else
    // every line. Ends that count.
    fn take_narrowed_lines(&mut self) -> (Vec<u32>, usize) {
        let narrowed = self.narrowed_lines().is_some();
        let counting = self.find_counting.take();
        let index = self.find_index.take();
        if !narrowed {
            return (Vec::new(), 0);
        }
        if let Some(counting) = counting {
            return counting.lines_for_longer_query();
        }
        let lines = index.map_or_else(Vec::new, |index| {
            index.lines.iter().map(|&(line, _)| line).collect()
        });
        (lines, usize::MAX)
    }

    /// Counts the find box's matches: at once in a file of up to
    /// COUNT_AT_ONCE_LINES lines, else the first slice now and the rest on
    /// Timer::FindCount. With `seek`, the first match from there (wrapping
    /// round) is selected when the count reaches it.
    fn start_find_count(&mut self, seek: Option<Pos>) {
        let matcher = match self.find_matcher() {
            Ok(matcher) => matcher,
            Err(error) => {
                self.find_error = (!self.find_query.is_empty()).then_some(error);
                self.find_count = (0, 0);
                return;
            }
        };
        self.find_error = None;
        // The selection is the current match when it is exactly one match.
        let current = self
            .selection_range()
            .filter(|(start, end)| start.line == end.line);
        let (listed, then_from) = self.take_narrowed_lines();
        let doc = &self.tabs[self.active].document;
        let mut counting = FindCounting {
            seek,
            query: self.find_query.clone(),
            options: self.find_options,
            listed,
            then_from,
            ..FindCounting::new(doc, matcher, current)
        };
        // A big count starts on the timer, after the key's own repaint.
        if counting.to_visit(doc) <= COUNT_AT_ONCE_LINES {
            counting.step(doc, COUNT_AT_ONCE_LINES);
        }
        let done = counting.done(doc);
        self.select_found(&mut counting, done);
        self.find_count = counting.counted;
        if done {
            self.find_index = Some(counting.into_index());
        } else {
            self.find_counting = Some(counting);
        }
        if done {
            self.hwnd.kill_timer(Timer::FindCount);
        } else {
            self.hwnd.set_timer(Timer::FindCount, 1);
        }
    }

    /// Timer::FindCount: counts the next slice of a big file. An edit, a
    /// switch to another file or a closed box starts it over or ends it.
    pub(super) fn find_count_timer(&mut self, hwnd: Win) {
        let Some(mut counting) = self.find_counting.take() else {
            hwnd.kill_timer(Timer::FindCount);
            return;
        };
        let doc = &self.tabs[self.active].document;
        if !self.find_mode
            || doc.id() != counting.document
            || doc.change_serial() != counting.serial
        {
            hwnd.kill_timer(Timer::FindCount);
            if self.find_mode {
                self.update_find_count();
                self.invalidate_find_count(hwnd);
            }
            return;
        }
        counting.step(doc, COUNT_SLICE_LINES);
        let done = counting.done(doc);
        if self.select_found(&mut counting, done) {
            self.refresh(hwnd);
            hwnd.invalidate();
        }
        self.find_count = counting.counted;
        if done {
            hwnd.kill_timer(Timer::FindCount);
            self.find_index = Some(counting.into_index());
        } else {
            self.find_counting = Some(counting);
        }
        self.invalidate_find_count(hwnd);
    }

    /// Selects the match a count was seeking once it's known: the first at
    /// or after the seek position, or, when the count is `done` without one,
    /// the first before it. Not if the caret has moved meanwhile. Returns
    /// whether the selection changed.
    fn select_found(&mut self, counting: &mut FindCounting, done: bool) -> bool {
        let Some(origin) = counting.seek else {
            return false;
        };
        let found = counting
            .at_seek
            .or(if done { counting.before_seek } else { None });
        let Some(((start, end), ordinal)) = found else {
            if done {
                counting.seek = None;
            }
            return false;
        };
        counting.seek = None;
        let view = self.view();
        if view.cursor != origin || view.selection_anchor.is_some() {
            return false;
        }
        self.view_mut().selection_anchor = Some(start);
        self.view_mut().cursor = end;
        counting.current = Some((start, end));
        counting.counted.0 = ordinal;
        true
    }

    /// Redraws the find box's count only.
    fn invalidate_find_count(&self, hwnd: Win) {
        if let Some(layout) = self.find_layout(hwnd) {
            hwnd.invalidate_rect(&layout.count);
        }
    }

    pub(super) fn find_layout(&self, hwnd: Win) -> Option<FindLayout> {
        if !self.find_mode || self.welcome || self.tab().is_placeholder() || self.tab().read_only()
        {
            return None;
        }
        let s = |value: i32| self.scale(value);
        let pane = self.focused_pane;
        let left = self.pane_left(hwnd, pane) + s(GUTTER);
        let right = self.pane_right(hwnd, pane) - s(20);
        // A bit over half the text area, so matches to the left of the box
        // stay visible even in a narrow pane.
        let width = ((right - left) * 11 / 20)
            .clamp(s(MIN_WIDTH), s(WIDTH))
            .min(right - left);
        if width < s(MIN_WIDTH) {
            return None;
        }
        let rows = if self.replace_mode { 2 } else { 1 };
        let top = self.editor_top();
        let card = Rect {
            left: right - width,
            top,
            right,
            bottom: top + s(INSET) * 2 + s(ROW) * rows + s(ROW_GAP) * (rows - 1),
        };
        let field_right = card.right - s(INSET) - s(SIDE_WIDTH);
        let row = |index: i32| {
            let top = card.top + s(INSET) + (s(ROW) + s(ROW_GAP)) * index;
            (
                Rect {
                    left: card.left + s(INSET),
                    top,
                    right: field_right,
                    bottom: top + s(ROW),
                },
                Rect {
                    left: field_right + s(10),
                    top,
                    right: card.right - s(INSET),
                    bottom: top + s(ROW),
                },
            )
        };
        let (find, count) = row(0);
        let (replace, hint) = if self.replace_mode {
            let (field, hint) = row(1);
            (Some(field), Some(hint))
        } else {
            (None, None)
        };
        Some(FindLayout {
            card,
            find,
            replace,
            count,
            hint,
        })
    }

    /// Focuses the field under a click on the find box. True when the click
    /// was on the box, so the editor underneath doesn't take it too.
    pub(super) fn find_click(&mut self, hwnd: Win, x: i32, y: i32) -> bool {
        let Some(layout) = self.find_layout(hwnd) else {
            return false;
        };
        if !contains(layout.card, x, y) {
            return false;
        }
        if let Some(toggle) = self.option_toggle_at(layout.find, x, y) {
            self.flip_find_option(hwnd, toggle);
            return true;
        }
        if layout.replace.is_some_and(|field| contains(field, x, y)) {
            self.replace_field = 1;
        } else if contains(layout.find, x, y) {
            self.replace_field = 0;
            self.find_text_selected = false;
        }
        self.panel_focus = false;
        self.terminal_focus = false;
        self.search_input = false;
        hwnd.invalidate();
        true
    }

    pub(super) fn paint_find_widget(&self, hdc: Dc, hwnd: Win) {
        let Some(layout) = self.find_layout(hwnd) else {
            return;
        };
        let s = |value: i32| self.scale(value);
        let card = layout.card;
        let shadow = Rect {
            left: card.left + s(4),
            top: card.top + s(5),
            right: card.right + s(4),
            bottom: card.bottom + s(5),
        };
        Self::rounded_fill(hdc, shadow, s(POPUP_ROUND), ui(3, 8, 18));
        self.panel_card(
            hdc,
            card,
            s(POPUP_ROUND),
            self.theme.edge,
            self.theme.sidebar_bg,
        );
        hdc.use_font(self.ui_font);

        self.paint_find_field(
            hdc,
            layout.find,
            &self.find_query,
            "Find",
            self.replace_field == 0,
            self.find_text_selected,
            self.option_toggles_left(layout.find),
        );
        self.paint_option_toggles(hdc, layout.find, self.find_options);
        let (current, total) = self.find_count;
        // A big file still being counted shows what's found so far.
        let counting = self.find_counting.is_some();
        let (count, color) = match (current, total) {
            _ if self.find_query.is_empty() => (String::new(), self.theme.muted),
            _ if self.find_error.is_some() => ("Invalid regex".to_string(), self.theme.pink),
            (_, 0) if counting => ("Counting...".to_string(), self.theme.muted),
            (_, 0) => ("No results".to_string(), self.theme.pink),
            (0, total) if counting => (format!("{total}+ results"), self.theme.muted),
            (current, total) if counting => (format!("{current} of {total}+"), self.theme.muted),
            (0, 1) => ("1 result".to_string(), self.theme.muted),
            (0, total) => (format!("{total} results"), self.theme.muted),
            (current, total) => (format!("{current} of {total}"), self.theme.muted),
        };
        let middle = (layout.count.top + layout.count.bottom) / 2;
        self.label_mid(hdc, &count, layout.count.left, middle, color, layout.count);

        if let (Some(field), Some(hint)) = (layout.replace, layout.hint) {
            self.paint_find_field(
                hdc,
                field,
                &self.replace_query,
                "Replace",
                self.replace_field == 1,
                false,
                field.right - self.scale(9),
            );
            let middle = (hint.top + hint.bottom) / 2;
            self.label_mid(
                hdc,
                &shown_keys("Alt+Enter: all"),
                hint.left,
                middle,
                self.theme.muted,
                hint,
            );
        }
    }

    // One input: its text (the end of it, when too long to fit) or a
    // placeholder, and a caret when it has the focus. The text stops at
    // `text_right`, leaving room for buttons inside the field.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_find_field(
        &self,
        hdc: Dc,
        rect: Rect,
        text: &str,
        placeholder: &str,
        focused: bool,
        selected: bool,
        text_right: i32,
    ) {
        let s = |value: i32| self.scale(value);
        let edge = if focused {
            self.theme.sky
        } else {
            self.theme.edge
        };
        self.panel_card(hdc, rect, s(6), edge, self.theme.editor_bg);
        let inner = Rect {
            left: rect.left + s(9),
            top: rect.top,
            right: text_right,
            bottom: rect.bottom,
        };
        let middle = (rect.top + rect.bottom) / 2;
        let shown = fitting_tail(text, (inner.right - inner.left - s(3)).max(0), |part| {
            self.text_width(hdc, part)
        });
        if selected && !shown.is_empty() {
            let half = self.text_height(hdc) / 2 + s(1);
            Self::fill(
                hdc,
                Rect {
                    left: inner.left - s(1),
                    top: middle - half,
                    right: inner.left + self.text_width(hdc, shown) + s(1),
                    bottom: middle + half,
                },
                self.theme.select_bg,
            );
        }
        if shown.is_empty() {
            // After the caret, so the caret doesn't cover its first letter.
            let left = inner.left + if focused { s(5) } else { 0 };
            self.label_mid(hdc, placeholder, left, middle, self.theme.muted, inner);
        } else {
            self.label_mid(hdc, shown, inner.left, middle, self.theme.text, inner);
        }
        if focused {
            let x = inner.left + self.text_width(hdc, shown);
            let half = self.text_height(hdc) / 2;
            self.fill_caret(
                hdc,
                Rect {
                    left: x,
                    top: middle - half,
                    right: x + s(2).max(1),
                    bottom: middle + half,
                },
                self.theme.text,
            );
        }
    }
}

fn contains(rect: Rect, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

impl FindCounting {
    fn new(document: &Document, matcher: Matcher, current: Option<(Pos, Pos)>) -> Self {
        Self {
            document: document.id(),
            serial: document.change_serial(),
            query: String::new(),
            options: SearchOptions::default(),
            matcher,
            current,
            listed: Vec::new(),
            then_from: 0,
            next_line: 0,
            counted: (0, 0),
            found: Vec::new(),
            seek: None,
            before_seek: None,
            at_seek: None,
        }
    }

    /// How many lines the whole count looks at.
    fn to_visit(&self, doc: &Document) -> usize {
        self.listed.len() + doc.line_count().saturating_sub(self.then_from)
    }

    fn done(&self, doc: &Document) -> bool {
        self.next_line >= self.to_visit(doc)
    }

    /// Counts up to `lines` more lines of `doc`.
    fn step(&mut self, doc: &Document, lines: usize) {
        let end = (self.next_line + lines).min(self.to_visit(doc));
        for at in self.next_line..end {
            let line = match self.listed.get(at) {
                Some(&line) => line as usize,
                None => self.then_from + (at - self.listed.len()),
            };
            let before = self.counted.1;
            self.tally(line, doc.line(line));
            if self.counted.1 > before {
                self.found.push((line as u32, before as u32));
            }
        }
        self.next_line = end;
    }

    /// The lines a longer query's count must look at, as (listed, then every
    /// line from): those this count found matches on, then those it hasn't
    /// got to yet.
    fn lines_for_longer_query(self) -> (Vec<u32>, usize) {
        let mut listed: Vec<u32> = self.found.iter().map(|&(line, _)| line).collect();
        let then_from = if self.next_line < self.listed.len() {
            listed.extend_from_slice(&self.listed[self.next_line..]);
            self.then_from
        } else {
            self.then_from
                .saturating_add(self.next_line - self.listed.len())
        };
        (listed, then_from)
    }

    fn into_index(self) -> FindIndex {
        FindIndex {
            document: self.document,
            serial: self.serial,
            query: self.query,
            options: self.options,
            matcher: self.matcher,
            lines: self.found,
            total: self.counted.1,
        }
    }

    /// Counts line `line`'s matches: `counted` is (current, total), where
    /// current is the 1-based number of the match that is exactly the range
    /// `current`, or 0 when none is.
    fn tally(&mut self, line: usize, text: &str) {
        for (start, end) in self.matcher.matches(text) {
            self.counted.1 += 1;
            let range = (Pos { line, byte: start }, Pos { line, byte: end });
            if self.current == Some(range) {
                self.counted.0 = self.counted.1;
            }
            if let Some(origin) = self.seek
                && self.at_seek.is_none()
            {
                if range.0 >= origin {
                    self.at_seek = Some((range, self.counted.1));
                } else if self.before_seek.is_none()
                    && (line < origin.line || range.1.byte <= origin.byte)
                {
                    // Wrapped round, as find_next does: on the seek line
                    // only what ends before it.
                    self.before_seek = Some((range, self.counted.1));
                }
            }
        }
    }
}

#[cfg(test)]
fn count_matches<'a>(
    lines: impl Iterator<Item = &'a str>,
    matcher: &Matcher,
    current: Option<(Pos, Pos)>,
) -> (usize, usize) {
    let mut counting = FindCounting::new(&Document::new(), matcher.clone(), current);
    for (line, text) in lines.enumerate() {
        counting.tally(line, text);
    }
    counting.counted
}

// The longest end of `text` no wider than `width`, so the part being typed
// stays in view.
fn fitting_tail(text: &str, width: i32, measure: impl Fn(&str) -> i32) -> &str {
    let mut start = 0;
    while start < text.len() && measure(&text[start..]) > width {
        start += 1;
        while !text.is_char_boundary(start) {
            start += 1;
        }
    }
    &text[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_matches_finds_the_current_match() {
        let lines = ["foo bar foo", "", "foofoo"];
        let plain = |q| Matcher::new(q, Default::default()).unwrap();
        let at = |line, byte| {
            Some((
                Pos { line, byte },
                Pos {
                    line,
                    byte: byte + 3,
                },
            ))
        };
        let foo = plain("foo");
        assert_eq!(count_matches(lines.into_iter(), &foo, None), (0, 4));
        assert_eq!(count_matches(lines.into_iter(), &foo, at(0, 8)), (2, 4));
        assert_eq!(count_matches(lines.into_iter(), &foo, at(2, 3)), (4, 4));
        assert_eq!(count_matches(lines.into_iter(), &foo, at(0, 1)), (0, 4));
        assert_eq!(
            count_matches(lines.into_iter(), &plain("baz"), None),
            (0, 0)
        );
        // A pattern's matches differ in length.
        let words = Matcher::new(
            r"f\w+",
            lightline::text_search::SearchOptions {
                regex: true,
                ..Default::default()
            },
        )
        .unwrap();
        let range = Some((Pos { line: 2, byte: 0 }, Pos { line: 2, byte: 6 }));
        assert_eq!(count_matches(lines.into_iter(), &words, range), (3, 3));
    }

    #[test]
    fn a_count_in_slices_matches_one_pass() {
        let text: String = (0..1_000)
            .map(|i| format!("let x{i} = foo(); // foo\n"))
            .collect();
        let mut doc = Document::new();
        doc.seed(&text);
        let matcher = Matcher::new("foo", Default::default()).unwrap();
        let line = doc.line(700);
        let byte = line.find("foo").unwrap();
        let current = Some((
            Pos { line: 700, byte },
            Pos {
                line: 700,
                byte: byte + 3,
            },
        ));
        let lines: Vec<&str> = (0..doc.line_count()).map(|line| doc.line(line)).collect();
        let whole = count_matches(lines.into_iter(), &matcher, current);
        let mut counting = FindCounting::new(&doc, matcher.clone(), current);
        while !counting.done(&doc) {
            counting.step(&doc, 37);
        }
        assert_eq!(counting.counted, whole);
        assert_eq!(whole, (1_401, 2_000));

        // Seeking from line 500 finds that line's first match, number 1,001.
        let seek = Pos { line: 500, byte: 0 };
        let mut counting = FindCounting {
            seek: Some(seek),
            ..FindCounting::new(&doc, matcher.clone(), None)
        };
        counting.step(&doc, 1_000_000);
        let (range, number) = counting.at_seek.unwrap();
        assert_eq!(range.0.line, 500);
        assert_eq!(number, 1_001);
        // From past the last match it wraps round to the first.
        let mut counting = FindCounting {
            seek: Some(Pos {
                line: 999,
                byte: 30,
            }),
            ..FindCounting::new(&doc, matcher, None)
        };
        counting.step(&doc, 1_000_000);
        assert!(counting.at_seek.is_none());
        let (range, number) = counting.before_seek.unwrap();
        assert_eq!((range.0.line, number), (0, 1));
    }

    fn options() -> SearchOptions {
        SearchOptions {
            match_case: false,
            ..Default::default()
        }
    }

    // A count of `query` over `lines` (listed, then every line from), as
    // start_find_count starts it.
    fn counting_for(doc: &Document, query: &str, lines: (Vec<u32>, usize)) -> FindCounting {
        FindCounting {
            query: query.into(),
            options: options(),
            listed: lines.0,
            then_from: lines.1,
            ..FindCounting::new(doc, Matcher::new(query, options()).unwrap(), None)
        }
    }

    fn finish(doc: &Document, mut counting: FindCounting) -> FindIndex {
        while !counting.done(doc) {
            counting.step(doc, 7);
        }
        counting.into_index()
    }

    fn index_lines(index: &FindIndex) -> (Vec<u32>, usize) {
        (
            index.lines.iter().map(|&(line, _)| line).collect(),
            usize::MAX,
        )
    }

    fn lsp_doc() -> Document {
        let text: String = (0..300)
            .map(|i| match i % 3 {
                0 => format!("self.lsp_{i}(); Self.LSP\n"),
                1 => format!("self.other_{i}();\n"),
                _ => format!("nothing here {i}\n"),
            })
            .collect();
        let mut doc = Document::new();
        doc.seed(&text);
        doc
    }

    #[test]
    fn a_longer_query_counts_only_the_lines_listed() {
        let mut doc = lsp_doc();
        let short = finish(&doc, counting_for(&doc, "self.", (Vec::new(), 0)));
        assert_eq!((short.lines.len(), short.total), (200, 300));
        let extends_short = |doc: &Document, query: &str, options: SearchOptions| {
            extends(
                doc,
                short.document,
                short.serial,
                &short.query,
                short.options,
                query,
                options,
            )
        };
        assert!(extends_short(&doc, "self.l", options()));
        assert!(!extends_short(&doc, "self", options()));
        assert!(!extends_short(&doc, "sel.l", options()));
        let word = SearchOptions {
            whole_word: true,
            ..options()
        };
        assert!(!extends_short(&doc, "self.l", word));
        // Narrowed, the count agrees with one over every line.
        let narrowed = finish(&doc, counting_for(&doc, "self.lsp", index_lines(&short)));
        let whole = finish(&doc, counting_for(&doc, "self.lsp", (Vec::new(), 0)));
        assert_eq!(narrowed.lines, whole.lines);
        assert_eq!((narrowed.total, narrowed.lines.len()), (200, 100));
        // An edit makes the index stale.
        doc.replace(Pos::default(), Pos::default(), "x");
        assert!(!extends_short(&doc, "self.l", options()));
        assert!(!whole.is_for(&doc, "self.lsp", options()));
    }

    #[test]
    fn a_longer_query_narrows_an_unfinished_count_too() {
        let doc = lsp_doc();
        let whole = finish(&doc, counting_for(&doc, "self.lsp", (Vec::new(), 0)));
        // Stopped part way, at a whole count and at a narrowed one.
        for (first, stop) in [((Vec::new(), 0), 125), (index_lines(&whole), 40)] {
            let mut short = counting_for(&doc, "self.", first);
            short.step(&doc, stop);
            assert!(!short.done(&doc));
            let lines = short.lines_for_longer_query();
            let narrowed = finish(&doc, counting_for(&doc, "self.lsp", lines));
            assert_eq!(narrowed.lines, whole.lines);
            assert_eq!(narrowed.total, whole.total);
        }
    }

    #[test]
    fn the_index_numbers_a_match_without_counting() {
        let mut doc = Document::new();
        doc.seed("foo foo\nbar\nxfoo foo foo\n");
        let index = finish(&doc, counting_for(&doc, "foo", (Vec::new(), 0)));
        let at = |line, byte| {
            Some((
                Pos { line, byte },
                Pos {
                    line,
                    byte: byte + 3,
                },
            ))
        };
        assert_eq!(index.total, 5);
        assert_eq!(index.ordinal(&doc, at(0, 0)), 1);
        assert_eq!(index.ordinal(&doc, at(0, 4)), 2);
        assert_eq!(index.ordinal(&doc, at(2, 1)), 3);
        assert_eq!(index.ordinal(&doc, at(2, 9)), 5);
        // Not exactly a match: no number.
        assert_eq!(index.ordinal(&doc, at(2, 0)), 0);
        assert_eq!(index.ordinal(&doc, at(1, 0)), 0);
        assert_eq!(index.ordinal(&doc, None), 0);
    }

    #[test]
    fn fitting_tail_keeps_the_end_and_char_boundaries() {
        // One unit per byte, so the width is a byte budget.
        let measure = |part: &str| part.len() as i32;
        assert_eq!(fitting_tail("hello", 10, measure), "hello");
        assert_eq!(fitting_tail("hello", 3, measure), "llo");
        assert_eq!(fitting_tail("héllo", 4, measure), "llo");
        assert_eq!(fitting_tail("hello", 0, measure), "");
    }
}
