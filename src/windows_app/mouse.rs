//! The mouse: what a press, a move, a release and the wheel do, whichever
//! system reports them. Points are in the window, in pixels.

use super::*;

impl App {
    pub(super) fn left_press(&mut self, hwnd: Win, point: Point) {
        // Alt held for Alt+Click or Shift+Alt+drag isn't a tap on Alt.
        self.menu_alt_interrupted();
        self.cancel_pending_chord(hwnd);
        let shift = self.modifiers.shift;
        self.mouse_click(hwnd, point.x, point.y, shift);
    }

    pub(super) fn middle_release(&mut self, hwnd: Win) {
        if std::mem::take(&mut self.column_dragging) {
            hwnd.release_mouse();
        }
    }

    /// The mouse moved, with the left or middle button held or neither.
    pub(super) fn mouse_moved(&mut self, hwnd: Win, point: Point, left: bool, middle: bool) {
        // A column drag may be with the middle button.
        if self.column_dragging && (left || middle) {
            self.mouse_drag(hwnd, point.x, point.y);
            return;
        }
        if (self.dragging
            || self.scrollbar_grab.is_some()
            || self.minimap_grab.is_some()
            || self.problem_scrollbar_grab.is_some()
            || self.divider_dragging
            || self.tab_drag.is_some()
            || self.sidebar_dragging
            || self.ai_dragging
            || self.ai.selecting
            || self.ai.picking
            || self.terminal_resizing
            || self.terminal_selecting)
            && left
        {
            self.mouse_drag(hwnd, point.x, point.y);
        } else {
            self.mouse_hover_move(hwnd, point.x, point.y);
        }
    }

    pub(super) fn left_release(&mut self, hwnd: Win, point: Point) {
        self.run_config_end_drag();
        self.minimap_grab = None;
        if self.problem_scrollbar_grab.take().is_some() {
            // Released away from it, the scrollbar is no longer under the
            // mouse.
            self.problem_scrollbar_hover = false;
            self.invalidate_problems(hwnd);
        }
        if self.scrollbar_grab.take().is_some() {
            self.invalidate_scrollbar(hwnd, self.focused_pane);
            // Released away from the scrollbar, it's no longer under the
            // mouse; the move that would say so came while it was held.
            // Released on it, it is, and the mouse capture may have ended
            // the watch for the mouse leaving the window: set it again.
            let over = self.scrollbar_at(hwnd, point.x, point.y);
            self.scrollbar_hover = None;
            self.set_scrollbar_hover(hwnd, over);
        }
        self.dragging = false;
        self.column_dragging = false;
        self.divider_dragging = false;
        self.end_tab_drag();
        self.sidebar_dragging = false;
        if std::mem::take(&mut self.ai_dragging) {
            // The edge's accent line goes.
            hwnd.invalidate();
        }
        self.ai.selecting = false;
        self.ai.picking = false;
        self.ai.claude_thumb_grab = None;
        self.terminal_resizing = false;
        // Selection itself (anchor/end) stays put so it's still visible
        // and copyable with Ctrl+Shift+C after releasing the mouse.
        self.terminal_selecting = false;
        hwnd.release_mouse();
    }

    /// The mouse was taken away while a button may have been held.
    pub(super) fn drag_cut_short(&mut self, hwnd: Win) {
        self.run_config_end_drag();
        // WM_LBUTTONUP has already cleared these before its ReleaseCapture
        // sends WM_CAPTURECHANGED, so only repaint when a drag was cut short.
        let was_dragging = self.dragging
            || self.divider_dragging
            || self.sidebar_dragging
            || self.ai_dragging
            || self.terminal_resizing
            || self.terminal_selecting;
        self.dragging = false;
        self.column_dragging = false;
        self.divider_dragging = false;
        self.end_tab_drag();
        self.sidebar_dragging = false;
        self.ai_dragging = false;
        self.ai.selecting = false;
        self.ai.picking = false;
        self.ai.claude_thumb_grab = None;
        self.terminal_resizing = false;
        self.terminal_selecting = false;
        self.problem_scrollbar_grab = None;
        self.minimap_grab = None;
        if self.scrollbar_grab.take().is_some() {
            self.invalidate_scrollbar(hwnd, self.focused_pane);
        }
        if was_dragging {
            hwnd.invalidate();
        }
    }

    /// The mouse left the window.
    pub(super) fn mouse_left(&mut self, hwnd: Win) {
        self.set_scrollbar_hover(hwnd, None);
        self.clear_hot(hwnd);
    }

    /// The wheel turned with the mouse at `point`: by `delta`, 120 to a
    /// notch, positive away from the user (up).
    pub(super) fn wheel(&mut self, hwnd: Win, point: Point, delta: i32) {
        if self.run_choice.is_some() {
            self.run_choice_key(
                hwnd,
                if delta > 0 {
                    VK_UP as u32
                } else {
                    VK_DOWN as u32
                },
            );
            return;
        }
        if self.run_config_panel.is_some() {
            self.run_config_scroll(hwnd, delta, point.x);
            return;
        }
        if self.ai_provider.is_some() {
            self.ai_provider_scroll(hwnd, delta);
            return;
        }
        if self.editor_context.is_some() {
            return;
        }
        if self.menu_bar.is_some() {
            self.close_menu_bar(hwnd);
            return;
        }
        self.cancel_rename(hwnd);
        self.dismiss_code_actions(hwnd);
        self.hide_signature(hwnd);
        if self.quick_open {
            self.scroll_quick_open(hwnd, delta);
            return;
        }
        // Over the Assistant panel the wheel scrolls the conversation,
        // never the editor or terminal beside it.
        if self.ai_assistant_visible && !self.welcome && point.x >= self.editor_right(hwnd) {
            self.ai_scroll(hwnd, delta);
            return;
        }
        let rect = hwnd.client_rect();
        if self.scroll_problems(hwnd, point.x, point.y, if delta > 0 { -3 } else { 3 })
            || self.scroll_debug_console(hwnd, point.x, point.y, if delta > 0 { -3 } else { 3 })
        {
            return;
        }
        if self.terminal_visible
            && point.x >= self.editor_left()
            && point.y >= self.terminal_top(hwnd)
        {
            // Over the Problems or Debug Console tab strip: nothing to
            // scroll.
            if matches!(
                self.terminal_tab,
                TerminalTab::Problems | TerminalTab::DebugConsole
            ) {
                return;
            }

            self.scroll_terminal(hwnd, delta);
            return;
        }
        if self.sidebar_width > 0 && point.x >= self.scale(RAIL) && point.x < self.editor_left() {
            if !self.explorer_visible {
                return;
            }
            if self.side_view == SideView::Settings {
                self.scroll_settings_panel(hwnd, delta);
                return;
            }
            if self.side_view == SideView::Extensions {
                // Installed, featured and in use are one list.
                let max = self
                    .extension_rows()
                    .len()
                    .saturating_sub(self.extensions_visible_rows(hwnd));
                self.extensions_first = if delta > 0 {
                    self.extensions_first.saturating_sub(1)
                } else {
                    (self.extensions_first + 1).min(max)
                };
                self.forget_extensions_hot_row(hwnd);
                hwnd.invalidate();
                return;
            }
            if self.side_view == SideView::Debug {
                // Variables, call stack and breakpoints are one list.
                let max = self
                    .debug_rows()
                    .len()
                    .saturating_sub(self.debug_visible_rows(hwnd));
                self.debug_first = if delta > 0 {
                    self.debug_first.saturating_sub(3)
                } else {
                    (self.debug_first + 3).min(max)
                };
                self.forget_debug_hot_row(hwnd);
                hwnd.invalidate();
                return;
            }
            if self.side_view != SideView::Files {
                // Every list scrolls by whole rows, and the source control
                // list mixes headers, files and commits, so its bound and
                // its page size come from the row model itself.
                let (count, visible) = match self.side_view {
                    SideView::Search => (
                        self.search_results.len(),
                        ((rect.bottom
                            - self.scale(STATUS + WORKBENCH_HEADER)
                            - self.search_list_top())
                            / self.scale(48).max(1))
                        .max(1) as usize,
                    ),
                    SideView::Review => (self.git_rows().len(), self.git_visible_rows(hwnd)),
                    _ => (
                        self.changes.len(),
                        ((rect.bottom - self.scale(STATUS + WORKBENCH_HEADER + 113))
                            / self.scale(EXPLORER_ROW).max(1))
                        .max(1) as usize,
                    ),
                };
                let max = count.saturating_sub(visible);
                self.panel_first = if delta > 0 {
                    self.panel_first.saturating_sub(3)
                } else {
                    (self.panel_first + 3).min(max)
                };
                self.forget_git_hot_row(hwnd);
                hwnd.invalidate();
                return;
            }
            let visible = ((rect.bottom
                - self.scale(STATUS + WORKBENCH_HEADER + EXPLORER_TOP + 38))
                / self.scale(EXPLORER_ROW).max(1))
            .max(1) as usize;
            let max_first = self.explorer_rows().len().saturating_sub(visible);
            self.explorer_first_row = if delta > 0 {
                self.explorer_first_row.saturating_sub(3)
            } else {
                (self.explorer_first_row + 3).min(max_first)
            };
            hwnd.invalidate();
            return;
        }
        if self.showing_diff() && point.x >= self.editor_left() {
            let visible = ((rect.bottom - self.scale(STATUS) - self.editor_top())
                / self.line_height.max(1))
            .max(1) as usize;
            let max = self.diff_rows.len().saturating_sub(visible);
            self.diff_first = if delta > 0 {
                self.diff_first.saturating_sub(3)
            } else {
                (self.diff_first + 3).min(max)
            };
            hwnd.invalidate();
            return;
        }
        // The wheel scrolls the pane under the mouse, as in VS Code, and
        // leaves the focus where it is. Focusing that pane switched the
        // active tab: scrolling a preview beside its file hid the file's
        // preview button, and closed the find box.
        let pane = if self.split_visible
            && point.x >= self.editor_left()
            && point.y >= self.editor_top()
        {
            usize::from(point.x >= self.pane_divider(hwnd))
        } else {
            self.focused_pane
        };
        // A Markdown preview scrolls by pixels, not document lines.
        if self.tabs[self.tab_for_pane(pane)].markdown.is_some() {
            let pixels = -delta * self.scale(48) / 120;
            self.scroll_markdown(hwnd, pane, pixels);
            return;
        }
        // Shift+wheel scrolls sideways, as in VS Code (hscroll.rs):
        // turning it down goes towards the lines' ends.
        if self.modifiers.shift {
            self.wheel_sideways(hwnd, point, -delta);
            return;
        }
        // Scroll by screen rows: a wrapped line has several, a folded
        // block one. Only the code panes are redrawn, and mostly not
        // even those (scroll_blit.rs).
        if delta != 0 {
            self.glide_scroll(hwnd, pane, if delta > 0 { -3 } else { 3 });
        }
    }

    /// The mouse pointer's shape at `point`. `None` to leave it as a card
    /// there has just set it.
    pub(super) fn cursor_at(&mut self, hwnd: Win, point: Point) -> Option<Cursor> {
        if self.run_config_panel.is_some() {
            self.run_config_hover(hwnd, point.x, point.y);
            return None;
        }
        if self.ai_provider.is_some() {
            self.ai_provider_hover(hwnd, point.x, point.y);
            return None;
        }
        let over_ai = self.ai_assistant_visible
            && !self.welcome
            && !self.quick_open
            && point.x >= self.editor_right(hwnd)
            && !self.on_ai_edge(hwnd, point.x);
        // The message box and the popups' search boxes take typing;
        // the conversation's text can be selected.
        let over_ai_input = over_ai
            && ({
                let hits = self.ai.hits.borrow();
                [hits.composer, hits.model_search, hits.history_search]
                    .into_iter()
                    .flatten()
                    .any(|rect| {
                        point.x >= rect.left
                            && point.x < rect.right
                            && point.y >= rect.top
                            && point.y < rect.bottom
                    })
            } || self.ai_over_text(point.x, point.y));
        let over_lens = !self.welcome
            && !self.quick_open
            && point.y >= self.editor_top()
            && point.y < self.editor_area(hwnd, false).bottom
            && point.x >= self.editor_left()
            && point.x < self.editor_right(hwnd)
            && self
                .lens_at(hwnd, self.pane_at_x(hwnd, point.x), point.x, point.y)
                .is_some();
        let cursor = if over_lens {
            Cursor::Hand
        } else if over_ai_input {
            Cursor::Text
        } else if over_ai {
            Cursor::Arrow
        } else if self.terminal_resizing
            || (self.terminal_visible && (point.y - self.terminal_top(hwnd)).abs() <= self.scale(4))
        {
            Cursor::ResizeRow
        } else if self.divider_dragging
            || self.sidebar_dragging
            || self.ai_dragging
            || self.on_ai_edge(hwnd, point.x)
            || self.split_divider_at(hwnd, point.x, point.y)
            || (self.sidebar_width > 0
                && self.sidebar_started.is_none()
                && (point.x - self.editor_left()).abs() <= self.scale(4))
        {
            Cursor::ResizeColumn
        } else if self.welcome
            || self.quick_open
            || self.scrollbar_grab.is_some()
            || self.scrollbar_at(hwnd, point.x, point.y).is_some()
            || self.minimap_grab.is_some()
            || self.minimap_at(hwnd, point.x, point.y).is_some()
            || self.showing_diff()
            || point.y < self.editor_top()
            || point.x < self.editor_left()
            || {
                let rect = hwnd.client_rect();
                point.y
                    >= rect.bottom
                        - self.scale(
                            STATUS
                                + if self.terminal_visible {
                                    self.terminal_height
                                } else {
                                    0
                                },
                        )
            }
        {
            Cursor::Arrow
        } else {
            Cursor::Text
        };
        Some(cursor)
    }
}
