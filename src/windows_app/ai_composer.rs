//! The AI Assistant's message box as a text field: a caret that moves with
//! the arrow keys, Home and End, Up and Down across wrapped lines, and a
//! click; typing, pasting and deleting happen at the caret. Shift with a
//! move, Ctrl+A, a drag or a double-click select text, which Ctrl+C and
//! Ctrl+X copy and typing replaces.
//! The painter (render/ai_assistant.rs) wraps the text with `wrap_ranges`
//! and records the rows it drew in `AiChat::composer_rows`, which clicks
//! and Up/Down read.

use super::*;

/// How long Copy shows its tick.
const COPIED_FOR_MS: u32 = 1500;

/// One drawn row of the message box: where it is, and the bytes of the
/// text on it.
#[derive(Clone, Copy, Default)]
pub(super) struct ComposerRow {
    pub(super) rect: Rect,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// The wrapped line the caret is on: the last one starting at or before
/// it, so a caret at a wrap shows at the start of the next line.
pub(super) fn caret_line(lines: &[(usize, usize)], caret: usize) -> usize {
    lines
        .iter()
        .rposition(|(start, _)| *start <= caret)
        .unwrap_or(0)
}

/// Where the caret goes one character left of `at`.
fn previous_char(text: &str, at: usize) -> usize {
    text[..at]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index)
}

/// Where the caret goes one character right of `at`.
fn next_char(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(at, |ch| at + ch.len_utf8())
}

/// The start of the word before `at` (Ctrl+Left, Ctrl+Backspace): spaces
/// first, then the word's letters.
pub(super) fn previous_word(text: &str, at: usize) -> usize {
    let mut index = at;
    let mut seen_word = false;
    for (position, ch) in text[..at].char_indices().rev() {
        if ch.is_whitespace() {
            if seen_word {
                break;
            }
        } else {
            seen_word = true;
        }
        index = position;
    }
    index
}

/// The start of the next word after `at` (Ctrl+Right, Ctrl+Delete): past
/// the rest of this word, then the spaces after it.
pub(super) fn next_word(text: &str, at: usize) -> usize {
    let mut seen_space = false;
    for (position, ch) in text[at..].char_indices() {
        if ch.is_whitespace() {
            seen_space = true;
        } else if seen_space {
            return at + position;
        }
    }
    text.len()
}

/// The word around `at` for a double-click: letters, digits and `_` on
/// either side, or the one other character at `at`. Empty at the end.
pub(super) fn word_around(text: &str, at: usize) -> (usize, usize) {
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let Some(here) = text[at..].chars().next() else {
        return (at, at);
    };
    if !is_word(here) {
        return (at, at + here.len_utf8());
    }
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, ch)| is_word(*ch))
        .last()
        .map_or(at, |(index, _)| index);
    let end = text[at..]
        .char_indices()
        .find(|(_, ch)| !is_word(*ch))
        .map_or(text.len(), |(index, _)| at + index);
    (start, end)
}

/// The word a double-click means that landed on the gap at `at`. A click
/// counts for the nearest gap, so one on the right half of a word's last
/// letter lands after the word.
pub(super) fn word_clicked(text: &str, at: usize) -> (usize, usize) {
    let is_word = |ch: &char| ch.is_alphanumeric() || *ch == '_';
    let before = text[..at].chars().next_back().filter(is_word);
    let after = text[at..].chars().next().filter(is_word);
    match (before, after) {
        (Some(last), None) => word_around(text, at - last.len_utf8()),
        _ => word_around(text, at),
    }
}

impl App {
    /// The selected bytes of the message box, start first; None when
    /// nothing is selected.
    pub(super) fn ai_selection(&self) -> Option<(usize, usize)> {
        let length = self.ai.input.len();
        let anchor = self.ai.anchor?.min(length);
        let caret = self.ai.caret.min(length);
        (anchor != caret).then(|| (anchor.min(caret), anchor.max(caret)))
    }

    // Takes out the selected text, the caret where it was; whether there
    // was any.
    fn ai_delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.ai_selection() else {
            self.ai.anchor = None;
            return false;
        };
        self.ai.input.replace_range(start..end, "");
        self.ai.caret = start;
        self.ai_input_changed();
        true
    }

    /// Puts `text` in the message box at the caret, in place of the
    /// selection, the caret after it.
    pub(super) fn ai_insert(&mut self, text: &str) -> bool {
        let selected = self.ai_selection().map_or(0, |(start, end)| end - start);
        if self.ai.input.len() - selected + text.len() > super::ai_chat::MAX_INPUT_BYTES {
            return false;
        }
        self.ai_delete_selection();
        let caret = self.ai.caret.min(self.ai.input.len());
        self.ai.input.insert_str(caret, text);
        self.ai.caret = caret + text.len();
        self.ai_input_changed();
        true
    }

    /// Empties the message box.
    pub(super) fn ai_clear_input(&mut self) {
        self.ai.input.clear();
        self.ai.caret = 0;
        self.ai_input_changed();
    }

    // Takes out the selection if there is one, else the text between the
    // caret and `to`.
    fn ai_delete_to(&mut self, to: usize) {
        if self.ai_delete_selection() {
            return;
        }
        let caret = self.ai.caret.min(self.ai.input.len());
        let (start, end) = if to < caret { (to, caret) } else { (caret, to) };
        if start < end {
            self.ai.input.replace_range(start..end, "");
            self.ai.caret = start;
            self.ai_input_changed();
        }
    }

    /// The editing keys for the message box: Backspace, Delete, the arrows,
    /// Home and End (with Shift, they select), Ctrl+A, Ctrl+C and Ctrl+X.
    /// None for any other key.
    pub(super) fn ai_caret_key(
        &mut self,
        hwnd: Win,
        key: u32,
        ctrl: bool,
        shift: bool,
    ) -> Option<bool> {
        if ctrl && [0x41, 0x43, 0x58].contains(&key) {
            self.ai_select_copy_cut(hwnd, key);
            hwnd.invalidate();
            return Some(true);
        }
        let moves = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END]
            .iter()
            .any(|&code| code as u32 == key);
        let before = self.ai.caret.min(self.ai.input.len());
        // Left or Right with text selected goes to that end of it.
        if !shift
            && !ctrl
            && (key == VK_LEFT as u32 || key == VK_RIGHT as u32)
            && let Some((start, end)) = self.ai_selection()
        {
            self.ai.caret = if key == VK_LEFT as u32 { start } else { end };
            self.ai.anchor = None;
            hwnd.invalidate();
            return Some(true);
        }
        let text = &self.ai.input;
        let caret = before;
        match key {
            k if k == VK_BACK as u32 => {
                if text.is_empty() && !self.ai.attachments.is_empty() {
                    // Backspace in an empty box takes off the last file.
                    self.ai.attachments.pop();
                } else {
                    let to = if ctrl {
                        previous_word(text, caret)
                    } else {
                        previous_char(text, caret)
                    };
                    self.ai_delete_to(to);
                }
            }
            k if k == VK_DELETE as u32 => {
                let to = if ctrl {
                    next_word(text, caret)
                } else {
                    next_char(text, caret)
                };
                self.ai_delete_to(to);
            }
            k if k == VK_LEFT as u32 => {
                self.ai.caret = if ctrl {
                    previous_word(text, caret)
                } else {
                    previous_char(text, caret)
                };
            }
            k if k == VK_RIGHT as u32 => {
                self.ai.caret = if ctrl {
                    next_word(text, caret)
                } else {
                    next_char(text, caret)
                };
            }
            k if k == VK_HOME as u32 || k == VK_END as u32 => {
                let home = k == VK_HOME as u32;
                self.ai.caret = if ctrl {
                    if home { 0 } else { text.len() }
                } else {
                    let lines = self.ai.composer_lines.borrow();
                    match lines.get(caret_line(&lines, caret)) {
                        Some(&(start, end)) => {
                            if home {
                                start
                            } else {
                                end
                            }
                        }
                        None if home => 0,
                        None => text.len(),
                    }
                };
            }
            k if k == VK_UP as u32 || k == VK_DOWN as u32 => {
                self.ai_caret_vertical(hwnd, k == VK_UP as u32);
            }
            _ => return None,
        }
        if moves {
            // Shift keeps (or starts) the selection at where the caret was.
            self.ai.anchor = if shift {
                Some(self.ai.anchor.unwrap_or(before))
            } else {
                None
            };
        }
        hwnd.invalidate();
        Some(true)
    }

    // Ctrl+A selects all of the message box; Ctrl+C copies the selection,
    // Ctrl+X cuts it. With nothing selected, Ctrl+C and Ctrl+X do nothing.
    fn ai_select_copy_cut(&mut self, hwnd: Win, key: u32) {
        if key == 0x41 {
            self.ai.anchor = Some(0);
            self.ai.caret = self.ai.input.len();
            return;
        }
        let Some((start, end)) = self.ai_selection() else {
            return;
        };
        match hwnd.copy_text(&self.ai.input[start..end]) {
            Ok(()) if key == 0x58 => {
                self.ai_delete_selection();
            }
            Ok(()) => {}
            Err(error) => self.status = format!("Couldn't copy: {error}"),
        }
    }

    // Up or Down: the same place on the wrapped line above or below; past
    // the first or last line, the start or end of the text.
    fn ai_caret_vertical(&mut self, hwnd: Win, up: bool) {
        let lines = self.ai.composer_lines.borrow().clone();
        let caret = self.ai.caret.min(self.ai.input.len());
        let line = caret_line(&lines, caret);
        let target = if up {
            line.checked_sub(1)
        } else {
            Some(line + 1).filter(|next| *next < lines.len())
        };
        let Some(target) = target else {
            self.ai.caret = if up { 0 } else { self.ai.input.len() };
            return;
        };
        let (start, _) = lines[line];
        let x = self.ai_measure(hwnd, &self.ai.input[start..caret.max(start)]);
        let (target_start, target_end) = lines[target];
        self.ai.caret = self.ai_byte_at(hwnd, (target_start, target_end), x);
    }

    // The width of `text` in the message box's font.
    fn ai_measure(&self, hwnd: Win, text: &str) -> i32 {
        hwnd.measuring(Some(self.ui_font), |hdc| self.text_width(hdc, text))
    }

    // The place in the bytes `start..end` of the box's text nearest to `x`
    // pixels from the line's left.
    fn ai_byte_at(&self, hwnd: Win, (start, end): (usize, usize), x: i32) -> usize {
        let line = &self.ai.input[start..end];
        let mut best = (start, x.abs());
        hwnd.measuring(Some(self.ui_font), |hdc| {
            for (index, ch) in line.char_indices() {
                let after = index + ch.len_utf8();
                let distance = (self.text_width(hdc, &line[..after]) - x).abs();
                if distance < best.1 {
                    best = (start + after, distance);
                }
            }
        });
        best.0
    }

    // The place in the message box's text nearest to the point x, y: on
    // the row it's on, else the nearest row.
    fn ai_byte_at_point(&self, hwnd: Win, x: i32, y: i32) -> usize {
        let rows = self.ai.composer_rows.borrow().clone();
        let Some(last) = rows.last() else {
            return self.ai.input.len();
        };
        let row = rows.iter().find(|row| y < row.rect.bottom).unwrap_or(last);
        self.ai_byte_at(hwnd, (row.start, row.end), x - row.rect.left)
    }

    /// A click in the message box puts the caret where it landed and starts
    /// a drag selection; with Shift it selects up to there, and a
    /// double-click selects the word.
    pub(super) fn ai_click_caret(&mut self, hwnd: Win, x: i32, y: i32, extend: bool) {
        let at = self.ai_byte_at_point(hwnd, x, y);
        let (time, last_x, last_y) = self.ai.last_click;
        let now = hwnd.event_time();
        let near = self.scale(4);
        let double = !extend
            && (now.wrapping_sub(time) as u32) <= hwnd.double_click_ms()
            && (x - last_x).abs() <= near
            && (y - last_y).abs() <= near;
        // A third click starts over rather than counting as another double.
        self.ai.last_click = if double { (0, 0, 0) } else { (now, x, y) };
        if double {
            let (start, end) = word_clicked(&self.ai.input, at);
            self.ai.anchor = Some(start);
            self.ai.caret = end;
        } else if extend {
            let before = self.ai.caret.min(self.ai.input.len());
            self.ai.anchor = Some(self.ai.anchor.unwrap_or(before));
            self.ai.caret = at;
        } else {
            self.ai.anchor = Some(at);
            self.ai.caret = at;
            self.ai.selecting = true;
            hwnd.capture_mouse();
        }
        hwnd.invalidate();
    }

    /// The mouse moved while held in the message box: the selection runs
    /// from where it went down to here.
    pub(super) fn ai_drag_caret(&mut self, hwnd: Win, x: i32, y: i32) {
        let at = self.ai_byte_at_point(hwnd, x, y);
        if at != self.ai.caret {
            self.ai.caret = at;
            hwnd.invalidate();
        }
    }

    /// Copies `text`, and shows a tick on the Copy icon for a moment.
    pub(super) fn ai_copy(&mut self, hwnd: Win, text: &str) {
        match hwnd.copy_text(text) {
            Ok(()) => {
                self.status = "Copied".into();
                self.ai.copied = Some(text.to_string());
                hwnd.set_timer(Timer::AiCopied, COPIED_FOR_MS);
            }
            Err(error) => self.status = format!("Couldn't copy: {error}"),
        }
    }

    /// The tick's time is up.
    pub(super) fn ai_copied_done(&mut self, hwnd: Win) {
        hwnd.kill_timer(Timer::AiCopied);
        if self.ai.copied.take().is_some() {
            hwnd.invalidate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_skipped_like_an_editor() {
        let text = "fix  the mean() call";
        assert_eq!(previous_word(text, text.len()), 16);
        assert_eq!(previous_word(text, 9), 5);
        assert_eq!(previous_word(text, 5), 0);
        assert_eq!(previous_word(text, 0), 0);
        assert_eq!(next_word(text, 0), 5);
        assert_eq!(next_word(text, 5), 9);
        assert_eq!(next_word(text, 15), 16);
        assert_eq!(next_word(text, 16), text.len());
    }

    #[test]
    fn the_caret_moves_by_whole_characters() {
        let text = "aé😀b";
        assert_eq!(next_char(text, 1), 3);
        assert_eq!(next_char(text, 3), 7);
        assert_eq!(previous_char(text, 7), 3);
        assert_eq!(previous_char(text, 0), 0);
        assert_eq!(next_char(text, text.len()), text.len());
    }

    #[test]
    fn a_double_click_selects_the_word_under_it() {
        let text = "fix parse_line(é1) now";
        assert_eq!(word_around(text, 0), (0, 3));
        assert_eq!(word_around(text, 2), (0, 3));
        assert_eq!(word_around(text, 8), (4, 14));
        // Not a word: just that character.
        assert_eq!(word_around(text, 3), (3, 4));
        assert_eq!(word_around(text, 14), (14, 15));
        // Letters beyond ASCII count as a word.
        assert_eq!(word_around(text, 15), (15, 18));
        assert_eq!(word_around(text, text.len()), (text.len(), text.len()));
        // On the right half of a last letter.
        assert_eq!(word_clicked(text, 3), (0, 3));
        assert_eq!(word_clicked("foo i", 5), (4, 5));
        assert_eq!(word_clicked("a  b", 2), (2, 3));
        assert_eq!(word_clicked("", 0), (0, 0));
    }

    #[test]
    fn a_caret_at_a_wrap_is_on_the_next_line() {
        // "hello world" wrapped after "hello", the space dropped.
        let lines = [(0, 5), (6, 11)];
        assert_eq!(caret_line(&lines, 3), 0);
        assert_eq!(caret_line(&lines, 5), 0);
        assert_eq!(caret_line(&lines, 6), 1);
        assert_eq!(caret_line(&lines, 11), 1);
        assert_eq!(caret_line(&[], 4), 0);
    }
}
