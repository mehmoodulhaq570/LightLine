// Reordering tabs: drag a tab along the tab strip, or Ctrl+Shift+PageUp /
// PageDown (and View: Move Editor Left/Right) for the active one.
//
// A drag starts after the pointer moves the system drag distance from the
// press, so a click still just switches tabs. While it lasts, the tab swaps
// places with whichever tab the pointer is over, so it stays under the
// pointer. Only the tab strip is repainted, and only when the order changes.

use super::*;

/// Command Palette id of "View: Move Editor Left".
pub(super) const MOVE_EDITOR_LEFT: u8 = 76;
/// Command Palette id of "View: Move Editor Right".
pub(super) const MOVE_EDITOR_RIGHT: u8 = 77;

#[derive(Clone, Copy, Debug)]
pub(super) struct TabDrag {
    /// Where the dragged tab is now.
    index: usize,
    /// The press's x, until the pointer has moved far enough to drag.
    start_x: i32,
    moved: bool,
}

impl App {
    /// A press on tab `index` (already shown) that may become a drag.
    pub(super) fn start_tab_drag(&mut self, hwnd: HWND, index: usize, x: i32) {
        if self.tabs[index].is_placeholder() {
            return;
        }
        self.tab_drag = Some(TabDrag {
            index,
            start_x: x,
            moved: false,
        });
        unsafe { SetCapture(hwnd) };
    }

    pub(super) fn tab_drag_move(&mut self, hwnd: HWND, x: i32) {
        let Some(mut drag) = self.tab_drag else {
            return;
        };
        if !drag.moved {
            let threshold = unsafe { GetSystemMetrics(SM_CXDRAG) }.max(1);
            if (x - drag.start_x).abs() < threshold {
                return;
            }
            drag.moved = true;
        }
        let target = self.tab_index_at(hwnd, x);
        if target != drag.index && self.move_tab(hwnd, drag.index, target) {
            drag.index = target;
        }
        self.tab_drag = Some(drag);
    }

    /// The button was released or the capture lost. True if it was a drag.
    pub(super) fn end_tab_drag(&mut self) -> bool {
        let moved = self.tab_drag.take().is_some_and(|drag| drag.moved);
        if moved {
            self.save_session();
        }
        moved
    }

    /// Ctrl+Shift+PageUp / PageDown: the active tab one place left or right.
    pub(super) fn move_active_tab(&mut self, hwnd: HWND, right: bool) {
        if self.tab().is_placeholder() {
            return;
        }
        let from = self.active;
        let to = if right {
            from + 1
        } else {
            from.wrapping_sub(1)
        };
        if to < self.tabs.len() && self.move_tab(hwnd, from, to) {
            self.keep_active_tab_visible(hwnd);
            self.save_session();
        }
    }

    // The tab slot under `x`, kept to the tabs drawn.
    fn tab_index_at(&self, hwnd: HWND, x: i32) -> usize {
        let width = self.scale(TAB_WIDTH).max(1);
        let shown = self
            .visible_tab_count(hwnd)
            .min(self.tabs.len().saturating_sub(self.tab_first))
            .max(1);
        let slot = ((x - self.editor_left()).max(0) / width) as usize;
        self.tab_first + slot.min(shown - 1)
    }

    /// Moves tab `from` to `to`, keeping every pane on its document. Text,
    /// views and undo history move with the tab.
    pub(super) fn move_tab(&mut self, hwnd: HWND, from: usize, to: usize) -> bool {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        for pane in &mut self.pane_tabs {
            *pane = tab_index_after_move(*pane, from, to);
        }
        self.active = tab_index_after_move(self.active, from, to);
        // An inline suggestion names its tab by index.
        self.ghost_text = None;
        self.ghost_cancel.store(true, Ordering::Relaxed);
        self.invalidate_tab_strip(hwnd);
        true
    }

    fn invalidate_tab_strip(&self, hwnd: HWND) {
        let strip = RECT {
            left: self.editor_left(),
            top: self.chrome_top(),
            right: self.editor_right(hwnd),
            bottom: self.tab_strip_bottom(),
        };
        unsafe { InvalidateRect(hwnd, &strip, 0) };
    }
}

/// Where a tab at `index` is after the tab at `from` moved to `to`.
fn tab_index_after_move(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < to && index > from && index <= to {
        index - 1
    } else if to < from && index >= to && index < from {
        index + 1
    } else {
        index
    }
}

#[cfg(test)]
mod tests {
    use super::tab_index_after_move;

    #[test]
    fn indices_follow_their_tabs() {
        // Tabs a b c d e; b (1) moves to 3: a c d b e.
        let moved: Vec<usize> = (0..5).map(|i| tab_index_after_move(i, 1, 3)).collect();
        assert_eq!(moved, [0, 3, 1, 2, 4]);
        // d (3) moves to 0: d a b c e.
        let moved: Vec<usize> = (0..5).map(|i| tab_index_after_move(i, 3, 0)).collect();
        assert_eq!(moved, [1, 2, 3, 0, 4]);
        // Moving to the same place changes nothing.
        assert_eq!(tab_index_after_move(2, 2, 2), 2);
    }
}
