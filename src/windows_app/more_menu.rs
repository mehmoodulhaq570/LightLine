// The menu behind the "..." button at the right end of each pane's
// breadcrumb row. The button used to be drawn with nothing behind it, so a
// click did nothing (#57). Like the editor's right-click menu it is painted
// in the backbuffer, so it follows the color theme, and painting and clicks
// share `more_menu_layout`. Source Control's ··· and its commit button's ▾,
// and Run & Debug's ··· and configuration picker, open the same menu with
// their own items.

use super::extensions_panel::ExtensionsSection;
use super::*;

const WIDTH: i32 = 250;
const ROW: i32 = 30;
const INSET: i32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoreAction {
    Split,
    Find,
    Replace,
    WordWrap,
    Format,
    Run,
    RunConfigurations,
    Close,
    Palette,
    // Source Control.
    GitCommit,
    GitRefresh,
    GitPull,
    GitPush,
    GitFetch,
    GitStageAll,
    GitUnstageAll,
    GitDiscardAll,
    GitStash,
    // History (git_history.rs).
    GitOpenCommit,
    GitCopyHash,
    GitCopyMessage,
    GitOpenFileChange,
    GitOpenFile,
    GitCopyPath,
    // Run & Debug.
    DebugStart,
    DebugSelect,
    DebugConsole,
    DebugInstallPython,
    DebugRemoveBreakpoints,
    DebugAutomatic,
    DebugRust,
    DebugPython,
    // Extensions.
    ExtensionsShowInstalled,
    ExtensionsShowRecommended,
    ExtensionsCheckUpdates,
    ExtensionsUpdateAll,
    ExtensionsOpenFolder,
}

/// Which Run & Debug control opened the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DebugMenu {
    /// The ··· in the panel's header.
    Header,
    /// The launch bar's configuration picker.
    Config,
}

/// Which Source Control button opened the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GitMenu {
    /// The ··· in the panel's header.
    Header,
    /// The ▾ beside the commit button.
    Commit,
    /// Right-click on History's commit row `n` (in `git_rows`).
    History(usize),
    /// Right-click on row `n`, a file under an opened commit.
    HistoryFile(usize),
}

/// What the menu hangs from: a pane's "..." button, or a Source Control
/// button at this rectangle in the window.
#[derive(Clone, Copy)]
enum MenuAnchor {
    Pane(usize),
    Git(GitMenu, RECT),
    Debug(DebugMenu, RECT),
    Extensions(RECT),
}

pub(super) struct MoreMenu {
    anchor: MenuAnchor,
    highlighted: Option<usize>,
}

struct MoreLayout {
    menu: RECT,
    rows: Vec<(MoreAction, RECT)>,
}

impl App {
    fn more_actions(&self) -> Vec<MoreAction> {
        match self.more_menu.as_ref().map(|menu| menu.anchor) {
            Some(MenuAnchor::Git(GitMenu::Header, _)) => {
                return vec![
                    MoreAction::GitCommit,
                    MoreAction::GitRefresh,
                    MoreAction::GitPull,
                    MoreAction::GitPush,
                    MoreAction::GitFetch,
                    MoreAction::GitStageAll,
                    MoreAction::GitUnstageAll,
                    MoreAction::GitDiscardAll,
                    MoreAction::GitStash,
                ];
            }
            Some(MenuAnchor::Extensions(_)) => {
                let mut actions = vec![
                    MoreAction::ExtensionsShowInstalled,
                    MoreAction::ExtensionsShowRecommended,
                    MoreAction::ExtensionsCheckUpdates,
                ];
                // Only when there's something to update.
                if !self.extension_updates(false).is_empty() {
                    actions.push(MoreAction::ExtensionsUpdateAll);
                }
                actions.push(MoreAction::ExtensionsOpenFolder);
                return actions;
            }
            Some(MenuAnchor::Debug(DebugMenu::Header, _)) => {
                return vec![
                    MoreAction::DebugStart,
                    MoreAction::DebugSelect,
                    MoreAction::DebugConsole,
                    MoreAction::DebugInstallPython,
                    MoreAction::DebugRemoveBreakpoints,
                ];
            }
            Some(MenuAnchor::Debug(DebugMenu::Config, _)) => {
                return vec![
                    MoreAction::DebugAutomatic,
                    MoreAction::DebugRust,
                    MoreAction::DebugPython,
                ];
            }
            Some(MenuAnchor::Git(GitMenu::History(_), _)) => {
                return vec![
                    MoreAction::GitOpenCommit,
                    MoreAction::GitCopyHash,
                    MoreAction::GitCopyMessage,
                ];
            }
            Some(MenuAnchor::Git(GitMenu::HistoryFile(_), _)) => {
                return vec![
                    MoreAction::GitOpenFileChange,
                    MoreAction::GitOpenFile,
                    MoreAction::GitCopyPath,
                ];
            }
            Some(MenuAnchor::Git(GitMenu::Commit, _)) => {
                return vec![
                    MoreAction::GitCommit,
                    MoreAction::GitPush,
                    MoreAction::GitPull,
                    MoreAction::GitFetch,
                ];
            }
            _ => {}
        }
        let mut actions = vec![MoreAction::Split];
        // Image, binary and Markdown preview tabs have no text to edit.
        if !self.tab().read_only() {
            actions.extend([
                MoreAction::Find,
                MoreAction::Replace,
                MoreAction::WordWrap,
                MoreAction::Format,
                MoreAction::Run,
                MoreAction::RunConfigurations,
            ]);
        }
        actions.extend([MoreAction::Close, MoreAction::Palette]);
        actions
    }

    fn more_label(&self, action: MoreAction) -> (&'static str, &'static str) {
        match action {
            MoreAction::Split if self.split_visible => ("Close Split", "Ctrl+\\"),
            MoreAction::Split => ("Split Editor", "Ctrl+\\"),
            MoreAction::Find => ("Find", "Ctrl+F"),
            MoreAction::Replace => ("Replace", "Ctrl+H"),
            MoreAction::WordWrap => ("Toggle Word Wrap", "Alt+Z"),
            MoreAction::Format => ("Format Document", "Shift+Alt+F"),
            MoreAction::Run => ("Run", "Ctrl+Shift+R"),
            MoreAction::RunConfigurations => ("Run Configurations...", ""),
            MoreAction::Close => ("Close Editor", "Ctrl+W"),
            MoreAction::Palette => ("Command Palette", "Ctrl+Shift+P"),
            MoreAction::GitCommit => ("Commit", ""),
            MoreAction::GitRefresh => ("Refresh", ""),
            MoreAction::GitPull => ("Pull", ""),
            MoreAction::GitPush => ("Push", ""),
            MoreAction::GitFetch => ("Fetch", ""),
            MoreAction::GitStageAll => ("Stage All Changes", ""),
            MoreAction::GitUnstageAll => ("Unstage All Changes", ""),
            MoreAction::GitDiscardAll => ("Discard All Changes", ""),
            MoreAction::GitStash => ("Stash Changes", ""),
            MoreAction::GitOpenCommit => ("Open Changes", ""),
            MoreAction::GitCopyHash => ("Copy Commit Hash", ""),
            MoreAction::GitCopyMessage => ("Copy Commit Message", ""),
            MoreAction::GitOpenFileChange => ("Open Changes", ""),
            MoreAction::GitOpenFile => ("Open File", ""),
            MoreAction::GitCopyPath => ("Copy Path", ""),
            MoreAction::ExtensionsShowInstalled => ("Show Installed", ""),
            MoreAction::ExtensionsShowRecommended => ("Show Recommended", ""),
            MoreAction::ExtensionsCheckUpdates => ("Check for Updates", ""),
            // With its count added when painted.
            MoreAction::ExtensionsUpdateAll => ("Update All", ""),
            MoreAction::ExtensionsOpenFolder => ("Open Extensions Folder", ""),
            MoreAction::DebugStart => ("Start Debugging", "F5"),
            MoreAction::DebugSelect => ("Select Configuration...", ""),
            MoreAction::DebugConsole => ("Debug Console", "Ctrl+Shift+Y"),
            MoreAction::DebugInstallPython => ("Python: Install debugpy", ""),
            MoreAction::DebugRemoveBreakpoints => ("Remove All Breakpoints", ""),
            // The picked configuration is ticked.
            MoreAction::DebugAutomatic => ("Automatic", tick(self.debug_config.is_none())),
            MoreAction::DebugRust => (
                "Rust: Current Workspace",
                tick(self.debug_config == Some(DebugConfig::RustWorkspace)),
            ),
            MoreAction::DebugPython => (
                "Python: Current File",
                tick(self.debug_config == Some(DebugConfig::PythonFile)),
            ),
        }
    }

    /// Opens the menu under `pane`'s "..." button, or closes it if it's open.
    pub(super) fn toggle_more_menu(&mut self, hwnd: HWND, pane: usize) {
        self.more_menu = if self.more_menu.is_some() {
            None
        } else {
            Some(MoreMenu {
                anchor: MenuAnchor::Pane(pane),
                highlighted: None,
            })
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Opens the Extensions ··· menu under `button` (in the window's
    /// coordinates), or closes it if it's open.
    pub(super) fn toggle_extensions_menu(&mut self, hwnd: HWND, button: RECT) {
        self.more_menu = if self.more_menu.is_some() {
            None
        } else {
            Some(MoreMenu {
                anchor: MenuAnchor::Extensions(button),
                highlighted: None,
            })
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Opens a Run & Debug menu under `button` (in the window's
    /// coordinates), or closes it if it's open.
    pub(super) fn toggle_debug_menu(&mut self, hwnd: HWND, menu: DebugMenu, button: RECT) {
        self.more_menu = if self.more_menu.is_some() {
            None
        } else {
            Some(MoreMenu {
                anchor: MenuAnchor::Debug(menu, button),
                highlighted: None,
            })
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Opens a Source Control menu under `button` (in the window's
    /// coordinates), or closes it if it's open.
    pub(super) fn toggle_git_menu(&mut self, hwnd: HWND, menu: GitMenu, button: RECT) {
        self.more_menu = if self.more_menu.is_some() {
            None
        } else {
            Some(MoreMenu {
                anchor: MenuAnchor::Git(menu, button),
                highlighted: None,
            })
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    // The button the menu hangs from, in the window.
    fn anchor_button(&self, hwnd: HWND, anchor: MenuAnchor) -> RECT {
        match anchor {
            MenuAnchor::Pane(pane) => self.pane_actions(self.pane_right(hwnd, pane)).1,
            MenuAnchor::Git(_, button)
            | MenuAnchor::Debug(_, button)
            | MenuAnchor::Extensions(button) => button,
        }
    }

    pub(super) fn dismiss_more_menu(&mut self, hwnd: HWND) {
        if self.more_menu.take().is_some() {
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
    }

    fn more_menu_layout(&self, hwnd: HWND) -> Option<MoreLayout> {
        let menu = self.more_menu.as_ref()?;
        let s = |value: i32| self.scale(value);
        let button = self.anchor_button(hwnd, menu.anchor);
        let actions = self.more_actions();
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let width = s(WIDTH).min(client.right - s(16));
        // Right-aligned under the button, kept inside the window.
        // A right-click's menu starts at the pointer; a button's hangs from
        // its right edge.
        let from = match menu.anchor {
            MenuAnchor::Git(GitMenu::History(_) | GitMenu::HistoryFile(_), _) => {
                button.left + width
            }
            _ => button.right,
        };
        let left = (from - width).clamp(s(8), (client.right - width - s(8)).max(s(8)));
        let top = button.bottom + s(2);
        let rows: Vec<(MoreAction, RECT)> = actions
            .into_iter()
            .enumerate()
            .map(|(index, action)| {
                let row_top = top + s(INSET) + s(ROW) * index as i32;
                (
                    action,
                    RECT {
                        left: left + s(INSET),
                        top: row_top,
                        right: left + width - s(INSET),
                        bottom: row_top + s(ROW),
                    },
                )
            })
            .collect();
        let bottom = rows.last().map_or(top, |(_, row)| row.bottom) + s(INSET);
        Some(MoreLayout {
            menu: RECT {
                left,
                top,
                right: left + width,
                bottom,
            },
            rows,
        })
    }

    /// A click while the menu is open: runs the item under it, or closes the
    /// menu when the click is elsewhere. True when the menu took the click.
    pub(super) fn more_menu_click(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        let Some(layout) = self.more_menu_layout(hwnd) else {
            return false;
        };
        let Some(anchor) = self.more_menu.as_ref().map(|menu| menu.anchor) else {
            return false;
        };
        self.dismiss_more_menu(hwnd);
        if !contains(layout.menu, x, y) {
            // A click on the same button only closes the menu.
            return contains(self.anchor_button(hwnd, anchor), x, y);
        }
        if let Some(&(action, _)) = layout.rows.iter().find(|(_, row)| contains(*row, x, y)) {
            self.run_more_action(hwnd, anchor, action);
        }
        true
    }

    pub(super) fn more_menu_hover(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        let Some(layout) = self.more_menu_layout(hwnd) else {
            return false;
        };
        let next = layout.rows.iter().position(|(_, row)| contains(*row, x, y));
        if let Some(menu) = &mut self.more_menu
            && menu.highlighted != next
        {
            menu.highlighted = next;
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
        true
    }

    /// Up/Down/Enter/Esc while the menu is open. Any other key closes it and
    /// goes on to do what it normally does.
    pub(super) fn more_menu_key(&mut self, hwnd: HWND, key: u32) -> bool {
        let Some(menu) = &self.more_menu else {
            return false;
        };
        let anchor = menu.anchor;
        let highlighted = menu.highlighted;
        let actions = self.more_actions();
        let count = actions.len();
        let next = match key {
            x if x == VK_DOWN as u32 => highlighted.map_or(0, |index| (index + 1) % count),
            x if x == VK_UP as u32 => {
                highlighted.map_or(count - 1, |index| (index + count - 1) % count)
            }
            x if x == VK_RETURN as u32 => {
                self.dismiss_more_menu(hwnd);
                if let Some(action) = highlighted.and_then(|index| actions.get(index)) {
                    self.run_more_action(hwnd, anchor, *action);
                }
                return true;
            }
            x if x == VK_ESCAPE as u32 => {
                self.dismiss_more_menu(hwnd);
                return true;
            }
            _ => {
                self.dismiss_more_menu(hwnd);
                return false;
            }
        };
        if let Some(menu) = &mut self.more_menu {
            menu.highlighted = Some(next);
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
        true
    }

    fn run_more_action(&mut self, hwnd: HWND, anchor: MenuAnchor, action: MoreAction) {
        if let MenuAnchor::Pane(pane) = anchor {
            self.focus_pane(hwnd, pane);
        }
        match action {
            MoreAction::Split => self.toggle_split(hwnd),
            MoreAction::Find => self.open_find(hwnd, false),
            MoreAction::Replace => self.open_find(hwnd, true),
            MoreAction::WordWrap => self.toggle_word_wrap(hwnd),
            MoreAction::Format => self.format_document(hwnd),
            MoreAction::Run => self.run_active_file(hwnd),
            MoreAction::RunConfigurations => self.show_run_configurations(hwnd),
            MoreAction::Close => self.close_tab(hwnd, self.active),
            MoreAction::Palette => {
                self.show_quick_open(hwnd);
                self.quick_query = ">".into();
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
            MoreAction::GitCommit => self.git_commit_pressed(hwnd),
            MoreAction::GitRefresh => self.refresh_git(),
            MoreAction::GitPull => self.git_remote(hwnd, workflow::RemoteAction::Pull),
            MoreAction::GitPush => self.git_remote(hwnd, workflow::RemoteAction::Push),
            MoreAction::GitFetch => self.git_remote(hwnd, workflow::RemoteAction::Fetch),
            MoreAction::GitStageAll => self.git_stage_all(hwnd),
            MoreAction::GitUnstageAll => self.git_unstage_all(hwnd),
            MoreAction::GitDiscardAll => self.git_discard_all(hwnd),
            MoreAction::GitStash => self.git_stash(hwnd),
            MoreAction::GitOpenCommit
            | MoreAction::GitCopyHash
            | MoreAction::GitCopyMessage
            | MoreAction::GitOpenFileChange
            | MoreAction::GitOpenFile
            | MoreAction::GitCopyPath => {
                if let MenuAnchor::Git(GitMenu::History(row) | GitMenu::HistoryFile(row), _) =
                    anchor
                {
                    self.git_history_action(hwnd, row, action);
                }
            }
            MoreAction::ExtensionsShowInstalled => {
                self.show_extensions_section(hwnd, ExtensionsSection::Installed)
            }
            MoreAction::ExtensionsShowRecommended => {
                self.show_extensions_section(hwnd, ExtensionsSection::Recommended)
            }
            MoreAction::ExtensionsCheckUpdates => self.check_extension_updates(),
            MoreAction::ExtensionsUpdateAll => {
                let updates = self.extension_updates(false);
                self.update_extensions(hwnd, updates);
            }
            MoreAction::ExtensionsOpenFolder => self.open_extensions_folder(),
            MoreAction::DebugStart => self.start_debug_session(hwnd),
            MoreAction::DebugSelect => self.show_debug_config_menu(hwnd),
            MoreAction::DebugConsole => self.show_debug_console(hwnd),
            MoreAction::DebugInstallPython => self.install_debugpy(hwnd),
            MoreAction::DebugRemoveBreakpoints => self.remove_all_breakpoints(hwnd),
            MoreAction::DebugAutomatic => self.select_debug_config(hwnd, None),
            MoreAction::DebugRust => {
                self.select_debug_config(hwnd, Some(DebugConfig::RustWorkspace))
            }
            MoreAction::DebugPython => {
                self.select_debug_config(hwnd, Some(DebugConfig::PythonFile))
            }
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    pub(super) fn paint_more_menu(&self, hdc: HDC, hwnd: HWND) {
        let Some(layout) = self.more_menu_layout(hwnd) else {
            return;
        };
        let highlighted = self.more_menu.as_ref().and_then(|menu| menu.highlighted);
        let s = |value: i32| self.scale(value);
        let menu = layout.menu;
        let shadow = RECT {
            left: menu.left + s(4),
            top: menu.top + s(5),
            right: menu.right + s(4),
            bottom: menu.bottom + s(5),
        };
        Self::rounded_fill(hdc, shadow, s(POPUP_ROUND), ui(3, 8, 18));
        self.panel_card(
            hdc,
            menu,
            s(POPUP_ROUND),
            self.popup_edge(),
            self.popup_bg(),
        );
        unsafe { SelectObject(hdc, self.ui_font) };
        for (index, (action, row)) in layout.rows.iter().enumerate() {
            if highlighted == Some(index) {
                Self::rounded_fill(hdc, *row, s(ROW_ROUND), self.theme.select_bg);
            }
            let (label, shortcut) = self.more_label(*action);
            let counted;
            let label = if *action == MoreAction::ExtensionsUpdateAll {
                counted = format!("{label} ({})", self.extension_updates(false).len());
                counted.as_str()
            } else {
                label
            };
            let middle = (row.top + row.bottom) / 2;
            let shortcut_left = row.right - s(10) - self.text_width(hdc, shortcut);
            self.label_mid(
                hdc,
                label,
                row.left + s(10),
                middle,
                self.theme.text,
                RECT {
                    right: shortcut_left - s(8),
                    ..*row
                },
            );
            self.label_mid(hdc, shortcut, shortcut_left, middle, self.theme.muted, *row);
        }
    }
}

// A tick for the picked item, in the shortcut column.
fn tick(on: bool) -> &'static str {
    if on { "\u{2713}" } else { "" }
}

fn contains(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

impl App {
    /// A History menu's item, for row `row` of `git_rows`.
    fn git_history_action(&mut self, hwnd: HWND, row: usize, action: MoreAction) {
        match (self.git_rows().into_iter().nth(row), action) {
            (Some(git::GitRow::Commit { entry, .. }), MoreAction::GitOpenCommit) => {
                if self.git_open_commit.as_deref() != Some(entry.oid.as_str()) {
                    self.git_toggle_commit(hwnd, entry.oid);
                }
            }
            (Some(git::GitRow::Commit { entry, .. }), MoreAction::GitCopyHash) => {
                self.git_copy_commit(hwnd, &entry.oid, false)
            }
            (Some(git::GitRow::Commit { entry, .. }), MoreAction::GitCopyMessage) => {
                self.git_copy_commit(hwnd, &entry.oid, true)
            }
            (Some(git::GitRow::CommitFile { oid, file }), MoreAction::GitOpenFileChange) => {
                self.git_open_commit_file(hwnd, oid, file.path)
            }
            (Some(git::GitRow::CommitFile { file, .. }), MoreAction::GitOpenFile) => {
                if let Some(root) = self.git_root.clone().or(self.workspace_root.clone()) {
                    let path = root.join(&file.path);
                    if path.exists() {
                        self.panel_focus = false;
                        self.open(hwnd, Some(path));
                    } else {
                        self.status =
                            format!("{} isn't in the folder now", display_path(&file.path));
                    }
                }
            }
            (Some(git::GitRow::CommitFile { file, .. }), MoreAction::GitCopyPath) => {
                let text = file.path.to_string_lossy().replace('\\', "/");
                self.status = match lightline::clipboard::copy(hwnd, &text) {
                    Ok(()) => format!("Copied {text}"),
                    Err(error) => format!("Could not copy: {error}"),
                };
            }
            _ => {}
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Right-click in the Source Control panel: a History row's menu.
    /// True when it was on one.
    pub(super) fn git_right_click(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        if self.side_view != SideView::Review
            || !self.explorer_visible
            || x < self.scale(RAIL)
            || x >= self.sidebar_right()
        {
            return false;
        }
        let panel_y = y - self.side_origin();
        let git::GitHit::Row(row) =
            self.git_hit(x, panel_y, self.scale(RAIL), self.sidebar_right())
        else {
            return false;
        };
        let menu = match self.git_rows().into_iter().nth(row) {
            Some(git::GitRow::Commit { entry, .. }) => {
                // Copy Commit Message wants the whole message.
                self.request_commit_details(&entry.oid);
                GitMenu::History(row)
            }
            Some(git::GitRow::CommitFile { .. }) => GitMenu::HistoryFile(row),
            _ => return false,
        };
        self.panel_selected = row;
        self.more_menu = None;
        self.toggle_git_menu(
            hwnd,
            menu,
            RECT {
                left: x,
                top: y,
                right: x,
                bottom: y,
            },
        );
        true
    }
}
