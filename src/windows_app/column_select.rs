// Column (box) selection: Shift+Alt+drag, a drag with the middle button, or
// Ctrl+Shift+Alt with the arrows or Page Up/Down. Every screen row the box
// crosses gets a caret (multi_cursor.rs) selecting the part of the row
// between the box's left and right edges; a row that ends before the left
// edge gets a caret at its end. The edges are pixels from where the text
// starts, so tabs and wide characters line up as they're drawn, and with word
// wrap on the box follows screen rows. With Column Selection Mode on, a plain
// drag and Shift+arrows select a column too.
//
// Speed: a drag only does work when the pointer reaches another row or
// column, and then redraws the rows that entered or left the box, on the
// code area's fast paint path.

use super::app::Caret;
use super::*;

/// The most rows a box takes. Each is a caret, and each caret an edit at every
/// keystroke, so typing time stays bounded.
pub(super) const COLUMN_LIMIT: usize = 10_000;
/// Command Palette id of Selection: Column Selection Mode.
pub(super) const TOGGLE_COLUMN_MODE: u8 = 78;

/// A corner of the box: a screen row (a document line and its wrapped row)
/// and a distance in pixels from the left edge of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Corner {
    line: usize,
    row: usize,
    x: i32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ColumnBox {
    tab: usize,
    pane: usize,
    anchor: Corner,
    head: Corner,
    // The main caret and the text's change serial when the box was made. If
    // either has changed, the carets were moved or edited some other way and
    // the keyboard starts a new box.
    cursor: Pos,
    serial: u64,
    // The lines it covered, to redraw when it changes.
    lines: (usize, usize),
}

/// Ctrl+Shift+Alt+key, or Shift+key in Column Selection Mode: the keys
/// that grow or shrink the box.
fn is_box_key(key: u32) -> bool {
    [VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_PRIOR, VK_NEXT]
        .iter()
        .any(|k| *k as u32 == key)
}

/// `x` on the nearest column boundary, so a drag does nothing until the
/// pointer reaches another column.
fn snap(x: i32, column: i32) -> i32 {
    let column = column.max(1);
    ((x.max(0) + column / 2) / column) * column
}

impl App {
    /// The left edge of `pane`'s text in window pixels, before a wrapped
    /// row's indent.
    fn column_text_left(&self, hwnd: Win, pane: usize) -> i32 {
        self.pane_left(hwnd, pane) + self.scale(GUTTER + PAD) - self.scroll_x(pane)
    }

    fn corner_at(&self, hwnd: Win, pane: usize, x: i32, y: i32) -> Corner {
        let (line, row) = self.row_at_y(hwnd, pane, y);
        Corner {
            line,
            row,
            x: snap(x - self.column_text_left(hwnd, pane), self.char_width),
        }
    }

    /// Where the main caret is, as a corner.
    fn corner_at_cursor(&self, hwnd: Win, pane: usize) -> Corner {
        let doc = &self.tabs[self.tab_for_pane(pane)].document;
        let cursor = doc.clamp(self.view_for_pane(pane).cursor);
        let line = doc.visible_line_for(cursor.line);
        let byte = if line == cursor.line { cursor.byte } else { 0 };
        let layout = self.line_rows(hwnd, pane, line);
        let row = layout.row_of(byte);
        let x = unsafe {
            let hdc = GetDC(hwnd.0);
            let old = GdiCanvas(hdc).swap_font(self.font);
            let width = self.text_width(GdiCanvas(hdc), &doc.line(line)[layout.start(row)..byte]);
            GdiCanvas(hdc).use_font(old);
            ReleaseDC(hwnd.0, hdc);
            width
        };
        Corner {
            line,
            row,
            x: layout.indent(row, self.char_width) + x,
        }
    }

    /// The box the carets still come from, if nothing else changed them.
    fn live_box(&self) -> Option<ColumnBox> {
        let column_box = self.column_box?;
        (column_box.pane == self.focused_pane
            && column_box.tab == self.tab_for_pane(column_box.pane)
            && self.view().cursor == column_box.cursor
            && self.doc().change_serial() == column_box.serial)
            .then_some(column_box)
    }

    /// The carets for the box from `anchor` to `head` in `pane` (the focused
    /// one), the main caret on the head's row.
    fn select_box(&mut self, hwnd: Win, pane: usize, anchor: Corner, head: Corner) {
        let tab = self.tab_for_pane(pane);
        // The screen rows from the anchor's to the head's, over folds.
        let step = if (head.line, head.row) >= (anchor.line, anchor.row) {
            1
        } else {
            -1
        };
        let mut at = (anchor.line, anchor.row);
        let mut rows = vec![at];
        let mut capped = false;
        while at != (head.line, head.row) {
            if rows.len() == COLUMN_LIMIT {
                capped = true;
                break;
            }
            let next = self.step_rows(hwnd, pane, at, step);
            if next == at {
                break;
            }
            at = next;
            rows.push(at);
        }
        let head = Corner {
            line: at.0,
            row: at.1,
            x: head.x,
        };
        let doc = &self.tabs[tab].document;
        let carets: Vec<Caret> = unsafe {
            let hdc = GetDC(hwnd.0);
            let old = GdiCanvas(hdc).swap_font(self.font);
            let carets = rows
                .iter()
                .map(|&(line, row)| {
                    let layout = self.line_rows(hwnd, pane, line);
                    let text = doc.line(line);
                    let range = (layout.start(row), layout.end(row, text.len()));
                    let indent = layout.indent(row, self.char_width);
                    let last = layout.is_last(row);
                    let at = |x: i32| {
                        doc.grapheme_position(Pos {
                            line,
                            byte: self.nearest_byte(GdiCanvas(hdc), text, range, last, x - indent),
                        })
                    };
                    let (from, to) = (at(anchor.x), at(head.x));
                    Caret {
                        cursor: to,
                        anchor: (from != to).then_some(from),
                    }
                })
                .collect();
            GdiCanvas(hdc).use_font(old);
            ReleaseDC(hwnd.0, hdc);
            carets
        };
        let first = rows.iter().map(|row| row.0).min().unwrap_or(anchor.line);
        let last = rows.iter().map(|row| row.0).max().unwrap_or(anchor.line);
        // What to redraw: the old box or the carets it replaces, and the new.
        let mut lines = vec![(first, last)];
        if let Some(old) = self
            .column_box
            .filter(|old| old.tab == tab && old.pane == pane)
        {
            lines.push(old.lines);
        }
        if let (Some(low), Some(high)) = (
            self.view()
                .extra
                .iter()
                .map(|caret| caret.cursor.line)
                .min(),
            self.view()
                .extra
                .iter()
                .map(|caret| caret.cursor.line)
                .max(),
        ) {
            lines.push((low, high));
        }
        let before = self.caret_frame(hwnd);
        let stays = self.keystroke_stays_in_editor();
        let main = carets.len() - 1;
        self.set_carets(carets, main);
        self.column_box = Some(ColumnBox {
            tab,
            pane,
            anchor,
            head,
            cursor: self.view().cursor,
            serial: self.doc().change_serial(),
            lines: (first, last),
        });
        if capped {
            // COLUMN_LIMIT.
            self.status = "Column selection stops at 10,000 lines".into();
        }
        self.caret_on = true;
        if stays {
            self.repaint_only(hwnd, &[], |app| app.refresh(hwnd));
            let mut areas = self.caret_changes(hwnd, &before);
            areas.extend(self.rows_showing(hwnd, pane, &lines));
            for area in areas {
                unsafe { InvalidateRect(hwnd.0, &area, 0) };
            }
        } else {
            self.refresh(hwnd);
        }
    }

    /// A press that starts a column selection at `x`, `y` in the focused
    /// pane: Shift+Alt, the middle button, or any press in Column Selection
    /// Mode. With `extend` (Shift in that mode) the box grows from the one
    /// there is, or from the caret.
    pub(super) fn start_column_drag(&mut self, hwnd: Win, x: i32, y: i32, extend: bool) {
        let pane = self.focused_pane;
        let corner = self.corner_at(hwnd, pane, x, y);
        let anchor = if extend {
            self.live_box()
                .map_or_else(|| self.corner_at_cursor(hwnd, pane), |live| live.anchor)
        } else {
            corner
        };
        self.panel_focus = false;
        self.terminal_focus = false;
        self.search_input = false;
        self.find_mode = false;
        self.replace_mode = false;
        self.column_dragging = true;
        unsafe {
            take_keyboard(hwnd);
            SetCapture(hwnd.0);
        }
        self.select_box(hwnd, pane, anchor, corner);
    }

    /// A mouse move while a column drag is held.
    pub(super) fn column_drag(&mut self, hwnd: Win, x: i32, y: i32) {
        let Some(live) = self.column_box else {
            return;
        };
        let head = self.corner_at(hwnd, live.pane, x, y);
        if (head.line, head.row, head.x) != (live.head.line, live.head.row, live.head.x) {
            self.select_box(hwnd, live.pane, live.anchor, head);
        }
    }

    /// The middle button pressed: a column drag when it's on an editor's
    /// text and nothing is open over it.
    pub(super) fn middle_press(&mut self, hwnd: Win, x: i32, y: i32) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        let bottom = rect.bottom - self.scale(STATUS) - self.terminal_panel();
        if self.welcome
            || self.quick_open
            || self.menu_bar.is_some()
            || self.editor_context.is_some()
            || self.run_choice.is_some()
            || self.run_config_panel.is_some()
            || self.ai_provider.is_some()
            || x < self.editor_left()
            || x >= self.editor_right(hwnd)
            || y < self.editor_top()
            || y >= bottom
        {
            return;
        }
        let pane = usize::from(self.split_visible && x >= self.pane_divider(hwnd));
        if x < self.pane_left(hwnd, pane) + self.scale(GUTTER)
            || self.scrollbar_at(hwnd, x, y).is_some()
            || self.minimap_at(hwnd, x, y).is_some()
        {
            return;
        }
        let tab = &self.tabs[self.tab_for_pane(pane)];
        if tab.read_only() || tab.is_placeholder() || tab.image.is_some() || tab.markdown.is_some()
        {
            return;
        }
        self.focus_pane(hwnd, pane);
        self.start_column_drag(hwnd, x, y, false);
    }

    /// Ctrl+Shift+Alt with an arrow or Page Up/Down, or Shift with one in
    /// Column Selection Mode: grows or shrinks the box by a row, a column or
    /// a page. True when handled.
    pub(super) fn column_key(
        &mut self,
        hwnd: Win,
        key: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> bool {
        let chord = ctrl && shift && alt;
        let mode = self.column_mode && shift && !ctrl && !alt;
        if !(chord || mode)
            || !is_box_key(key)
            || self.tab().read_only()
            || self.tab().is_placeholder()
        {
            return false;
        }
        let pane = self.focused_pane;
        let live = self.live_box();
        let anchor = live.map_or_else(|| self.corner_at_cursor(hwnd, pane), |live| live.anchor);
        let mut head = live.map_or(anchor, |live| live.head);
        let column = self.char_width.max(1);
        let rows = match key {
            k if k == VK_LEFT as u32 => {
                head.x = (head.x - column).max(0);
                0
            }
            k if k == VK_RIGHT as u32 => {
                head.x += column;
                0
            }
            k if k == VK_UP as u32 => -1,
            k if k == VK_DOWN as u32 => 1,
            k if k == VK_PRIOR as u32 => -(self.visible_lines(hwnd) as isize),
            _ => self.visible_lines(hwnd) as isize,
        };
        if rows != 0 {
            (head.line, head.row) = self.step_rows(hwnd, pane, (head.line, head.row), rows);
        }
        self.select_box(hwnd, pane, anchor, head);
        true
    }

    /// Selection: Column Selection Mode, on or off. It lasts until LightLine
    /// closes.
    pub(super) fn toggle_column_mode(&mut self, hwnd: Win) {
        self.column_mode = !self.column_mode;
        self.status = if self.column_mode {
            "Column selection mode is on: dragging or Shift+arrows select a column".into()
        } else {
            "Column selection mode is off".into()
        };
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_to_the_nearest_column() {
        assert_eq!(snap(0, 8), 0);
        assert_eq!(snap(3, 8), 0);
        assert_eq!(snap(4, 8), 8);
        assert_eq!(snap(13, 8), 16);
        assert_eq!(snap(-5, 8), 0);
        // A zero width doesn't divide by zero.
        assert_eq!(snap(7, 0), 7);
    }

    #[test]
    fn box_keys_are_arrows_and_pages() {
        for key in [VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_PRIOR, VK_NEXT] {
            assert!(is_box_key(key as u32));
        }
        assert!(!is_box_key(VK_HOME as u32));
        assert!(!is_box_key(0x41));
    }
}
