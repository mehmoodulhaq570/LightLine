use super::super::git::{
    GitButton, GitHit, GitHot, GitLayout, GitPrimary, GitRow, GitSection, LETTER_WIDTH, ROW_INDENT,
};
use super::super::*;
use super::blend;

/// How a commit row is marked.
#[derive(Clone, Copy)]
struct CommitLook {
    /// The newest commit on the branch: a violet ring.
    newest: bool,
    /// On the upstream, not here yet (after a fetch).
    incoming: bool,
    /// Here, not pushed yet.
    outgoing: bool,
    /// Its files are listed under it.
    open: bool,
}

// The commit button's fill and border once it has something to do.
const READY_FILL: (u8, u8, u8) = (79, 70, 210);
const READY_EDGE: (u8, u8, u8) = (108, 92, 246);

impl App {
    /// The Source Control panel below its header title, laid out as
    /// design/source-control-design.html: the message box, the commit button
    /// with its ▾, the branch with Pull, Push and Fetch, then one list of
    /// staged changes, changes and history, every row 22 px.
    pub(in crate::windows_app) fn paint_git_review(
        &self,
        hdc: HDC,
        left: i32,
        right: i32,
        editor_bottom: i32,
        clip: RECT,
    ) {
        let layout = self.git_layout(left, right);
        // Hovering a row repaints only that row, so rows outside what's
        // being painted are skipped instead of drawn and clipped away.
        let mut update = RECT::default();
        unsafe { GetClipBox(hdc, &mut update) };
        let shows = |rect: &RECT| rect.bottom > update.top && rect.top < update.bottom;

        for (button, glyph) in [
            (GitButton::Commit, DebugGlyph::Check),
            (GitButton::Refresh, DebugGlyph::Refresh),
            (GitButton::More, DebugGlyph::More),
        ] {
            self.paint_git_icon_button(hdc, layout.button(button), button, glyph, 0);
        }
        if shows(&layout.commit_box) {
            self.paint_commit_box(hdc, layout.commit_box);
        }
        if shows(&layout.primary) {
            self.paint_commit_button(hdc, &layout);
        }
        if shows(&layout.branch) {
            self.paint_git_branch(hdc, &layout, clip);
        }
        Self::fill(
            hdc,
            RECT {
                left,
                top: layout.divider,
                right,
                bottom: layout.divider + 1,
            },
            self.theme.edge,
        );

        let rows = self.git_rows();
        let hot_row = self.git_hot_row();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        // The newest commit on the branch gets the ring.
        let first_commit = rows.iter().position(|row| {
            matches!(
                row,
                GitRow::Commit {
                    incoming: false,
                    ..
                }
            )
        });
        let mut top = layout.list_top;
        for (index, row) in rows.iter().enumerate().skip(self.panel_first) {
            if top >= editor_bottom {
                break;
            }
            let rect = RECT {
                left,
                top,
                right,
                bottom: top + self.scale(row.height()),
            };
            top = rect.bottom;
            if !shows(&rect) {
                continue;
            }
            let selected = self.panel_focus && index == self.panel_selected;
            let hot = hot_row == Some(index);
            match row {
                GitRow::Header {
                    title,
                    count,
                    section,
                } => {
                    let title = match self.git_history_file_name() {
                        Some(name) if *section == GitSection::History => {
                            format!("{title}  \u{b7}  {name}")
                        }
                        _ => (*title).to_owned(),
                    };
                    self.paint_git_header(hdc, rect, &title, *count, *section, hot, clip)
                }
                GitRow::Change { change, staged } => {
                    let open = self.review_file.as_ref() == Some(&change.path)
                        && self.review_staged == *staged;
                    self.paint_git_change(
                        hdc,
                        rect,
                        change,
                        *staged,
                        selected || open,
                        hot,
                        selected,
                    );
                }
                GitRow::Commit { entry, incoming } => self.paint_git_commit(
                    hdc,
                    rect,
                    entry,
                    CommitLook {
                        newest: first_commit == Some(index),
                        incoming: *incoming,
                        outgoing: self.git_outgoing.contains(&entry.oid),
                        open: self.git_open_commit.as_deref() == Some(entry.oid.as_str()),
                    },
                    selected,
                    hot,
                    now,
                    clip,
                ),
                GitRow::CommitInfo(text) => {
                    self.paint_git_lane(hdc, rect, false);
                    self.label_mid(
                        hdc,
                        text,
                        left + self.scale(ROW_INDENT + 30),
                        (rect.top + rect.bottom) / 2,
                        self.theme.muted,
                        clip,
                    );
                }
                GitRow::CommitFile { oid, file } => {
                    let open = self.review_commit.as_ref() == Some(oid)
                        && self.review_file.as_ref() == Some(&file.path);
                    self.paint_git_commit_file(hdc, rect, file, selected || open, hot, clip);
                }
                GitRow::Divider { text, incoming } => {
                    let middle = (rect.top + rect.bottom) / 2;
                    let color = if *incoming {
                        self.theme.green
                    } else {
                        self.theme.muted
                    };
                    let text_left = left + self.scale(ROW_INDENT + 10);
                    self.label_mid(hdc, text, text_left, middle, color, clip);
                    let line_left = text_left + self.text_width(hdc, text) + self.scale(8);
                    if line_left < right - self.scale(12) {
                        Self::fill(
                            hdc,
                            RECT {
                                left: line_left,
                                top: middle,
                                right: right - self.scale(8),
                                bottom: middle + 1,
                            },
                            self.theme.edge,
                        );
                    }
                }
                GitRow::Release { name, time } => {
                    self.paint_git_release(hdc, rect, name, *time, now, clip)
                }
                GitRow::LoadMore => {
                    if selected || hot {
                        Self::fill(
                            hdc,
                            rect,
                            if selected {
                                self.theme.select_bg
                            } else {
                                self.git_hover_fill()
                            },
                        );
                    }
                    self.label_mid(
                        hdc,
                        "Load 50 more",
                        left + self.scale(ROW_INDENT + 10),
                        (rect.top + rect.bottom) / 2,
                        self.theme.blue,
                        clip,
                    );
                }
                GitRow::Clean => {
                    let middle = (rect.top + rect.bottom) / 2;
                    let size = self.scale(16);
                    self.icons.draw_glyph(
                        hdc,
                        DebugGlyph::Check,
                        self.theme.green,
                        left + self.scale(ROW_INDENT),
                        middle - size / 2,
                        size,
                    );
                    self.label_mid(
                        hdc,
                        "No changes",
                        left + self.scale(ROW_INDENT + 22),
                        middle,
                        self.theme.muted,
                        clip,
                    );
                }
                GitRow::Note(text) => {
                    self.label_mid(
                        hdc,
                        text,
                        left + self.scale(ROW_INDENT),
                        (rect.top + rect.bottom) / 2,
                        self.theme.muted,
                        clip,
                    );
                }
            }
        }
        self.paint_git_scrollbar(hdc, &layout, &rows, right, editor_bottom);
    }

    /// The fill behind a row or button under the mouse, easing in.
    fn git_hover_fill(&self) -> u32 {
        self.hot_color(self.theme.sidebar_bg, self.theme.active_bg)
    }

    /// An icon button of the header or the branch row, with `count` beside
    /// its icon when there's one.
    fn paint_git_icon_button(
        &self,
        hdc: HDC,
        rect: RECT,
        button: GitButton,
        glyph: DebugGlyph,
        count: usize,
    ) {
        let hot = self.hot == Some(Hot::Git(GitHot::Button(button)));
        if hot {
            Self::rounded_fill(hdc, rect, self.scale(4), self.git_hover_fill());
        }
        let color = if hot {
            self.hot_color(self.theme.muted, self.theme.text)
        } else {
            self.theme.muted
        };
        let size = self.scale(16);
        if count == 0 {
            self.glyph_in(hdc, glyph, color, rect, size);
            return;
        }
        let middle = (rect.top + rect.bottom) / 2;
        let x = rect.left + self.scale(4);
        self.icons
            .draw_glyph(hdc, glyph, color, x, middle - size / 2, size);
        self.label_mid(
            hdc,
            &count.to_string(),
            x + size + self.scale(1),
            middle,
            self.theme.blue,
            rect,
        );
    }

    fn paint_commit_box(&self, hdc: HDC, box_rect: RECT) {
        let focused = self.commit_focus && self.focused;
        self.panel_card(
            hdc,
            box_rect,
            self.scale(4),
            if focused {
                self.theme.blue
            } else {
                self.theme.edge
            },
            self.theme.active_bg,
        );
        let empty = self.commit_message.is_empty();
        let text = if !empty {
            self.commit_message.clone()
        } else if let Some(branch) = self.workspace_branch.as_deref() {
            format!("Message (Enter to commit on \"{branch}\")")
        } else {
            "Message".to_owned()
        };
        let middle = (box_rect.top + box_rect.bottom) / 2;
        let text_left = box_rect.left + self.scale(8);
        let inside = RECT {
            left: text_left,
            top: box_rect.top,
            right: box_rect.right - self.scale(8),
            bottom: box_rect.bottom,
        };
        self.label_ellipsis(
            hdc,
            &text,
            text_left,
            middle - self.text_height(hdc) / 2,
            if empty {
                self.theme.muted
            } else {
                self.theme.text
            },
            inside,
        );
        if focused && self.caret_on {
            let caret_x = if empty {
                text_left
            } else {
                (text_left + self.text_width(hdc, &self.commit_message)).min(inside.right)
            };
            let half = self.scale(8);
            Self::fill(
                hdc,
                RECT {
                    left: caret_x,
                    top: middle - half,
                    right: caret_x + 1,
                    bottom: middle + half,
                },
                self.theme.text,
            );
        }
    }

    fn paint_commit_button(&self, hdc: HDC, layout: &GitLayout) {
        let primary = self.git_primary();
        let ready = match primary {
            GitPrimary::Busy => false,
            GitPrimary::Commit { ready } => ready,
            GitPrimary::Push(_) | GitPrimary::Pull(_) | GitPrimary::Initialize => true,
        };
        let (fill, edge) = if ready {
            (
                ui(READY_FILL.0, READY_FILL.1, READY_FILL.2),
                ui(READY_EDGE.0, READY_EDGE.1, READY_EDGE.2),
            )
        } else {
            (self.theme.active_bg, self.theme.edge)
        };
        let whole = RECT {
            right: layout.drop.right,
            ..layout.primary
        };
        let radius = self.scale(4);
        self.panel_card(hdc, whole, radius, edge, fill);
        // The half under the mouse lights up a little.
        for button in [GitButton::Primary, GitButton::Drop] {
            if self.hot == Some(Hot::Git(GitHot::Button(button))) {
                let rect = layout.button(button);
                let lit = blend(fill, self.theme.text, 0.1);
                Self::rounded_fill(
                    hdc,
                    RECT {
                        left: rect.left + 1,
                        top: rect.top + 1,
                        right: rect.right - 1,
                        bottom: rect.bottom - 1,
                    },
                    radius - 1,
                    self.hot_color(fill, lit),
                );
            }
        }
        Self::fill(
            hdc,
            RECT {
                left: layout.drop.left,
                top: layout.drop.top + 1,
                right: layout.drop.left + 1,
                bottom: layout.drop.bottom - 1,
            },
            edge,
        );
        let color = if ready {
            self.theme.text
        } else {
            self.theme.muted
        };
        let commits = |count: usize| if count == 1 { "commit" } else { "commits" };
        let (glyph, label) = match primary {
            GitPrimary::Busy => (None, "Working...".to_owned()),
            GitPrimary::Commit { .. } => (
                Some(DebugGlyph::Check),
                match self.git_commit_file_count() {
                    0 => "Commit".to_owned(),
                    1 => "Commit 1 file".to_owned(),
                    count => format!("Commit {count} files"),
                },
            ),
            GitPrimary::Push(count) => (
                Some(DebugGlyph::ArrowUp),
                format!("Push {count} {}", commits(count)),
            ),
            GitPrimary::Pull(count) => (
                Some(DebugGlyph::ArrowDown),
                format!("Pull {count} {}", commits(count)),
            ),
            GitPrimary::Initialize => {
                (Some(DebugGlyph::Branch), "Initialize Repository".to_owned())
            }
        };
        let size = self.scale(16);
        let gap = self.scale(6);
        let text_width = self.text_width(hdc, &label);
        let width = text_width + glyph.map_or(0, |_| size + gap);
        let rect = layout.primary;
        let middle = (rect.top + rect.bottom) / 2;
        let mut x = (rect.left + rect.right - width) / 2;
        if let Some(glyph) = glyph {
            self.icons
                .draw_glyph(hdc, glyph, color, x, middle - size / 2, size);
            x += size + gap;
        }
        self.label_mid(hdc, &label, x, middle, color, rect);
        self.glyph_in(hdc, DebugGlyph::ChevronDown, color, layout.drop, size);
    }

    /// The branch card: the branch, `→ upstream`, then at the right either
    /// its state ("Up to date", "conflicts"...) or ↓/↑ counts and one button.
    fn paint_git_branch(&self, hdc: HDC, layout: &GitLayout, clip: RECT) {
        let rect = layout.branch;
        self.panel_card(
            hdc,
            rect,
            self.scale(4),
            self.theme.edge,
            blend(self.theme.sidebar_bg, self.theme.active_bg, 0.5),
        );
        let middle = (rect.top + rect.bottom) / 2;
        let size = self.scale(16);
        let icon_left = rect.left + self.scale(8);
        self.icons.draw_glyph(
            hdc,
            DebugGlyph::Branch,
            self.theme.blue,
            icon_left,
            middle - size / 2,
            size,
        );
        let name_left = icon_left + size + self.scale(6);
        let top = middle - self.text_height(hdc) / 2;
        let Some(branch) = self.workspace_branch.as_deref() else {
            let limit = RECT {
                right: rect.right - self.scale(8),
                ..clip
            };
            self.label_mid(
                hdc,
                if self.git_absent == Some(super::super::git::GitAbsent::NoGit) {
                    "Git not installed"
                } else {
                    "No repository"
                },
                name_left,
                middle,
                self.theme.muted,
                limit,
            );
            return;
        };

        // The right end first, so the names know how much room is left.
        let mut right_edge = rect.right - self.scale(8);
        let sync = self.git_sync_action();
        if let Some((_, label)) = sync {
            let button = layout.sync;
            let hot = self.hot == Some(Hot::Git(GitHot::Button(GitButton::Sync)));
            let fill = ui(READY_FILL.0, READY_FILL.1, READY_FILL.2);
            let fill = if hot {
                self.hot_color(fill, blend(fill, self.theme.text, 0.12))
            } else {
                fill
            };
            Self::rounded_fill(hdc, button, self.scale(3), fill);
            let width = self.text_width(hdc, label);
            self.label_mid(
                hdc,
                label,
                (button.left + button.right - width) / 2,
                middle,
                self.theme.text,
                button,
            );
            right_edge = button.left - self.scale(6);
            // ↓ behind and ↑ ahead, right to left.
            let arrow = self.scale(12);
            for (count, glyph, color) in [
                (self.git_ahead, DebugGlyph::ArrowUp, self.theme.warning),
                (self.git_behind, DebugGlyph::ArrowDown, self.theme.blue),
            ] {
                if count == 0 {
                    continue;
                }
                let text = count.to_string();
                let text_left = right_edge - self.text_width(hdc, &text);
                self.label_mid(hdc, &text, text_left, middle, color, clip);
                let glyph_left = text_left - arrow - self.scale(1);
                self.icons
                    .draw_glyph(hdc, glyph, color, glyph_left, middle - arrow / 2, arrow);
                right_edge = glyph_left - self.scale(6);
            }
        } else {
            let (glyph, state, color) = if self.git_conflicted {
                (None, "conflicts", self.theme.error)
            } else if self.git_detached {
                (None, "detached", self.theme.muted)
            } else if self.git_remotes.is_empty() {
                (None, "no remote", self.theme.muted)
            } else {
                (Some(DebugGlyph::Check), "Up to date", self.theme.green)
            };
            let text_left = right_edge - self.text_width(hdc, state);
            self.label_mid(hdc, state, text_left, middle, color, clip);
            right_edge = text_left - self.scale(4);
            if let Some(glyph) = glyph {
                let check = self.scale(13);
                right_edge -= check;
                self.icons
                    .draw_glyph(hdc, glyph, color, right_edge, middle - check / 2, check);
            }
            right_edge -= self.scale(8);
        }

        let limit = RECT {
            right: right_edge,
            ..clip
        };
        let name_width = self.text_width(hdc, branch);
        self.label_ellipsis(hdc, branch, name_left, top, self.theme.text, limit);
        let upstream = match self.git_upstream.as_deref() {
            Some(upstream) => format!("\u{2192} {upstream}"),
            None if sync.is_some() => "not published".to_owned(),
            None => String::new(),
        };
        let upstream_left = name_left + name_width + self.scale(6);
        if !upstream.is_empty() && upstream_left < right_edge - self.scale(16) {
            self.label_ellipsis(hdc, &upstream, upstream_left, top, self.theme.muted, limit);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_git_header(
        &self,
        hdc: HDC,
        rect: RECT,
        title: &str,
        count: usize,
        section: GitSection,
        hot: bool,
        clip: RECT,
    ) {
        let middle = (rect.top + rect.bottom) / 2;
        let collapsed = self.git_section_collapsed(section);
        self.chevron(hdc, rect.left + self.scale(12), middle, !collapsed);
        let title_left = rect.left + self.scale(22);
        self.label_mid(
            hdc,
            title,
            title_left,
            middle,
            blend(self.theme.muted, self.theme.text, 0.35),
            clip,
        );
        let count_text = count.to_string();
        let count_width = self.text_width(hdc, &count_text);
        let pill_left = title_left + self.text_width(hdc, title) + self.scale(6);
        let pill_height = self.scale(16);
        let pill = RECT {
            left: pill_left,
            top: middle - pill_height / 2,
            right: pill_left + (count_width + self.scale(10)).max(self.scale(18)),
            bottom: middle - pill_height / 2 + pill_height,
        };
        Self::rounded_fill(hdc, pill, pill_height, self.theme.edge);
        self.label_mid(
            hdc,
            &count_text,
            (pill.left + pill.right - count_width) / 2,
            middle,
            self.theme.text,
            pill,
        );
        // History's file button stays lit while it shows one file.
        let one_file = section == GitSection::History && self.git_history_query.path.is_some();
        if hot || one_file {
            for (hit, glyph, button) in self.git_header_actions(rect.right, rect, section) {
                let lit = one_file && matches!(hit, GitHit::FileHistory);
                if lit {
                    Self::rounded_fill(hdc, button, self.scale(4), self.theme.select_bg);
                }
                let color = if lit {
                    self.theme.text
                } else {
                    self.theme.muted
                };
                self.glyph_in(hdc, glyph, color, button, self.scale(16));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_git_change(
        &self,
        hdc: HDC,
        rect: RECT,
        change: &Change,
        staged: bool,
        highlighted: bool,
        hot: bool,
        selected: bool,
    ) {
        if highlighted {
            Self::fill(hdc, rect, self.theme.select_bg);
        } else if hot {
            Self::fill(hdc, rect, self.git_hover_fill());
        }
        let middle = (rect.top + rect.bottom) / 2;
        let actions = self.git_row_actions(rect.right, rect, change, staged);

        // The status as one letter, coloured by the kind of change.
        let (letter, color) = if change.unmerged {
            ("!", self.theme.orange)
        } else if change.untracked {
            ("U", self.theme.green)
        } else {
            match change.label() {
                "Added" => ("A", self.theme.green),
                "Deleted" => ("D", self.theme.error),
                "Renamed" => ("R", self.theme.blue),
                "Copied" => ("C", self.theme.blue),
                "Type change" => ("T", self.theme.blue),
                "Conflicted" => ("!", self.theme.orange),
                _ => ("M", self.theme.warning),
            }
        };
        let letter_width = self.text_width(hdc, letter);
        self.label_mid(
            hdc,
            letter,
            actions.letter.left + (self.scale(LETTER_WIDTH) - letter_width) / 2,
            middle,
            color,
            actions.letter,
        );

        // Buttons on the row under the mouse and on the keyboard's row.
        let mut text_right = actions.letter.left - self.scale(6);
        if hot || selected {
            let busy = if self.git_busy {
                self.theme.edge
            } else {
                self.theme.muted
            };
            let size = self.scale(16);
            let toggle = if staged {
                DebugGlyph::Minus
            } else {
                DebugGlyph::Plus
            };
            self.glyph_in(hdc, toggle, busy, actions.toggle, size);
            text_right = actions.toggle.left;
            if let Some(discard) = actions.discard {
                self.glyph_in(hdc, DebugGlyph::Discard, busy, discard, size);
                text_right = discard.left;
            }
            if let Some(open) = actions.open {
                self.glyph_in(hdc, DebugGlyph::OpenFile, self.theme.muted, open, size);
                text_right = open.left;
            }
            text_right -= self.scale(4);
        }

        let icon_left = rect.left + self.scale(ROW_INDENT);
        let size = self.scale(16);
        let use_theme = self.has_extension("material-icon-theme");
        if !self.icons.draw_for_path(
            hdc,
            &change.path,
            false,
            false,
            use_theme,
            icon_left,
            middle - size / 2,
            size,
        ) {
            self.draw_vector_file(hdc, &change.path, icon_left, middle - size / 2, size);
        }

        // The file's name first, then its folder, dimmed.
        let full = change.path.to_string_lossy().replace('\\', "/");
        let (folder, name) = match full.rsplit_once('/') {
            Some((folder, name)) => (folder, name),
            None => ("", full.as_str()),
        };
        let name_left = icon_left + size + self.scale(6);
        let top = middle - self.text_height(hdc) / 2;
        let deleted = letter == "D";
        let name_color = if deleted {
            self.theme.muted
        } else {
            self.theme.text
        };
        let limit = RECT {
            right: text_right,
            ..rect
        };
        let name_width = self.text_width(hdc, name).min(text_right - name_left);
        self.label_ellipsis(hdc, name, name_left, top, name_color, limit);
        if deleted && name_width > 0 {
            Self::fill(
                hdc,
                RECT {
                    left: name_left,
                    top: middle,
                    right: name_left + name_width,
                    bottom: middle + 1,
                },
                self.theme.muted,
            );
        }
        let folder_left = name_left + name_width + self.scale(6);
        if !folder.is_empty() && folder_left < text_right - self.scale(16) {
            self.label_ellipsis(hdc, folder, folder_left, top, self.theme.muted, limit);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_git_commit(
        &self,
        hdc: HDC,
        rect: RECT,
        entry: &CommitEntry,
        look: CommitLook,
        selected: bool,
        hot: bool,
        now: i64,
        clip: RECT,
    ) {
        let background = if selected {
            self.theme.select_bg
        } else if hot {
            self.git_hover_fill()
        } else {
            self.theme.sidebar_bg
        };
        if selected || hot {
            Self::fill(hdc, rect, background);
        }
        let middle = (rect.top + rect.bottom) / 2;
        // The graph: one line through every commit and a dot on each. The
        // newest gets a violet ring; one not pushed yet, a hollow amber dot;
        // one waiting on the remote, a hollow green one; a merge, a ring
        // round its dot.
        let lane = rect.left + self.scale(ROW_INDENT);
        let width = self.scale(2);
        Self::fill(
            hdc,
            RECT {
                left: lane - width / 2,
                top: if look.newest { middle } else { rect.top },
                right: lane - width / 2 + width,
                bottom: rect.bottom,
            },
            self.git_lane_color(),
        );
        let dot = |size: i32, color: u32| {
            let size = self.scale(size);
            self.icons.draw_glyph(
                hdc,
                DebugGlyph::GutterDot,
                color,
                lane - size / 2,
                middle - size / 2,
                size,
            );
        };
        let plain = blend(self.theme.blue, self.theme.muted, 0.45);
        if look.newest {
            dot(13, background);
            dot(11, self.theme.violet);
            dot(6, background);
        } else if look.incoming {
            dot(9, self.theme.green);
            dot(5, background);
        } else if look.outgoing {
            dot(9, self.theme.warning);
            dot(5, background);
        } else if entry.merge {
            dot(11, plain);
            dot(7, background);
            dot(5, plain);
        } else if selected {
            dot(8, self.theme.text);
        } else {
            dot(8, plain);
        }

        let mut x = rect.left + self.scale(30);
        if look.open {
            self.chevron(hdc, x + self.scale(2), middle, true);
            x += self.scale(12);
        }
        // Its age at the right; its hash instead under the mouse.
        let side = if hot {
            entry.oid.clone()
        } else {
            workflow::short_age(entry.time, now)
        };
        let side_width = self.text_width(hdc, &side);
        let side_left = rect.right - self.scale(8) - side_width;
        let side_color = if selected {
            self.theme.text
        } else {
            self.theme.muted
        };
        self.label_mid(hdc, &side, side_left, middle, side_color, clip);
        let mut text_right = side_left - self.scale(8);
        // Branch labels as small chips before the age, right to left, each
        // at most 78 px. Tags are the release line above the row, and the
        // checked-out branch is named on the branch card.
        let height = self.scale(16);
        for git_ref in entry.refs.iter().filter(|git_ref| {
            matches!(
                git_ref.kind,
                workflow::RefKind::Local | workflow::RefKind::Remote
            )
        }) {
            let (ink, edge, fill) = match git_ref.kind {
                workflow::RefKind::Local => (
                    blend(self.theme.blue, self.theme.text, 0.45),
                    blend(self.theme.sidebar_bg, self.theme.blue, 0.45),
                    blend(background, self.theme.blue, 0.12),
                ),
                _ => (
                    self.theme.muted,
                    blend(self.theme.sidebar_bg, self.theme.muted, 0.35),
                    background,
                ),
            };
            let mark = if git_ref.synced { self.scale(13) } else { 0 };
            let width =
                (self.text_width(hdc, &git_ref.name) + self.scale(10) + mark).min(self.scale(78));
            // Keep room for some of the subject.
            if text_right - width < x + self.scale(60) {
                break;
            }
            let pill = RECT {
                left: text_right - width,
                top: middle - height / 2,
                right: text_right,
                bottom: middle - height / 2 + height,
            };
            let radius = self.scale(3);
            Self::rounded_fill(hdc, pill, radius, edge);
            Self::rounded_fill(
                hdc,
                RECT {
                    left: pill.left + 1,
                    top: pill.top + 1,
                    right: pill.right - 1,
                    bottom: pill.bottom - 1,
                },
                radius,
                fill,
            );
            self.label_ellipsis(
                hdc,
                &git_ref.name,
                pill.left + self.scale(5),
                middle - self.text_height(hdc) / 2,
                ink,
                RECT {
                    right: pill.right - self.scale(4) - mark,
                    ..pill
                },
            );
            if git_ref.synced {
                self.label_mid(
                    hdc,
                    "\u{2601}",
                    pill.right - mark - self.scale(2),
                    middle,
                    ink,
                    pill,
                );
            }
            text_right = pill.left - self.scale(6);
        }
        // "feat(ai):" dimmed, so the eye lands on what changed.
        let limit = RECT {
            right: text_right,
            ..rect
        };
        let top = middle - self.text_height(hdc) / 2;
        let ink = if look.incoming {
            blend(self.theme.text, self.theme.green, 0.25)
        } else {
            self.theme.text
        };
        let mut subject_left = x + self.scale(2);
        let mut subject = entry.subject.as_str();
        if let Some(split) = conventional_prefix(subject) {
            let (prefix, rest) = subject.split_at(split);
            let dim = if selected {
                blend(self.theme.text, background, 0.4)
            } else {
                blend(self.theme.muted, background, 0.3)
            };
            self.label_ellipsis(hdc, prefix, subject_left, top, dim, limit);
            subject_left += self.text_width(hdc, prefix);
            subject = rest;
        }
        if subject_left < text_right {
            self.label_ellipsis(hdc, subject, subject_left, top, ink, limit);
        }
    }

    fn git_lane_color(&self) -> u32 {
        blend(self.theme.edge, self.theme.muted, 0.45)
    }

    /// A tag's line above its commit: a hollow diamond on the graph, the
    /// tag's name, a rule, and the commit's age.
    fn paint_git_release(&self, hdc: HDC, rect: RECT, name: &str, time: i64, now: i64, clip: RECT) {
        self.paint_git_lane(hdc, rect, false);
        let middle = (rect.top + rect.bottom) / 2;
        let lane = rect.left + self.scale(ROW_INDENT);
        for (size, color) in [(12, self.theme.warning), (8, self.theme.sidebar_bg)] {
            let size = self.scale(size);
            self.icons.draw_glyph(
                hdc,
                DebugGlyph::Diamond,
                color,
                lane - size / 2,
                middle - size / 2,
                size,
            );
        }
        let text_left = rect.left + self.scale(32);
        let age = match workflow::short_age(time, now) {
            _ if time <= 0 => String::new(),
            age if age.chars().all(|c| c.is_alphabetic()) => age,
            age => format!("{age} ago"),
        };
        let age_left = rect.right - self.scale(8) - self.text_width(hdc, &age);
        let faded = blend(self.theme.warning, self.theme.sidebar_bg, 0.35);
        self.label_mid(hdc, &age, age_left, middle, faded, clip);
        self.label_ellipsis(
            hdc,
            name,
            text_left,
            middle - self.text_height(hdc) / 2,
            self.theme.warning,
            RECT {
                right: age_left - self.scale(8),
                ..rect
            },
        );
        let line_left = text_left + self.text_width(hdc, name) + self.scale(8);
        let line_right = age_left - self.scale(8);
        if line_left < line_right {
            Self::fill(
                hdc,
                RECT {
                    left: line_left,
                    top: middle,
                    right: line_right,
                    bottom: middle + 1,
                },
                blend(self.theme.sidebar_bg, self.theme.warning, 0.18),
            );
        }
    }

    /// The lane's line through a row under an opened commit.
    fn paint_git_lane(&self, hdc: HDC, rect: RECT, _end: bool) {
        let lane = rect.left + self.scale(ROW_INDENT);
        let width = self.scale(2);
        Self::fill(
            hdc,
            RECT {
                left: lane - width / 2,
                top: rect.top,
                right: lane - width / 2 + width,
                bottom: rect.bottom,
            },
            self.git_lane_color(),
        );
    }

    /// A file an opened commit changed: its icon, name, folder, + and −
    /// line counts and status letter.
    fn paint_git_commit_file(
        &self,
        hdc: HDC,
        rect: RECT,
        file: &workflow::CommitFile,
        highlighted: bool,
        hot: bool,
        clip: RECT,
    ) {
        if highlighted {
            Self::fill(hdc, rect, self.theme.select_bg);
        } else if hot {
            Self::fill(hdc, rect, self.git_hover_fill());
        }
        self.paint_git_lane(hdc, rect, false);
        let middle = (rect.top + rect.bottom) / 2;
        let (letter, color) = match file.status {
            'A' => ("A", self.theme.green),
            'D' => ("D", self.theme.error),
            'R' => ("R", self.theme.blue),
            'C' => ("C", self.theme.blue),
            'T' => ("T", self.theme.blue),
            _ => ("M", self.theme.warning),
        };
        let letter_right = rect.right - self.scale(8);
        let letter_left = letter_right - self.scale(LETTER_WIDTH);
        let letter_width = self.text_width(hdc, letter);
        self.label_mid(
            hdc,
            letter,
            letter_left + (self.scale(LETTER_WIDTH) - letter_width) / 2,
            middle,
            color,
            clip,
        );
        // + and −, right aligned before the letter; "binary" without counts.
        let mut right = letter_left - self.scale(4);
        let counts: Vec<(String, u32)> = match (file.added, file.removed) {
            (Some(added), Some(removed)) => vec![
                (format!("\u{2212}{removed}"), self.theme.error),
                (format!("+{added}"), self.theme.green),
            ],
            _ => vec![("binary".into(), self.theme.muted)],
        };
        for (text, color) in counts {
            let width = self.text_width(hdc, &text);
            right -= width;
            self.label_mid(hdc, &text, right, middle, color, clip);
            right -= self.scale(5);
        }
        let text_right = right - self.scale(4);

        let icon_left = rect.left + self.scale(ROW_INDENT + 30);
        let size = self.scale(16);
        let use_theme = self.has_extension("material-icon-theme");
        if !self.icons.draw_for_path(
            hdc,
            &file.path,
            false,
            false,
            use_theme,
            icon_left,
            middle - size / 2,
            size,
        ) {
            self.draw_vector_file(hdc, &file.path, icon_left, middle - size / 2, size);
        }
        let full = file.path.to_string_lossy().replace('\\', "/");
        let (folder, name) = match full.rsplit_once('/') {
            Some((folder, name)) => (folder, name),
            None => ("", full.as_str()),
        };
        let name_left = icon_left + size + self.scale(6);
        let top = middle - self.text_height(hdc) / 2;
        let limit = RECT {
            right: text_right,
            ..rect
        };
        let name_color = if letter == "D" {
            self.theme.muted
        } else {
            self.theme.text
        };
        let name_width = self.text_width(hdc, name).min(text_right - name_left);
        self.label_ellipsis(hdc, name, name_left, top, name_color, limit);
        let folder_left = name_left + name_width + self.scale(6);
        if !folder.is_empty() && folder_left < text_right - self.scale(16) {
            self.label_ellipsis(hdc, folder, folder_left, top, self.theme.muted, limit);
        }
    }

    /// The hover card beside a commit (git_history.rs), over the editor.
    pub(in crate::windows_app) fn paint_git_card(&self, hdc: HDC, hwnd: HWND) {
        let Some((card, lines)) = self.git_card_layout(hwnd) else {
            return;
        };
        let s = |value: i32| self.scale(value);
        self.panel_card(hdc, card, s(6), self.theme.edge, self.theme.sidebar_bg);
        let mut top = card.top + s(8);
        let inner = RECT {
            left: card.left + s(12),
            top: card.top,
            right: card.right - s(12),
            bottom: card.bottom,
        };
        unsafe {
            let old = SelectObject(hdc, self.ui_font);
            let height = self.text_height(hdc);
            for (text, color) in &lines {
                self.label_ellipsis(
                    hdc,
                    text,
                    inner.left,
                    top + (s(18) - height) / 2,
                    *color,
                    inner,
                );
                top += s(18);
            }
            SelectObject(hdc, old);
        }
    }

    fn paint_git_scrollbar(
        &self,
        hdc: HDC,
        layout: &GitLayout,
        rows: &[GitRow],
        right: i32,
        editor_bottom: i32,
    ) {
        let total: i32 = rows.iter().map(|row| self.scale(row.height())).sum();
        let viewport = (editor_bottom - layout.list_top).max(1);
        if total <= viewport || rows.is_empty() {
            return;
        }
        let track = RECT {
            left: right - self.scale(5),
            top: layout.list_top + self.scale(2),
            right: right - self.scale(1),
            bottom: editor_bottom - self.scale(2),
        };
        let track_height = (track.bottom - track.top).max(1);
        let thumb_height = ((track_height as i64 * viewport as i64) / total as i64)
            .max(self.scale(24) as i64) as i32;
        let max_first = rows
            .len()
            .saturating_sub(self.git_visible_rows_from_height(viewport));
        let travel = (track_height - thumb_height).max(0);
        let offset = if max_first == 0 {
            0
        } else {
            travel * self.panel_first.min(max_first) as i32 / max_first as i32
        };
        Self::rounded_fill(
            hdc,
            RECT {
                left: track.left,
                top: track.top + offset,
                right: track.right,
                bottom: track.top + offset + thumb_height,
            },
            self.scale(2),
            blend(self.theme.edge, self.theme.muted, 0.3),
        );
    }

    fn git_visible_rows_from_height(&self, height: i32) -> usize {
        (height / self.scale(EXPLORER_ROW).max(1)).max(1) as usize
    }
}

/// Where a Conventional Commits prefix ("feat(ai): ", "fix!: ") ends, space
/// included, when the subject starts with one.
fn conventional_prefix(subject: &str) -> Option<usize> {
    let colon = subject.find(": ")?;
    let head = &subject[..colon];
    let kind = head.split('(').next()?.trim_end_matches('!');
    let scope_ok = match head.find('(') {
        Some(open) => head.trim_end_matches('!').ends_with(')') && open > 0,
        None => true,
    };
    let word = !kind.is_empty() && kind.len() <= 12 && kind.chars().all(|c| c.is_ascii_lowercase());
    (word && scope_ok && !head.contains(' ')).then_some(colon + 2)
}

#[cfg(test)]
mod tests {
    use super::conventional_prefix;

    #[test]
    fn finds_conventional_prefixes() {
        assert_eq!(conventional_prefix("feat(ai): queue questions"), Some(10));
        assert_eq!(conventional_prefix("fix: a bug"), Some(5));
        assert_eq!(conventional_prefix("feat!: breaking"), Some(7));
        assert_eq!(conventional_prefix("Updated session notes"), None);
        assert_eq!(conventional_prefix("Merge branch 'x': y"), None);
        assert_eq!(conventional_prefix("WIP: stuff"), None);
    }
}
