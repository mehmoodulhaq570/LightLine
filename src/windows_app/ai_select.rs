//! Selecting text in the AI Assistant's conversation: a drag, Shift+click
//! or double-click selects across questions and answers, Ctrl+A selects the
//! whole chat, and Ctrl+C copies it as plain text with its line breaks.
//! The painter records where each text went (`AiHits::texts`); answers are
//! laid out by markdown_view.rs, whose pieces of text say how they join.

use super::ai_chat::ChatEntry;
use super::markdown_view::{TextPiece, pieces_text};
use super::*;
use lightline::ai::Role;

/// A place in the conversation's text: the entry, which text in it (an
/// answer's text between its steps; a question has one), the piece of
/// text, and a UTF-16 offset in that piece. `usize::MAX` stands for the
/// end of what it counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ChatPoint {
    pub(super) entry: usize,
    pub(super) text: usize,
    pub(super) piece: usize,
    pub(super) offset: usize,
}

impl ChatPoint {
    fn text_key(self) -> (usize, usize) {
        (self.entry, self.text)
    }

    fn in_text(self) -> (usize, usize) {
        (self.piece, self.offset)
    }
}

/// Where one text of the conversation was painted: its entry, which text,
/// and the box its pieces are placed in (they're relative to its corner).
#[derive(Clone, Copy)]
pub(super) struct ChatText {
    pub(super) entry: usize,
    pub(super) text: usize,
    pub(super) rect: RECT,
}

/// How far `value` is outside `low..high`; 0 inside.
fn outside(value: i32, low: i32, high: i32) -> i32 {
    if value < low {
        low - value
    } else if value >= high {
        value - high + 1
    } else {
        0
    }
}

/// The piece nearest (x, y): on the nearest line first, then the nearest
/// along it.
pub(super) fn nearest_piece(pieces: &[TextPiece], x: i32, y: i32) -> Option<usize> {
    pieces
        .iter()
        .enumerate()
        .min_by_key(|(_, piece)| {
            (
                outside(y, piece.y, piece.y + piece.height),
                outside(x, piece.x, piece.x + piece.width),
            )
        })
        .map(|(index, _)| index)
}

/// The offset nearest `x` in a piece whose characters end at `extents`
/// (cumulative widths from its left edge), keeping surrogate pairs whole.
pub(super) fn nearest_offset(text: &[u16], extents: &[i32], x: i32) -> usize {
    let mut best = 0;
    let mut best_distance = x.abs();
    for (index, extent) in extents.iter().enumerate() {
        let distance = (extent - x).abs();
        if distance < best_distance {
            best = index + 1;
            best_distance = distance;
        }
    }
    let mut best = best.min(text.len());
    if best < text.len() && (0xdc00..=0xdfff).contains(&text[best]) {
        best -= 1;
    }
    best
}

/// The word around `at` in a piece of text: letters, digits and `_`, or
/// the single other character there.
pub(super) fn word_span(text: &[u16], at: usize) -> (usize, usize) {
    let wordy =
        |unit: u16| char::from_u32(unit as u32).is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    let at = at.min(text.len());
    let Some(&unit) = text
        .get(at)
        .or_else(|| at.checked_sub(1).and_then(|i| text.get(i)))
    else {
        return (at, at);
    };
    let at = if at == text.len() { at - 1 } else { at };
    if !wordy(unit) {
        let end = if (0xd800..=0xdbff).contains(&unit) {
            at + 2
        } else {
            at + 1
        };
        return (at, end.min(text.len()));
    }
    let mut start = at;
    while start > 0 && wordy(text[start - 1]) {
        start -= 1;
    }
    let mut end = at;
    while end < text.len() && wordy(text[end]) {
        end += 1;
    }
    (start, end)
}

impl App {
    /// The pieces of text `text` of entry `entry`, as last laid out.
    fn ai_text_pieces(&self, hdc: Dc, entry: usize, text: usize) -> Vec<TextPiece> {
        let Some(item) = self.ai.entries.get(entry) else {
            return Vec::new();
        };
        if item.role == Role::User {
            if text != 0 {
                return Vec::new();
            }
            let width = self
                .ai
                .hits
                .borrow()
                .conversation
                .map_or(0, |area| area.right - area.left);
            return self.ai_question_pieces(hdc, item, width);
        }
        item.views
            .borrow()
            .get(text)
            .map_or_else(Vec::new, |view| view.pieces(&self.ai.fonts))
    }

    /// How many texts entry `entry` has.
    fn ai_text_count(entry: &ChatEntry) -> usize {
        if entry.role == Role::User {
            1
        } else {
            entry.views.borrow().len()
        }
    }

    /// A question's lines as pieces of text, for a conversation `width`
    /// wide (as ai_question wraps it).
    pub(super) fn ai_question_pieces(
        &self,
        hdc: Dc,
        entry: &ChatEntry,
        width: i32,
    ) -> Vec<TextPiece> {
        hdc.use_font(self.ui_font);
        let line_height = self.text_height(hdc) + self.scale(4);
        let wrap = width * 85 / 100 - 2 * self.scale(11);
        self.wrap_lines(hdc, &entry.text, wrap)
            .into_iter()
            .enumerate()
            .map(|(index, (line, join))| TextPiece {
                x: 0,
                y: index as i32 * line_height,
                width: self.text_width(hdc, &line),
                height: line_height,
                font: self.ui_font,
                text: line.encode_utf16().collect(),
                join,
            })
            .collect()
    }

    /// The selection in the conversation, start first; None when nothing
    /// is selected.
    pub(super) fn ai_picked(&self) -> Option<(ChatPoint, ChatPoint)> {
        let (anchor, head) = self.ai.picked?;
        (anchor != head).then(|| (anchor.min(head), anchor.max(head)))
    }

    /// The part of the selection in text `text` of entry `entry`, as two
    /// places in its pieces (see markdown_view::pieces_text).
    pub(super) fn ai_picked_in(
        &self,
        entry: usize,
        text: usize,
    ) -> Option<((usize, usize), (usize, usize))> {
        let (start, end) = self.ai_picked()?;
        let key = (entry, text);
        if key < start.text_key() || key > end.text_key() {
            return None;
        }
        let from = if key == start.text_key() {
            start.in_text()
        } else {
            (0, 0)
        };
        let to = if key == end.text_key() {
            end.in_text()
        } else {
            (usize::MAX, usize::MAX)
        };
        Some((from, to))
    }

    /// The place in the painted text nearest (x, y).
    fn ai_point_at(&self, hwnd: Win, x: i32, y: i32) -> Option<ChatPoint> {
        let texts = self.ai.hits.borrow().texts.clone();
        let nearest = texts.iter().min_by_key(|text| {
            (
                outside(y, text.rect.top, text.rect.bottom),
                outside(x, text.rect.left, text.rect.right),
            )
        })?;
        unsafe {
            let hdc = GetDC(hwnd.0);
            let pieces = self.ai_text_pieces(GdiCanvas(hdc), nearest.entry, nearest.text);
            let (x, y) = (x - nearest.rect.left, y - nearest.rect.top);
            let point = nearest_piece(&pieces, x, y).map(|index| {
                let piece = &pieces[index];
                let mut extents = vec![0; piece.text.len()];
                let mut size = SIZE::default();
                SelectObject(hdc, piece.font);
                GetTextExtentExPointW(
                    hdc,
                    piece.text.as_ptr(),
                    piece.text.len() as i32,
                    0,
                    null_mut(),
                    extents.as_mut_ptr(),
                    &mut size,
                );
                ChatPoint {
                    entry: nearest.entry,
                    text: nearest.text,
                    piece: index,
                    offset: nearest_offset(&piece.text, &extents, x - piece.x),
                }
            });
            ReleaseDC(hwnd.0, hdc);
            point
        }
    }

    /// The mouse went down on the conversation: a drag starts there, a
    /// double-click selects the word, and Shift extends the selection.
    /// `before` is the selection the click found.
    pub(super) fn ai_chat_press(
        &mut self,
        hwnd: Win,
        (x, y): (i32, i32),
        extend: bool,
        before: Option<(ChatPoint, ChatPoint)>,
    ) {
        // Keys come to the panel: Ctrl+A and Ctrl+C act on the chat, and
        // typing goes on in the message box.
        self.focus_ai_input();
        self.ai.in_chat = true;
        let Some(at) = self.ai_point_at(hwnd, x, y) else {
            return;
        };
        let (time, last_x, last_y) = self.ai.last_click;
        let now = unsafe { GetMessageTime() };
        let near = self.scale(4);
        let double = !extend
            && (now.wrapping_sub(time) as u32) <= unsafe { GetDoubleClickTime() }
            && (x - last_x).abs() <= near
            && (y - last_y).abs() <= near;
        self.ai.last_click = if double { (0, 0, 0) } else { (now, x, y) };
        if double {
            let hdc = unsafe { GetDC(hwnd.0) };
            let pieces = self.ai_text_pieces(GdiCanvas(hdc), at.entry, at.text);
            unsafe { ReleaseDC(hwnd.0, hdc) };
            let (start, end) = pieces
                .get(at.piece)
                .map_or((at.offset, at.offset), |piece| {
                    word_span(&piece.text, at.offset)
                });
            self.ai.picked = Some((
                ChatPoint {
                    offset: start,
                    ..at
                },
                ChatPoint { offset: end, ..at },
            ));
        } else if let Some((anchor, _)) = before.filter(|_| extend) {
            self.ai.picked = Some((anchor, at));
        } else {
            self.ai.picked = Some((at, at));
            self.ai.picking = true;
            unsafe { SetCapture(hwnd.0) };
        }
    }

    /// The mouse moved while held on the conversation: the selection runs
    /// from where it went down to here.
    pub(super) fn ai_chat_drag(&mut self, hwnd: Win, x: i32, y: i32) {
        let Some((anchor, head)) = self.ai.picked else {
            return;
        };
        if let Some(at) = self.ai_point_at(hwnd, x, y)
            && at != head
        {
            self.ai.picked = Some((anchor, at));
            unsafe { InvalidateRect(hwnd.0, null(), 0) };
        }
    }

    /// Keys after a click on the conversation: Ctrl+A selects it all,
    /// Ctrl+C copies the selection, Esc clears it. Any other key leaves the
    /// conversation for the message box. Some(true) when handled here.
    pub(super) fn ai_chat_key(&mut self, hwnd: Win, key: u32, ctrl: bool) -> Option<bool> {
        if !self.ai.in_chat {
            return None;
        }
        match key {
            0x41 if ctrl => {
                let last = self.ai.entries.len().checked_sub(1)?;
                self.ai.picked = Some((
                    ChatPoint::default(),
                    ChatPoint {
                        entry: last,
                        text: usize::MAX,
                        piece: usize::MAX,
                        offset: usize::MAX,
                    },
                ));
                unsafe { InvalidateRect(hwnd.0, null(), 0) };
                Some(true)
            }
            0x43 if ctrl => {
                let text = self.ai_picked_text(hwnd);
                if !text.is_empty() {
                    self.ai_copy(hwnd, &text);
                    unsafe { InvalidateRect(hwnd.0, null(), 0) };
                }
                Some(true)
            }
            k if k == VK_CONTROL as u32 || k == VK_SHIFT as u32 || k == VK_MENU as u32 => None,
            k if k == VK_ESCAPE as u32 => {
                self.ai_clear_picked();
                unsafe { InvalidateRect(hwnd.0, null(), 0) };
                Some(true)
            }
            _ => {
                self.ai_clear_picked();
                unsafe { InvalidateRect(hwnd.0, null(), 0) };
                None
            }
        }
    }

    /// Clears the conversation's selection and gives keys back to the
    /// message box.
    pub(super) fn ai_clear_picked(&mut self) {
        self.ai.picked = None;
        self.ai.picking = false;
        self.ai.in_chat = false;
    }

    /// The selected text, plain, with a blank line between texts.
    fn ai_picked_text(&self, hwnd: Win) -> String {
        let Some((start, end)) = self.ai_picked() else {
            return String::new();
        };
        let mut copied = String::new();
        let hdc = unsafe { GetDC(hwnd.0) };
        let last = end.entry.min(self.ai.entries.len().saturating_sub(1));
        for (index, entry) in self.ai.entries.iter().enumerate() {
            if index < start.entry || index > last {
                continue;
            }
            for text in 0..Self::ai_text_count(entry) {
                let Some((from, to)) = self.ai_picked_in(index, text) else {
                    continue;
                };
                let whole = from == (0, 0) && to == (usize::MAX, usize::MAX);
                // A whole question copies as it was typed.
                let part = if whole && entry.role == Role::User {
                    entry.text.clone()
                } else {
                    pieces_text(&self.ai_text_pieces(GdiCanvas(hdc), index, text), from, to)
                };
                if part.is_empty() {
                    continue;
                }
                if !copied.is_empty() {
                    copied.push_str("\n\n");
                }
                copied.push_str(&part);
            }
        }
        unsafe { ReleaseDC(hwnd.0, hdc) };
        copied
    }

    /// Whether (x, y) is over text in the conversation, not a button on it.
    pub(super) fn ai_over_text(&self, x: i32, y: i32) -> bool {
        if self.ai.model_menu_open || self.ai.history_open {
            return false;
        }
        let inside =
            |rect: &RECT| x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
        let hits = self.ai.hits.borrow();
        hits.texts.iter().any(|text| inside(&text.rect))
            && !hits.actions.iter().any(|(rect, _)| inside(rect))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_app::markdown_view::Join;

    fn piece(x: i32, y: i32, text: &str, join: Join) -> TextPiece {
        TextPiece {
            x,
            y,
            width: 10 * text.len() as i32,
            height: 16,
            font: null_mut(),
            text: text.encode_utf16().collect(),
            join,
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn the_nearest_piece_is_on_the_nearest_line() {
        let pieces = [
            piece(0, 0, "one ", Join::Glue),
            piece(40, 0, "two", Join::Glue),
            piece(0, 20, "three", Join::Lines(1)),
        ];
        assert_eq!(nearest_piece(&pieces, 45, 5), Some(1));
        // Past the end of a line: that line's last piece.
        assert_eq!(nearest_piece(&pieces, 300, 5), Some(1));
        // Between lines, nearer the second.
        assert_eq!(nearest_piece(&pieces, 5, 19), Some(2));
        // Below everything: the last line.
        assert_eq!(nearest_piece(&pieces, 5, 500), Some(2));
        assert_eq!(nearest_piece(&[], 5, 5), None);
    }

    #[test]
    fn the_nearest_offset_keeps_surrogate_pairs_whole() {
        let text = utf16("abc");
        let extents = [10, 20, 30];
        assert_eq!(nearest_offset(&text, &extents, -4), 0);
        assert_eq!(nearest_offset(&text, &extents, 4), 0);
        assert_eq!(nearest_offset(&text, &extents, 6), 1);
        assert_eq!(nearest_offset(&text, &extents, 99), 3);
        // "a😀": the emoji is two units; its middle isn't a place.
        let text = utf16("a\u{1f600}");
        assert_eq!(nearest_offset(&text, &[10, 15, 30], 15), 1);
    }

    #[test]
    fn a_word_is_letters_or_one_other_character() {
        let text = utf16("let max_len = 5;");
        assert_eq!(word_span(&text, 5), (4, 11));
        assert_eq!(word_span(&text, 4), (4, 11));
        assert_eq!(word_span(&text, 3), (3, 4));
        // At the end: the last character's word.
        assert_eq!(word_span(&text, 16), (15, 16));
        assert_eq!(word_span(&[], 0), (0, 0));
    }

    #[test]
    fn copied_text_keeps_its_line_breaks() {
        let pieces = [
            piece(0, 0, "A long ", Join::Glue),
            piece(0, 20, "paragraph.", Join::Glue),
            piece(0, 50, "\u{2022}", Join::Lines(1)),
            piece(14, 50, "item", Join::Space),
            piece(0, 80, "fn main() {", Join::Lines(2)),
            piece(0, 96, "}", Join::Lines(2)),
            piece(0, 120, "a", Join::Lines(1)),
            piece(40, 120, "b", Join::Tab),
        ];
        let all = pieces_text(&pieces, (0, 0), (usize::MAX, usize::MAX));
        assert_eq!(
            all,
            "A long paragraph.\n\u{2022} item\n\nfn main() {\n\n}\na\tb"
        );
        // From the middle of one piece to the middle of another.
        assert_eq!(pieces_text(&pieces, (0, 2), (1, 4)), "long para");
        assert_eq!(pieces_text(&pieces, (3, 4), (4, 2)), "\n\nfn");
    }
}
