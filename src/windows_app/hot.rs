// Hover feedback for buttons (#62): the one under the mouse lights up, and
// an icon-only one says what it does in a small tip beside it. Moving onto
// or off a button redraws only it and its tip; moving within one redraws
// nothing, and nothing runs while the mouse is still.
//
// Hover and clicks share the same geometry: `hot_at` is what the rail and
// title-bar clicks use too, and the Welcome screen's targets are the ones
// its clicks use.

use super::render::welcome_tip;
use super::*;

/// Debug builds: a live test's mouse move to (LOWORD, HIWORD of lParam);
/// see `App::hover_for_test`.
#[cfg(debug_assertions)]
pub(super) const HOVER_TEST_MESSAGE: u32 = WM_APP + 98;

/// The fill behind a button under the mouse, in the active theme.
pub(super) fn hover_fill() -> u32 {
    ui(28, 42, 68)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hot {
    // The editor's left rail: ☰, the six views, and settings.
    RailMenu,
    Rail(usize),
    RailSettings,
    // Minimize, maximize/restore, close.
    TitleButton(usize),
    CommandCenter,
    // A menu title (menu_bar.rs), or the one button they fold into.
    MenuTitle(usize),
    MenuButton,
    // A Welcome screen target, by its index in `WelcomeLayout::targets`.
    Welcome(usize),
    // A Source Control button or row (git.rs).
    Git(GitHot),
    // A Run & Debug button or row (debug_panel.rs).
    Debug(DebugHot),
    // An Extensions button or row (extensions_panel.rs).
    Extensions(ExtensionsHot),
    // A bottom panel tab, toolbar button or shell (terminal.rs).
    Terminal(TerminalHot),
    // The Settings view's { } button or a setting's row (settings_panel.rs).
    Settings(SettingsHot),
    // A row on screen in the Explorer or in Quick Open, and an editor tab,
    // each counted from the first one shown.
    Explorer(usize),
    QuickRow(usize),
    Tab(usize),
}

impl App {
    /// The button at (x, y), if any. None while a popup has the mouse.
    pub(super) fn hot_at(&self, hwnd: HWND, x: i32, y: i32) -> Option<Hot> {
        if self.run_choice.is_some()
            || self.run_config_panel.is_some()
            || self.ai_provider.is_some()
            || self.editor_context.is_some()
            || self.more_menu.is_some()
            || self.menu_bar.is_some()
        {
            return None;
        }
        if self.quick_open {
            let layout = self.quick_layout_now(hwnd);
            let shown = self.quick_count().saturating_sub(self.quick_first);
            return layout
                .rows
                .iter()
                .take(shown)
                .position(|row| x >= row.left && x < row.right && y >= row.top && y < row.bottom)
                .map(Hot::QuickRow);
        }
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let chrome_top = self.chrome_top();
        if y < chrome_top {
            let button = self.scale(46);
            let controls_left = client.right - button * 3;
            if x >= controls_left {
                return Some(Hot::TitleButton(
                    ((x - controls_left) / button.max(1)).clamp(0, 2) as usize,
                ));
            }
            if let Some(title) = self.menu_title_at(hwnd, x, y) {
                return Some(title);
            }
            let command = self.command_center_rect(hwnd);
            return (x >= command.left
                && x < command.right
                && y >= command.top
                && y < command.bottom)
                .then_some(Hot::CommandCenter);
        }
        if self.welcome {
            let layout = self.welcome_layout(client);
            return layout
                .targets
                .iter()
                .position(|(rect, _)| {
                    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
                })
                .map(Hot::Welcome);
        }
        if x < self.scale(RAIL) && y < client.bottom - self.scale(STATUS) {
            return self.rail_item_at(y - chrome_top, client.bottom - chrome_top);
        }
        if self.terminal_visible
            && y >= self.terminal_top(hwnd)
            && y < client.bottom - self.scale(STATUS)
            && x >= self.editor_left()
            && !self.terminal_profile_menu_open
            && self.terminal_context_menu.is_none()
        {
            return self.terminal_hot_at(hwnd, x, y).map(Hot::Terminal);
        }
        if y < self.tab_strip_bottom() && x >= self.editor_left() {
            let slot = ((x - self.editor_left()) / self.scale(TAB_WIDTH).max(1)) as usize;
            return (slot < self.visible_tab_count(hwnd)
                && self.tab_first + slot < self.tabs.len())
            .then_some(Hot::Tab(slot));
        }
        if self.side_view == SideView::Files
            && self.explorer_visible
            && self.sidebar_width > 0
            && self.explorer_input.is_none()
            && x >= self.scale(RAIL)
            && x < self.sidebar_right()
            && y < client.bottom - self.scale(STATUS + 38)
        {
            let top = y - self.side_origin() - self.scale(EXPLORER_TOP);
            let row = (top / self.scale(EXPLORER_ROW).max(1)) as usize;
            return (top >= 0 && self.explorer_first_row + row < self.explorer_rows().len())
                .then_some(Hot::Explorer(row));
        }
        if self.side_view == SideView::Review
            && self.explorer_visible
            && self.sidebar_width > 0
            && x < self.sidebar_right()
            && y >= chrome_top
            && y < client.bottom - self.scale(STATUS)
        {
            return self.git_hot_at(x, y - self.side_origin()).map(Hot::Git);
        }
        if self.side_view == SideView::Debug
            && self.explorer_visible
            && self.sidebar_width > 0
            && x < self.sidebar_right()
            && y >= chrome_top
            && y < client.bottom - self.scale(STATUS)
        {
            return self.debug_hot_at(x, y - self.side_origin()).map(Hot::Debug);
        }
        if self.side_view == SideView::Extensions
            && self.explorer_visible
            && self.sidebar_width > 0
            && x < self.sidebar_right()
            && y >= chrome_top
            && y < client.bottom - self.scale(STATUS)
        {
            return self
                .extensions_hot_at(x, y - self.side_origin())
                .map(Hot::Extensions);
        }
        if self.side_view == SideView::Settings
            && self.explorer_visible
            && self.sidebar_width > 0
            && x < self.sidebar_right()
            && y >= chrome_top
            && y < client.bottom - self.scale(STATUS)
        {
            return self
                .settings_hot_at(x, y - self.side_origin())
                .map(Hot::Settings);
        }
        None
    }

    /// The rail item at `y` in the rail's own coordinates (from the top of
    /// the window's chrome), the rail being `bottom` tall to the window's
    /// bottom edge.
    pub(super) fn rail_item_at(&self, y: i32, bottom: i32) -> Option<Hot> {
        let s = |value: i32| self.scale(value);
        if y >= s(RAIL_MENU_ROW) && y < s(RAIL_FIRST_ROW) {
            Some(Hot::RailMenu)
        } else if y >= s(RAIL_FIRST_ROW) && y < s(RAIL_FIRST_ROW + RAIL_ROW * 6) {
            Some(Hot::Rail(
                ((y - s(RAIL_FIRST_ROW)) / s(RAIL_ROW).max(1)) as usize,
            ))
        } else if y >= bottom - s(STATUS + 44) {
            Some(Hot::RailSettings)
        } else {
            None
        }
    }

    /// Where rail item `hot` is drawn, in the rail's own coordinates, with
    /// the rail's editor area ending at `editor_bottom`.
    pub(super) fn rail_item_rect(&self, hot: Hot, editor_bottom: i32) -> Option<RECT> {
        let s = |value: i32| self.scale(value);
        let top = match hot {
            Hot::RailMenu => s(RAIL_MENU_ROW),
            Hot::Rail(index) => s(RAIL_FIRST_ROW + index as i32 * RAIL_ROW),
            Hot::RailSettings => editor_bottom - s(44),
            _ => return None,
        };
        let bottom = match hot {
            Hot::RailSettings => editor_bottom,
            _ => top + s(RAIL_ROW),
        };
        Some(RECT {
            left: 0,
            top,
            right: s(RAIL),
            bottom,
        })
    }

    // Where `hot` is in the window.
    fn hot_rect(&self, hwnd: HWND, hot: Hot) -> Option<RECT> {
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let chrome_top = self.chrome_top();
        match hot {
            Hot::TitleButton(index) => {
                let button = self.scale(46);
                let left = client.right - button * 3 + button * index as i32;
                Some(RECT {
                    left,
                    top: 0,
                    right: left + button,
                    bottom: chrome_top,
                })
            }
            Hot::CommandCenter => Some(self.command_center_rect(hwnd)),
            Hot::MenuTitle(_) | Hot::MenuButton => self.menu_title_rect(hwnd, hot),
            Hot::Welcome(index) => self.welcome_layout(client).hot_rect(index),
            Hot::Git(git) => {
                let origin = self.side_origin();
                self.git_hot_rect(git).map(|rect| RECT {
                    top: rect.top + origin,
                    bottom: rect.bottom + origin,
                    ..rect
                })
            }
            Hot::Debug(debug) => {
                let origin = self.side_origin();
                self.debug_hot_rect(debug).map(|rect| RECT {
                    top: rect.top + origin,
                    bottom: rect.bottom + origin,
                    ..rect
                })
            }
            Hot::Terminal(terminal) => self.terminal_hot_rect(hwnd, terminal),
            Hot::Extensions(extensions) => {
                let origin = self.side_origin();
                self.extensions_hot_rect(extensions).map(|rect| RECT {
                    top: rect.top + origin,
                    bottom: rect.bottom + origin,
                    ..rect
                })
            }
            Hot::Settings(settings) => {
                let origin = self.side_origin();
                self.settings_hot_rect(settings).map(|rect| RECT {
                    top: rect.top + origin,
                    bottom: rect.bottom + origin,
                    ..rect
                })
            }
            Hot::Explorer(row) => {
                let top = self.side_origin() + self.scale(EXPLORER_TOP + row as i32 * EXPLORER_ROW);
                Some(RECT {
                    left: self.scale(RAIL),
                    top,
                    right: self.sidebar_right(),
                    bottom: top + self.scale(EXPLORER_ROW),
                })
            }
            Hot::QuickRow(row) => self.quick_layout_now(hwnd).rows.get(row).copied(),
            Hot::Tab(slot) => {
                let left = self.editor_left() + slot as i32 * self.scale(TAB_WIDTH);
                Some(RECT {
                    left,
                    top: chrome_top,
                    right: left + self.scale(TAB_WIDTH),
                    bottom: self.tab_strip_bottom(),
                })
            }
            rail => {
                let editor_bottom = client.bottom - self.scale(STATUS) - chrome_top;
                self.rail_item_rect(rail, editor_bottom).map(|rect| RECT {
                    top: rect.top + chrome_top,
                    bottom: rect.bottom + chrome_top,
                    ..rect
                })
            }
        }
    }

    // What an icon-only button does.
    fn hot_tip(&self, hwnd: HWND, hot: Hot) -> Option<&'static str> {
        Some(match hot {
            Hot::RailMenu => "Show or hide the side panel (Ctrl+B)",
            Hot::Rail(0) => "Explorer",
            Hot::Rail(1) => "Search in files (Ctrl+Shift+F)",
            Hot::Rail(2) => "Source control (Ctrl+Shift+G)",
            Hot::Rail(3) => "Run and debug (Ctrl+Shift+D)",
            Hot::Rail(4) => "Extensions (Ctrl+Shift+X)",
            Hot::Rail(5) => "AI Assistant",
            Hot::RailSettings => "Settings (Ctrl+,)",
            Hot::TitleButton(0) => "Minimize",
            Hot::TitleButton(1) if unsafe { IsZoomed(hwnd) } != 0 => "Restore down",
            Hot::TitleButton(1) => "Maximize",
            Hot::TitleButton(_) => "Close",
            Hot::Welcome(index) => {
                let mut client = RECT::default();
                unsafe { GetClientRect(hwnd, &mut client) };
                return welcome_tip(&self.welcome_layout(client).targets, index);
            }
            Hot::MenuButton => "Menu (Alt)",
            Hot::Settings(settings) => return self.settings_tip(settings),
            Hot::Git(GitHot::Button(button)) => match button {
                GitButton::Commit => "Commit",
                GitButton::Refresh => "Refresh",
                GitButton::More => "More actions",
                GitButton::Drop => "Commit, push, pull or fetch",
                GitButton::Pull => "Pull",
                GitButton::Push => "Push",
                GitButton::Fetch => "Fetch",
                GitButton::Primary => return None,
            },
            Hot::Debug(DebugHot::Button(button)) => match button {
                DebugButton::More => "More actions",
                DebugButton::Go => "Start Debugging (F5)",
                DebugButton::Tool(0) if self.debug_state.running => "Pause (F5)",
                DebugButton::Tool(0) => "Continue (F5)",
                DebugButton::Tool(1) => "Step Over (F10)",
                DebugButton::Tool(2) => "Step Into (F11)",
                DebugButton::Tool(3) => "Step Out (Shift+F11)",
                DebugButton::Tool(4) => "Restart",
                DebugButton::Tool(_) => "Stop (Shift+F5)",
                DebugButton::Pick | DebugButton::Link => return None,
            },
            Hot::Extensions(ExtensionsHot::Button(button)) => match button {
                ExtensionsButton::Refresh => "Check for updates",
                ExtensionsButton::More => "More actions",
                ExtensionsButton::SearchAction if !self.extensions_query.is_empty() => {
                    "Clear search"
                }
                ExtensionsButton::SearchAction => "Filter: All, Themes, Formatters",
                ExtensionsButton::Chip(_) => return None,
            },
            Hot::Terminal(hot) => match hot {
                TerminalHot::New => "New Terminal (Ctrl+Shift+`)",
                TerminalHot::ShellPicker => "Launch Profile…",
                TerminalHot::Kill if self.terminal_tab == TerminalTab::Output => "Stop",
                TerminalHot::Kill => "Kill Terminal",
                TerminalHot::Maximize if self.terminal_restore_height.is_some() => {
                    "Restore Panel Size"
                }
                TerminalHot::Maximize => "Maximize Panel Size",
                TerminalHot::Hide => "Close Panel",
                TerminalHot::Tab(_) | TerminalHot::Shell(_) => return None,
            },
            _ => return None,
        })
    }

    // The tip's card: right of a rail button, or under a title-bar button.
    fn tip_layout(&self, hwnd: HWND, hot: Hot) -> Option<(RECT, &'static str)> {
        let text = self.hot_tip(hwnd, hot)?;
        let item = self.hot_rect(hwnd, hot)?;
        let s = |value: i32| self.scale(value);
        let width = unsafe {
            let hdc = GetDC(hwnd);
            let old = SelectObject(hdc, self.ui_font);
            let width = self.text_width(hdc, text);
            SelectObject(hdc, old);
            ReleaseDC(hwnd, hdc);
            width
        } + s(20);
        let height = s(28);
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        // The Welcome page's own tips (not its rail's) go under the item.
        let on_page = matches!(hot, Hot::Welcome(_)) && item.left >= s(RAIL);
        let card = if let Hot::Settings(SettingsHot::Row(_)) = hot {
            // A setting's tip: under its name, or above it near the bottom.
            let left = item.left + s(16);
            let right = (left + width).min(client.right - s(6));
            let below = item.bottom + s(2) + height <= client.bottom - s(STATUS);
            let top = if below {
                item.bottom + s(2)
            } else {
                item.top - s(2) - height
            };
            RECT {
                left: right - width,
                top,
                right,
                bottom: top + height,
            }
        } else if on_page
            || matches!(
                hot,
                Hot::TitleButton(_)
                    | Hot::Settings(_)
                    | Hot::Git(_)
                    | Hot::Debug(_)
                    | Hot::Extensions(_)
                    | Hot::Terminal(_)
            )
        {
            let right = item.right.min(client.right - s(6));
            RECT {
                left: right - width,
                top: item.bottom + s(4),
                right,
                bottom: item.bottom + s(4) + height,
            }
        } else {
            let middle = (item.top + item.bottom) / 2;
            let top = (middle - height / 2).min(client.bottom - s(STATUS) - height);
            RECT {
                left: s(RAIL) + s(6),
                top,
                right: s(RAIL) + s(6) + width,
                bottom: top + height,
            }
        };
        Some((card, text))
    }

    /// After the mouse moved to (x, y): lights up what's under it.
    pub(super) fn update_hot(&mut self, hwnd: HWND, x: i32, y: i32) {
        self.set_hot(hwnd, x, y, true);
    }

    // `track`: ask to hear when the mouse leaves the window. A test (see
    // HOVER_TEST_MESSAGE) drives the window with the real mouse elsewhere,
    // and Windows would then report the leave at once.
    fn set_hot(&mut self, hwnd: HWND, x: i32, y: i32, track: bool) {
        let hot = self.hot_at(hwnd, x, y);
        if hot == self.hot {
            return;
        }
        self.invalidate_hot(hwnd);
        self.hot = hot;
        self.invalidate_hot(hwnd);
        self.start_hot_fade(hwnd);
        self.git_card_follow_hot(hwnd);
        if hot.is_some() && track {
            // To hear when the mouse leaves the window, which would leave
            // the button lit.
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut leave) };
        }
    }

    /// Debug builds: hover at (x, y) as a mouse move would, without
    /// watching for the mouse leaving (see `set_hot`).
    #[cfg(debug_assertions)]
    pub(super) fn hover_for_test(&mut self, hwnd: HWND, x: i32, y: i32) {
        self.set_hot(hwnd, x, y, false);
    }

    pub(super) fn clear_hot(&mut self, hwnd: HWND) {
        if self.hot.is_some() {
            self.invalidate_hot(hwnd);
            self.hot = None;
            self.git_card_follow_hot(hwnd);
        }
    }

    pub(super) fn invalidate_hot(&self, hwnd: HWND) {
        let Some(hot) = self.hot else {
            return;
        };
        if let Some(rect) = self.hot_rect(hwnd, hot) {
            unsafe { InvalidateRect(hwnd, &rect, 0) };
        }
        if let Some((tip, _)) = self.tip_layout(hwnd, hot) {
            unsafe { InvalidateRect(hwnd, &tip, 0) };
        }
    }

    /// The command center's border: brighter under the mouse.
    pub(super) fn command_center_edge(&self) -> u32 {
        if self.hot == Some(Hot::CommandCenter) {
            self.hot_color(ui(43, 76, 132), ui(86, 130, 210))
        } else {
            ui(43, 76, 132)
        }
    }

    /// The fill behind a hovered title-bar button: red for close, as in
    /// Windows. Drawn before the button's glyph.
    pub(super) fn paint_hot_title_button(&self, hdc: HDC, hwnd: HWND) {
        if let Some(hot @ Hot::TitleButton(index)) = self.hot
            && let Some(rect) = self.hot_rect(hwnd, hot)
        {
            Self::fill(
                hdc,
                rect,
                self.hot_color(
                    self.theme.tab_bg,
                    if index == 2 {
                        ui(196, 43, 28)
                    } else {
                        hover_fill()
                    },
                ),
            );
        }
    }

    /// The tip of the button under the mouse. Drawn over everything.
    pub(super) fn paint_hot_tip(&self, hdc: HDC, hwnd: HWND) {
        let Some((card, text)) = self.hot.and_then(|hot| self.tip_layout(hwnd, hot)) else {
            return;
        };
        let s = |value: i32| self.scale(value);
        self.panel_card(hdc, card, s(6), self.theme.edge, self.theme.sidebar_bg);
        unsafe {
            let old = SelectObject(hdc, self.ui_font);
            self.label_mid(
                hdc,
                text,
                card.left + s(10),
                (card.top + card.bottom) / 2,
                self.theme.text,
                card,
            );
            SelectObject(hdc, old);
        }
    }
}
