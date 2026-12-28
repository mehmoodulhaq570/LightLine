// The Extensions panel's layout, rows, clicks and hover
// (design/extensions-design.html). Painting is in render/extensions.rs; both
// use `extensions_layout` and `extension_rows`, so what's drawn is clicked.

use super::app::{
    Extension, ExtensionCategory, ExtensionIcon, ExtensionInstallKind, ExtensionUpdateBatch,
    ScannedExtension,
};
use super::render::blend;
use super::*;

// In logical pixels from the top of the panel's 40 px header.
const SEARCH_TOP: i32 = 48;
const SEARCH_HEIGHT: i32 = 28;
const CHIP_HEIGHT: i32 = 22;
pub(super) const EXTENSION_ROW: i32 = 62;
pub(super) const LIST_ROW: i32 = EXPLORER_ROW;
pub(super) const EXTENSION_INDENT: i32 = 20;

/// The panel's buttons outside the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtensionsButton {
    /// Refresh (re-read the registry) and ··· in the header.
    Refresh,
    More,
    /// The search box's right-hand button: ✕ with a query, the funnel without.
    SearchAction,
    /// A filter chip, by its index in `ExtensionsFilter::PILLS`.
    Chip(usize),
}

/// What the mouse is over in the panel, for hover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtensionsHot {
    Button(ExtensionsButton),
    Row(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ExtensionsSection {
    Installed,
    /// LightLine's list's recommended entries (or, with a chip on, every
    /// listed entry of that kind).
    Recommended,
    /// Search results on LightLine's list.
    Listed,
    /// Every other search result: the Zed registry.
    Marketplace,
    InUse,
}

impl ExtensionsSection {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Installed => "INSTALLED",
            Self::Recommended => "RECOMMENDED",
            Self::Listed => "LIGHTLINE LIST",
            Self::Marketplace => "ZED REGISTRY",
            Self::InUse => "IN USE",
        }
    }

    /// Its slot in `App::extension_sections_collapsed`.
    pub(super) fn slot(self) -> usize {
        match self {
            Self::Installed => 0,
            Self::Recommended | Self::Marketplace => 1,
            Self::InUse => 2,
            Self::Listed => 3,
        }
    }
}

/// One line of the panel's list: a 62 px extension or a 22 px line.
pub(super) enum ExtensionRow {
    Header {
        section: ExtensionsSection,
        count: usize,
        /// Right-aligned and dimmed: "3 results", "Themes".
        note: String,
        /// INSTALLED: how many of its rows have an update, said in blue
        /// instead of the note.
        updates: usize,
    },
    /// An extension, by its index in `App::extensions`.
    Extension(usize),
    /// What's in use: 0 formatting, 1 file icons, 2 color theme.
    InUse(usize),
    /// A muted line of explanation.
    Note(String),
}

impl ExtensionRow {
    pub(super) fn height(&self) -> i32 {
        match self {
            Self::Extension(_) => EXTENSION_ROW,
            _ => LIST_ROW,
        }
    }
}

pub(super) struct ExtensionsLayout {
    pub refresh: RECT,
    pub more: RECT,
    pub search: RECT,
    pub search_action: RECT,
    pub chips: Vec<RECT>,
    pub divider: i32,
    pub list_top: i32,
}

/// A part of line 3 on a row whose server is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SetupPiece {
    Kind,
    Dot,
    Missing,
    Busy,
    Link,
}

/// Line 3 of such a row: each piece's text, left edge and right limit,
/// and where "Set up" is.
pub(super) type SetupLine = (Vec<(String, i32, i32, SetupPiece)>, Option<RECT>);

pub(super) enum ExtensionsHit {
    Button(ExtensionsButton),
    Search,
    Header(ExtensionsSection),
    /// Install, Update, Uninstall or (Prettier) turn off.
    Action(usize),
    /// The INSTALLED header's "Update all".
    UpdateAll,
    /// "Set up" on a row whose server is missing (server_setup.rs).
    SetUp(usize),
    ColorTheme,
    Nothing,
}

fn contains(rect: &RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

impl App {
    fn searching_extensions(&self) -> bool {
        !self.extensions_query.trim().is_empty()
    }

    pub(super) fn extensions_layout(
        &self,
        left: i32,
        right: i32,
        hdc: Option<HDC>,
    ) -> ExtensionsLayout {
        let s = |value: i32| self.scale(value);
        let header = |offset: i32| RECT {
            left: right - s(offset),
            top: s(SIDE_SHIFT),
            right: right - s(offset) + s(22),
            bottom: s(40),
        };
        let search = RECT {
            left: left + s(12),
            top: s(SEARCH_TOP),
            right: right - s(12),
            bottom: s(SEARCH_TOP + SEARCH_HEIGHT),
        };
        let search_action = RECT {
            left: search.right - s(25),
            top: search.top + s(3),
            right: search.right - s(3),
            bottom: search.bottom - s(3),
        };
        let mut chips = Vec::new();
        let mut bottom = search.bottom;
        if !self.searching_extensions() {
            let mut top = search.bottom + s(6);
            let mut x = search.left;
            let widths = self.with_ui_dc(hdc, |hdc| {
                ExtensionsFilter::PILLS
                    .iter()
                    .map(|(_, label, _)| self.text_width(hdc, label))
                    .collect::<Vec<_>>()
            });
            for width in widths {
                // A chip that would run past the search box starts a new row.
                if x > search.left && x + width + s(18) > search.right {
                    x = search.left;
                    top += s(CHIP_HEIGHT) + s(4);
                }
                let rect = RECT {
                    left: x,
                    top,
                    right: x + width + s(18),
                    bottom: top + s(CHIP_HEIGHT),
                };
                x = rect.right + s(4);
                chips.push(rect);
            }
            bottom = top + s(CHIP_HEIGHT);
        }
        ExtensionsLayout {
            refresh: header(65),
            more: header(36),
            search,
            search_action,
            chips,
            divider: bottom + s(4),
            list_top: bottom + s(7),
        }
    }

    /// Runs `f` with `hdc`, or with a screen DC holding the UI font when
    /// there's none (hit testing outside a paint).
    pub(super) fn with_ui_dc<T>(&self, hdc: Option<HDC>, f: impl FnOnce(HDC) -> T) -> T {
        if let Some(hdc) = hdc {
            return f(hdc);
        }
        unsafe {
            let hdc = GetDC(null_mut());
            let old = GdiCanvas(hdc).swap_font(self.ui_font);
            let result = f(hdc);
            GdiCanvas(hdc).use_font(old);
            ReleaseDC(null_mut(), hdc);
            result
        }
    }

    fn extension_matches_filter(&self, ext: &Extension) -> bool {
        match self.extensions_filter {
            ExtensionsFilter::All => true,
            ExtensionsFilter::Themes => matches!(
                ext.category(),
                ExtensionCategory::IconTheme | ExtensionCategory::ColorTheme
            ),
            ExtensionsFilter::Snippets => ext.category() == ExtensionCategory::Snippets,
            ExtensionsFilter::Languages => ext.category() == ExtensionCategory::Language,
            ExtensionsFilter::Checkers => ext.category() == ExtensionCategory::Tool,
        }
    }

    /// The list model, built fresh so paint and hit-testing agree.
    pub(super) fn extension_rows(&self) -> Vec<ExtensionRow> {
        let mut rows = Vec::new();
        let collapsed =
            |section: ExtensionsSection| self.extension_sections_collapsed[section.slot()];
        if self.searching_extensions() {
            // LightLine's list first, in its order, then the rest.
            let (listed, matches): (Vec<usize>, Vec<usize>) = self
                .extensions
                .iter()
                .enumerate()
                .filter(|(_, ext)| self.extension_matches_query(ext))
                .map(|(index, _)| index)
                .partition(|&index| self.extensions[index].listed.is_some());
            let listed = self.in_list_order(listed);
            if !listed.is_empty() {
                rows.push(ExtensionRow::Header {
                    section: ExtensionsSection::Listed,
                    count: listed.len(),
                    note: "tested".into(),
                    updates: 0,
                });
                if !collapsed(ExtensionsSection::Listed) {
                    rows.extend(listed.into_iter().map(ExtensionRow::Extension));
                }
            }
            rows.push(ExtensionRow::Header {
                section: ExtensionsSection::Marketplace,
                count: matches.len(),
                note: "not tested".into(),
                updates: 0,
            });
            if !collapsed(ExtensionsSection::Marketplace) {
                if self.zed_registry_loading {
                    rows.push(ExtensionRow::Note(
                        "Searching the Zed registry\u{2026}".into(),
                    ));
                } else if self.zed_registry_failed && matches.is_empty() {
                    // Typing in the box asks for it again.
                    rows.push(ExtensionRow::Note(
                        "Couldn't reach the Zed registry.".into(),
                    ));
                    rows.push(ExtensionRow::Note(
                        "Search again once you're online.".into(),
                    ));
                } else if matches.is_empty() {
                    rows.push(ExtensionRow::Note(format!(
                        "No extensions match \"{}\"",
                        self.extensions_query.trim()
                    )));
                }
                rows.extend(matches.into_iter().map(ExtensionRow::Extension));
                rows.push(ExtensionRow::Note(String::new()));
                rows.push(ExtensionRow::Note(
                    "LightLine installs themes, snippets,".into(),
                ));
                rows.push(ExtensionRow::Note(
                    "checkers and Tree-sitter languages.".into(),
                ));
            }
            return rows;
        }

        let note = match self.extensions_filter {
            ExtensionsFilter::All => String::new(),
            ExtensionsFilter::Themes => "Themes".to_owned(),
            ExtensionsFilter::Snippets => "Snippets".to_owned(),
            ExtensionsFilter::Languages => "Languages".to_owned(),
            ExtensionsFilter::Checkers => "Checkers".to_owned(),
        };
        let installed: Vec<usize> = self
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, ext)| ext.installed && self.extension_matches_filter(ext))
            .map(|(index, _)| index)
            .collect();
        rows.push(ExtensionRow::Header {
            section: ExtensionsSection::Installed,
            count: installed.len(),
            note: note.clone(),
            updates: installed
                .iter()
                .filter(|&&index| self.extensions[index].has_update())
                .count(),
        });
        if !collapsed(ExtensionsSection::Installed) {
            if installed.is_empty() {
                rows.push(ExtensionRow::Note("Nothing installed yet.".into()));
            }
            rows.extend(installed.into_iter().map(ExtensionRow::Extension));
        }

        // All: the list's recommendations. A chip: everything on the list
        // of that kind.
        let all = self.extensions_filter == ExtensionsFilter::All;
        let recommended: Vec<usize> = self
            .extensions
            .iter()
            .enumerate()
            .filter(|(_, ext)| {
                ext.listed.is_some()
                    && !ext.installed
                    && (ext.recommended || !all)
                    && self.extension_matches_filter(ext)
            })
            .map(|(index, _)| index)
            .collect();
        let recommended = self.in_list_order(recommended);
        rows.push(ExtensionRow::Header {
            section: ExtensionsSection::Recommended,
            count: recommended.len(),
            note,
            updates: 0,
        });
        if !collapsed(ExtensionsSection::Recommended) {
            if recommended.is_empty() {
                // Empty because everything is installed, or because the
                // list has nothing of this kind.
                let any_installed = self.extensions.iter().any(|ext| {
                    ext.listed.is_some()
                        && ext.installed
                        && (ext.recommended || !all)
                        && self.extension_matches_filter(ext)
                });
                rows.push(ExtensionRow::Note(if any_installed {
                    "All of them are installed. Search for more.".into()
                } else {
                    "None on LightLine's list yet. Search for more.".into()
                }));
            }
            rows.extend(recommended.into_iter().map(ExtensionRow::Extension));
        }

        rows.push(ExtensionRow::Header {
            section: ExtensionsSection::InUse,
            count: 3,
            note: String::new(),
            updates: 0,
        });
        if !collapsed(ExtensionsSection::InUse) {
            rows.extend((0..3).map(ExtensionRow::InUse));
        }
        rows
    }

    /// `indices` sorted by their place in LightLine's list.
    fn in_list_order(&self, mut indices: Vec<usize>) -> Vec<usize> {
        indices.sort_by_key(|&index| self.extensions[index].listed);
        indices
    }

    /// Search matches, as `filtered_extensions` decided them.
    fn extension_matches_query(&self, ext: &Extension) -> bool {
        let q = self.extensions_query.trim().to_lowercase();
        let described = ext.category() != ExtensionCategory::Unknown;
        ext.id.to_lowercase().contains(&q)
            || ext.name.to_lowercase().contains(&q)
            || (described && ext.description.to_lowercase().contains(&q))
            || (described && ext.publisher.to_lowercase().contains(&q))
    }

    /// What an In Use row says: its name and what's in use.
    pub(super) fn in_use_row(&self, index: usize) -> (&'static str, String) {
        match index {
            0 if self.has_extension("prettier") && self.settings.prettier_enabled => {
                ("Formatting", "Prettier".into())
            }
            0 => ("Formatting", "Built-in formatter".into()),
            1 if self.has_extension("material-icon-theme") => {
                ("File icons", "Material Icon Theme".into())
            }
            1 => ("File icons", "Built-in icons".into()),
            _ => ("Color theme", self.color_theme_name()),
        }
    }

    /// Each row on screen with its rectangle, in the panel's coordinates.
    pub(super) fn extension_rows_on_screen(
        &self,
        rows: &[ExtensionRow],
        left: i32,
        right: i32,
        list_top: i32,
    ) -> Vec<(usize, RECT)> {
        let mut top = list_top;
        // A list that shrank under the scroll position still shows its end.
        let first = self.extensions_first.min(rows.len().saturating_sub(1));
        rows.iter()
            .enumerate()
            .skip(first)
            .map(|(index, row)| {
                let rect = RECT {
                    left,
                    top,
                    right,
                    bottom: top + self.scale(row.height()),
                };
                top = rect.bottom;
                (index, rect)
            })
            .collect()
    }

    /// The extension row's button: Install, Uninstall, Turn Off, or the
    /// installing note, right-aligned on its third line.
    /// Line 3 of an installed language or checker whose server is missing:
    /// "Language · no taplo · Set up", or "Language · setting up taplo…"
    /// while it downloads. It ends before the button the row shows under the
    /// pointer (the widest), so it doesn't move when the pointer comes to
    /// click "Set up". When it doesn't fit, the kind gives way, then the
    /// program's name is cut, so "Set up" always shows. Paint and clicks
    /// both use it.
    pub(super) fn setup_line(&self, hdc: HDC, rect: RECT, index: usize) -> Option<SetupLine> {
        let ext = self.extensions.get(index)?;
        if !ext.installed || ext.installing {
            return None;
        }
        let (server, command) = ext.missing_server.as_ref()?;
        let s = |value: i32| self.scale(value);
        let (button, _) = self.extension_action(hdc, rect, index, true);
        let right = button.left - s(8);
        let left = rect.left + s(EXTENSION_INDENT + 36) + s(10);
        GdiCanvas(hdc).use_font(self.small_font);
        let width = |text: &str| self.text_width(hdc, text);
        let gap = s(5);
        let kind = ext.category().label().to_string();
        let dot = "\u{00b7}".to_string();
        let tail = if self.tools_downloading.contains(server) {
            vec![(format!("setting up {command}\u{2026}"), SetupPiece::Busy)]
        } else {
            vec![
                (format!("no {command}"), SetupPiece::Missing),
                (dot.clone(), SetupPiece::Dot),
                ("Set up".to_string(), SetupPiece::Link),
            ]
        };
        let mut pieces: Vec<(String, SetupPiece)> = Vec::new();
        let tail_width: i32 = tail.iter().map(|(text, _)| width(text) + gap).sum();
        if width(&kind) + gap + width(&dot) + gap + tail_width - gap <= right - left {
            pieces.push((kind, SetupPiece::Kind));
            pieces.push((dot, SetupPiece::Dot));
        }
        pieces.extend(tail);
        // When it's still too wide, the program's name is cut so the link
        // keeps its place.
        let natural: i32 = pieces
            .iter()
            .map(|(text, _)| width(text) + gap)
            .sum::<i32>()
            - gap;
        let squeeze = (natural - (right - left)).max(0);
        let mut x = left;
        let mut placed = Vec::new();
        let mut link = None;
        for (text, piece) in pieces {
            let mut piece_width = width(&text);
            if matches!(piece, SetupPiece::Missing | SetupPiece::Busy) {
                piece_width = (piece_width - squeeze).max(s(20));
            }
            let piece_right = (x + piece_width).min(right);
            if piece == SetupPiece::Link {
                let top = rect.top + s(40);
                link = Some(RECT {
                    left: x - s(2),
                    top,
                    right: piece_right + s(2),
                    bottom: top + s(18),
                });
            }
            placed.push((text, x, piece_right, piece));
            x += piece_width + gap;
        }
        Some((placed, link))
    }

    pub(super) fn extension_action(
        &self,
        hdc: HDC,
        rect: RECT,
        index: usize,
        hot: bool,
    ) -> (RECT, &'static str) {
        let ext = &self.extensions[index];
        let label = if ext.installing {
            if ext.id == "prettier" {
                "Checking\u{2026}"
            } else if ext.installed {
                "Updating\u{2026}"
            } else {
                "Installing\u{2026}"
            }
        } else if !ext.installed
            && ext
                .failed
                .as_deref()
                .is_some_and(|failed| !failed.starts_with(super::app::UNSUPPORTED))
        {
            "Retry"
        } else if !ext.installed {
            "Install"
        } else if ext.has_update() {
            "Update"
        } else if !hot {
            ""
        } else if ext.id == "prettier" {
            "Turn Off"
        } else {
            "Uninstall"
        };
        let width = if label.is_empty() {
            self.scale(20)
        } else {
            self.text_width(hdc, label) + self.scale(18)
        };
        // Level with the third line (publisher · kind), below the description.
        let bottom = rect.top + self.scale(59);
        let right = rect.right - self.scale(10);
        (
            RECT {
                left: right - width,
                top: bottom - self.scale(18),
                right,
                bottom,
            },
            label,
        )
    }

    pub(super) fn extensions_hit(&self, x: i32, y: i32) -> ExtensionsHit {
        let (left, right) = (self.scale(RAIL), self.sidebar_right());
        let layout = self.extensions_layout(left, right, None);
        if let Some(button) = self.extensions_button_at(&layout, x, y) {
            return ExtensionsHit::Button(button);
        }
        if contains(&layout.search, x, y) {
            return ExtensionsHit::Search;
        }
        if y < layout.list_top {
            return ExtensionsHit::Nothing;
        }
        let rows = self.extension_rows();
        let Some((index, rect)) = self
            .extension_rows_on_screen(&rows, left, right, layout.list_top)
            .into_iter()
            .find(|(_, rect)| y >= rect.top && y < rect.bottom)
        else {
            return ExtensionsHit::Nothing;
        };
        match &rows[index] {
            ExtensionRow::Header {
                section, updates, ..
            } => {
                let link = self.with_ui_dc(None, |hdc| self.update_all_link(hdc, rect, *updates));
                if link.is_some_and(|link| contains(&link, x, y)) {
                    ExtensionsHit::UpdateAll
                } else {
                    ExtensionsHit::Header(*section)
                }
            }
            ExtensionRow::Extension(ext) => {
                let (button, link) = self.with_ui_dc(None, |hdc| {
                    let (button, _) = self.extension_action(hdc, rect, *ext, true);
                    let link = self.setup_line(hdc, rect, *ext).and_then(|(_, link)| link);
                    (button, link)
                });
                if contains(&button, x, y) {
                    ExtensionsHit::Action(*ext)
                } else if link.is_some_and(|link| contains(&link, x, y)) {
                    ExtensionsHit::SetUp(*ext)
                } else {
                    ExtensionsHit::Nothing
                }
            }
            ExtensionRow::InUse(2) => ExtensionsHit::ColorTheme,
            _ => ExtensionsHit::Nothing,
        }
    }

    fn extensions_button_at(
        &self,
        layout: &ExtensionsLayout,
        x: i32,
        y: i32,
    ) -> Option<ExtensionsButton> {
        if contains(&layout.refresh, x, y) {
            return Some(ExtensionsButton::Refresh);
        }
        if contains(&layout.more, x, y) {
            return Some(ExtensionsButton::More);
        }
        if contains(&layout.search_action, x, y) {
            return Some(ExtensionsButton::SearchAction);
        }
        layout
            .chips
            .iter()
            .position(|rect| contains(rect, x, y))
            .map(ExtensionsButton::Chip)
    }

    /// What's under the mouse at (x, y) in the panel's coordinates.
    pub(super) fn extensions_hot_at(&self, x: i32, y: i32) -> Option<ExtensionsHot> {
        let (left, right) = (self.scale(RAIL), self.sidebar_right());
        let layout = self.extensions_layout(left, right, None);
        if let Some(button) = self.extensions_button_at(&layout, x, y) {
            return Some(ExtensionsHot::Button(button));
        }
        if y < layout.list_top {
            return None;
        }
        let rows = self.extension_rows();
        self.extension_rows_on_screen(&rows, left, right, layout.list_top)
            .into_iter()
            .find(|(_, rect)| y >= rect.top && y < rect.bottom)
            .filter(|(index, _)| {
                matches!(
                    rows[*index],
                    ExtensionRow::Extension(_) | ExtensionRow::InUse(2)
                )
            })
            .map(|(index, _)| ExtensionsHot::Row(index))
    }

    /// Where `hot` is, in the panel's coordinates.
    pub(super) fn extensions_hot_rect(&self, hot: ExtensionsHot) -> Option<RECT> {
        let (left, right) = (self.scale(RAIL), self.sidebar_right());
        let layout = self.extensions_layout(left, right, None);
        match hot {
            ExtensionsHot::Button(ExtensionsButton::Refresh) => Some(layout.refresh),
            ExtensionsHot::Button(ExtensionsButton::More) => Some(layout.more),
            ExtensionsHot::Button(ExtensionsButton::SearchAction) => Some(layout.search_action),
            ExtensionsHot::Button(ExtensionsButton::Chip(index)) => {
                layout.chips.get(index).copied()
            }
            ExtensionsHot::Row(index) => {
                let rows = self.extension_rows();
                self.extension_rows_on_screen(&rows, left, right, layout.list_top)
                    .into_iter()
                    .find(|(row, _)| *row == index)
                    .map(|(_, rect)| rect)
            }
        }
    }

    pub(super) fn extensions_hot_row(&self) -> Option<usize> {
        match self.hot {
            Some(Hot::Extensions(ExtensionsHot::Row(index))) => Some(index),
            _ => None,
        }
    }

    /// The list changed or scrolled under a still mouse.
    pub(super) fn forget_extensions_hot_row(&mut self, hwnd: HWND) {
        if self.extensions_hot_row().is_some() {
            self.clear_hot(hwnd);
        }
    }

    /// How many 22 px rows fit below the filters (for the wheel's bound).
    pub(super) fn extensions_visible_rows(&self, hwnd: HWND) -> usize {
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let layout = self.extensions_layout(self.scale(RAIL), self.sidebar_right(), None);
        let available =
            (client.bottom - self.scale(STATUS) - self.side_origin() - layout.list_top).max(0);
        (available / self.scale(EXTENSION_ROW).max(1)).max(1) as usize
    }

    /// A click in the panel (panel coordinates).
    pub(super) fn extensions_panel_click(&mut self, hwnd: HWND, x: i32, y: i32) {
        let hit = self.extensions_hit(x, y);
        if !matches!(
            hit,
            ExtensionsHit::Search | ExtensionsHit::Button(ExtensionsButton::SearchAction)
        ) {
            self.extensions_search_active = false;
        }
        self.terminal_focus = false;
        match hit {
            ExtensionsHit::Button(button) => self.extensions_button_pressed(hwnd, button),
            ExtensionsHit::Search => {
                self.extensions_search_active = true;
                self.search_input = false;
                self.commit_focus = false;
                self.panel_focus = true;
                self.ensure_zed_registry_loaded();
            }
            ExtensionsHit::Header(section) => {
                let slot = section.slot();
                self.extension_sections_collapsed[slot] = !self.extension_sections_collapsed[slot];
            }
            ExtensionsHit::Action(index) => {
                let update = self
                    .extensions
                    .get(index)
                    .is_some_and(Extension::has_update);
                if update {
                    self.update_extensions(hwnd, vec![index]);
                } else if let Some(id) = self.extensions.get(index).map(|ext| ext.id.clone()) {
                    self.toggle_extension(hwnd, &id);
                }
                self.forget_extensions_hot_row(hwnd);
            }
            ExtensionsHit::UpdateAll => {
                let updates = self.extension_updates(true);
                self.update_extensions(hwnd, updates);
            }
            ExtensionsHit::SetUp(index) => {
                self.set_up_extension_server(hwnd, index);
                self.forget_extensions_hot_row(hwnd);
            }
            ExtensionsHit::ColorTheme => {
                let layout = self.extensions_layout(self.scale(RAIL), self.sidebar_right(), None);
                let rows = self.extension_rows();
                let row = self
                    .extension_rows_on_screen(
                        &rows,
                        self.scale(RAIL),
                        self.sidebar_right(),
                        layout.list_top,
                    )
                    .into_iter()
                    .find(|(index, _)| matches!(rows[*index], ExtensionRow::InUse(2)))
                    .map(|(_, rect)| rect);
                if let Some(row) = row {
                    let x = row.left + self.scale(EXTENSION_INDENT);
                    self.show_color_theme_menu(hwnd, x, row.bottom + self.side_origin());
                }
            }
            ExtensionsHit::Nothing => {}
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    fn extensions_button_pressed(&mut self, hwnd: HWND, button: ExtensionsButton) {
        match button {
            ExtensionsButton::Refresh => self.check_extension_updates(),
            ExtensionsButton::More => {
                let layout = self.extensions_layout(self.scale(RAIL), self.sidebar_right(), None);
                let origin = self.side_origin();
                self.toggle_extensions_menu(
                    hwnd,
                    RECT {
                        top: layout.more.top + origin,
                        bottom: layout.more.bottom + origin,
                        ..layout.more
                    },
                );
            }
            ExtensionsButton::SearchAction if self.searching_extensions() => {
                self.extensions_query.clear();
                self.extensions_first = 0;
            }
            ExtensionsButton::SearchAction => {
                // The funnel steps through the filters, like the chips.
                let index = ExtensionsFilter::PILLS
                    .iter()
                    .position(|(filter, _, _)| *filter == self.extensions_filter)
                    .unwrap_or(0);
                self.extensions_filter =
                    ExtensionsFilter::PILLS[(index + 1) % ExtensionsFilter::PILLS.len()].0;
                self.extensions_first = 0;
            }
            ExtensionsButton::Chip(index) => {
                if let Some((filter, _, _)) = ExtensionsFilter::PILLS.get(index) {
                    self.extensions_filter = *filter;
                    self.extensions_first = 0;
                }
            }
        }
        self.forget_extensions_hot_row(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Check for Updates (and the header's refresh): downloads Zed's
    /// registry and LightLine's list again, skipping the copies kept for 10
    /// minutes, and says what updates there are once both are in.
    pub(super) fn check_extension_updates(&mut self) {
        self.read_extension_list();
        if self.zed_registry_loading {
            return;
        }
        self.extension_updates_report = Some(true);
        self.status = "Checking for extension updates...".into();
        if !self.extensions_scanned {
            self.scan_installed_extensions();
        }
        self.load_extension_lists(true);
    }

    /// The installed extensions with an update, in the panel's order;
    /// `filtered` keeps only those the filter chip shows (the INSTALLED
    /// header's count).
    pub(super) fn extension_updates(&self, filtered: bool) -> Vec<usize> {
        self.extensions
            .iter()
            .enumerate()
            .filter(|(_, ext)| {
                ext.has_update() && (!filtered || self.extension_matches_filter(ext))
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Update and Update All: each update starts on its own worker and the
    /// installer takes them one at a time. Several share one status line.
    pub(super) fn update_extensions(&mut self, hwnd: HWND, indices: Vec<usize>) {
        let indices: Vec<usize> = indices
            .into_iter()
            .filter(|&index| {
                self.extensions
                    .get(index)
                    .is_some_and(|ext| ext.has_update() && !ext.installing)
            })
            .collect();
        if let [index] = indices[..]
            && self.extension_update_batch.is_none()
        {
            self.start_extension_install(hwnd, index);
            return;
        }
        if indices.is_empty() {
            return;
        }
        let ids: Vec<String> = indices
            .iter()
            .map(|&index| self.extensions[index].id.clone())
            .collect();
        for index in indices {
            self.start_extension_install(hwnd, index);
        }
        let batch = self
            .extension_update_batch
            .get_or_insert_with(ExtensionUpdateBatch::default);
        batch.total += ids.len();
        batch.pending.extend(ids);
        self.status = update_batch_status(batch);
        self.refresh(hwnd);
    }

    /// Takes in a finished update. False when `id` was an install, which
    /// the caller handles. After an update, whatever the extension was
    /// doing picks up again: the theme in use is applied again, icons and
    /// languages reload, snippets are read again and checkers restart.
    pub(super) fn extension_updated(
        &mut self,
        hwnd: HWND,
        id: &str,
        result: &Result<ExtensionInstallKind, String>,
    ) -> bool {
        let Some(ext) = self.extensions.iter_mut().find(|ext| ext.id == id) else {
            return false;
        };
        if !(ext.installing && ext.installed) {
            return false;
        }
        ext.installing = false;
        let name = ext.name.clone();
        let version = ext.version.clone();
        let language = ext.kind == Some(ExtensionCategory::Language);
        let mut status = match result {
            Ok(_) => format!("{name} updated to {version}"),
            // Windows keeps a loaded grammar's folder from being moved; the
            // old copy is still there and still works.
            Err(error) if language && held_by_windows(error) => {
                format!("{name} is in use. Restart LightLine, then update {name}")
            }
            Err(error) => format!("Could not update {name}: {error}"),
        };
        ext.failed = match result {
            Ok(_) => None,
            Err(error) if language && held_by_windows(error) => {
                Some("in use: restart LightLine, then update it".into())
            }
            Err(error) => Some(format!("update failed: {error}")),
        };
        if let Ok(kind) = result {
            self.forget_snippets();
            match kind {
                ExtensionInstallKind::IconTheme if id == "material-icon-theme" => {
                    self.icons = IconSet::new(self.dpi, self.zoom);
                }
                ExtensionInstallKind::ColorTheme(_)
                    if self.active_color_theme.as_deref() == Some(id) =>
                {
                    // The same variant, by name, in its new colors.
                    let wanted = self.settings.color_theme.clone().unwrap_or_default();
                    self.set_color_theme(hwnd, Some(wanted.clone()));
                    if self.active_color_theme.is_none() {
                        status = format!(
                            "{status}. \"{wanted}\" isn't in it any more, so {} is in use",
                            super::theme_picker::DEFAULT_THEME_NAME
                        );
                    }
                }
                ExtensionInstallKind::Languages { .. } => self.reload_extension_languages(),
                ExtensionInstallKind::Tools(_) => self.restart_tools(),
                _ => {}
            }
        }
        if let Some(batch) = &mut self.extension_update_batch
            && let Some(place) = batch.pending.iter().position(|pending| pending == id)
        {
            batch.pending.remove(place);
            if result.is_err() {
                batch.failed.push((name, status));
            }
            status = update_batch_status(batch);
            if batch.pending.is_empty() {
                self.extension_update_batch = None;
            }
        }
        self.status = status;
        self.scan_installed_extensions();
        self.refresh(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
        true
    }

    /// Says what updates there are, once both lists and the scan are in,
    /// if the panel's opening or Check for Updates asked.
    pub(super) fn report_extension_updates(&mut self) {
        let Some(asked) = self.extension_updates_report else {
            return;
        };
        if self.extension_lists_pending > 0 || self.extension_scan_pending {
            return;
        }
        self.extension_updates_report = None;
        let names: Vec<&str> = self
            .extension_updates(false)
            .into_iter()
            .map(|index| self.extensions[index].name.as_str())
            .collect();
        let status = match names.len() {
            0 if asked => "Extensions are up to date".to_owned(),
            0 => return,
            1 => format!("1 extension update: {}", names[0]),
            count => format!("{count} extension updates: {}", names.join(", ")),
        };
        self.status = status;
    }

    /// Where the INSTALLED header's "Update all" is, with two or more
    /// updates: the end of its right-hand label.
    pub(super) fn update_all_link(&self, hdc: HDC, rect: RECT, updates: usize) -> Option<RECT> {
        if updates < 2 {
            return None;
        }
        let right = rect.right - self.scale(10);
        Some(RECT {
            left: right - self.text_width(hdc, UPDATE_ALL),
            right,
            ..rect
        })
    }

    /// The ··· menu's Show Installed / Show Recommended: clears the search
    /// and filter and opens one section with the other shut.
    pub(super) fn show_extensions_section(&mut self, hwnd: HWND, section: ExtensionsSection) {
        self.extensions_query.clear();
        self.extensions_filter = ExtensionsFilter::All;
        self.extensions_first = 0;
        self.extension_sections_collapsed = match section {
            ExtensionsSection::Installed => [false, true, false, false],
            _ => [true, false, false, false],
        };
        self.forget_extensions_hot_row(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    pub(super) fn open_extensions_folder(&mut self) {
        let Some(dir) = workflow::extensions_dir() else {
            return;
        };
        // An empty folder is still somewhere to look.
        let _ = std::fs::create_dir_all(&dir);
        let path = display_path(&dir);
        std::thread::spawn(move || {
            let _ = std::process::Command::new("explorer").arg(path).spawn();
        });
    }

    /// Lists the installed extensions from disk, with their icons, on a
    /// worker: the first time the panel opens, and after an install or
    /// uninstall. Theme files are parsed there, never while painting.
    pub(super) fn scan_installed_extensions(&mut self) {
        self.extensions_scanned = true;
        let Some(dir) = workflow::extensions_dir() else {
            return;
        };
        self.extension_scan_pending = true;
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            tx.send(WorkerMessage::ExtensionsScanned(scan_installed(&dir)));
        });
    }

    /// Takes in a scan: installed extensions get their kind and icon, ones
    /// not listed yet are added, and ones no longer on disk are uninstalled.
    pub(super) fn apply_extension_scan(&mut self, hwnd: HWND, scanned: Vec<ScannedExtension>) {
        let found: Vec<&str> = scanned.iter().map(|ext| ext.id.as_str()).collect();
        for ext in &mut self.extensions {
            // Prettier isn't a folder; it's found on PATH instead.
            if ext.id != "prettier"
                && ext.installed
                && !ext.installing
                && !found.contains(&ext.id.as_str())
            {
                ext.installed = false;
                ext.installed_version.clear();
                ext.icon = None;
                ext.missing_server = None;
            }
        }
        for item in scanned {
            if let Some(ext) = self.extensions.iter_mut().find(|ext| ext.id == item.id) {
                ext.installed = true;
                ext.kind = Some(item.kind);
                ext.icon = item.icon;
                ext.missing_server = item.missing_server;
                // Kept apart from the version an install would get, which
                // the lists give.
                ext.installed_version = item.version;
                // A registry entry's placeholder text gives way to its own;
                // LightLine's list keeps the words it wrote for LightLine.
                if ext.listed.is_none() {
                    ext.name = item.name;
                    if let Some(description) = item.description {
                        ext.description = description;
                    }
                }
                continue;
            }
            self.extensions.push(Extension {
                id: item.id,
                name: item.name,
                publisher: "Zed registry".into(),
                installed_version: item.version,
                description: item.description.unwrap_or_default(),
                installed: true,
                kind: Some(item.kind),
                icon: item.icon,
                missing_server: item.missing_server,
                ..Extension::default()
            });
        }
        self.extension_scan_pending = false;
        self.report_extension_updates();
        self.forget_extensions_hot_row(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Reads in the extension list built into LightLine, once, the first
    /// time the Extensions panel opens: a few KB of TOML, so RECOMMENDED is
    /// there on the panel's first paint, even offline. The latest list from
    /// the repository replaces it when it arrives (`apply_extension_list`).
    pub(super) fn read_extension_list(&mut self) {
        if self.extension_list_read {
            return;
        }
        self.extension_list_read = true;
        self.find_prettier();
        use lightline::extensions::lightline_list;
        if let Ok(entries) = lightline_list::parse(lightline_list::BUILT_IN) {
            merge_extension_list(&mut self.extensions, entries);
        }
    }

    /// Prettier is on by default and formats whenever it's found, so the
    /// panel shows whether it is: Installed and In Use say Prettier, not
    /// Install and the built-in formatter. Files are looked up on a worker;
    /// no process starts.
    fn find_prettier(&self) {
        let near = self
            .doc()
            .path
            .clone()
            .or_else(|| self.workspace_root.as_ref().map(|root| root.join("_")));
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let found = match near.as_deref() {
                Some(near) => lightline::formatter::prettier_for(near).is_some(),
                None => workflow::resolve_command("prettier").is_some(),
            };
            tx.send(WorkerMessage::PrettierFound(found));
        });
    }

    /// The latest list from the repository. If it couldn't be read, the
    /// built-in one stays, without a word: nothing the user did failed.
    pub(super) fn apply_extension_list(
        &mut self,
        hwnd: HWND,
        result: Result<Vec<lightline::extensions::lightline_list::Entry>, String>,
    ) {
        let Ok(entries) = result else {
            return;
        };
        merge_extension_list(&mut self.extensions, entries);
        self.forget_extensions_hot_row(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

/// Puts LightLine's extension list into `extensions`: listed entries get
/// their place in the list, their words, their kind and (for one in its own
/// repository) its pin. Entries are matched by id, so a Zed registry entry
/// and the list's entry for it are one row. A list that drops an entry
/// takes away its badge, not the extension.
fn merge_extension_list(
    extensions: &mut Vec<Extension>,
    entries: Vec<lightline::extensions::lightline_list::Entry>,
) {
    use lightline::extensions::lightline_list::{Kind, Source};
    for ext in extensions.iter_mut() {
        ext.listed = None;
        ext.recommended = false;
        ext.repository = None;
    }
    for (place, entry) in entries.into_iter().enumerate() {
        let kind = match entry.kind {
            Kind::ColorTheme => ExtensionCategory::ColorTheme,
            Kind::IconTheme => ExtensionCategory::IconTheme,
            Kind::Language => ExtensionCategory::Language,
            Kind::Snippets => ExtensionCategory::Snippets,
            Kind::Checker => ExtensionCategory::Tool,
            Kind::Formatter => ExtensionCategory::Formatter,
        };
        let index = match extensions.iter().position(|ext| ext.id == entry.id) {
            Some(index) => index,
            None => {
                extensions.push(Extension {
                    id: entry.id.clone(),
                    ..Extension::default()
                });
                extensions.len() - 1
            }
        };
        let ext = &mut extensions[index];
        ext.name = entry.name;
        ext.description = entry.description;
        ext.publisher = entry.publisher;
        ext.listed = Some(place);
        ext.recommended = entry.recommended;
        // What an installed extension turned out to be outranks the list.
        if ext.kind.is_none() {
            ext.kind = Some(kind);
        }
        if let Source::Repository {
            url,
            commit,
            version,
            path,
        } = entry.source
        {
            // What an install or update gets; the installed one is apart.
            ext.version = version;
            ext.repository = Some((url, commit, path));
        }
    }
}

/// The installed extensions under `dir`: what each is and the icon its files
/// make. Folders starting with "." are staging and rollback copies.
pub(super) fn scan_installed(dir: &Path) -> Vec<ScannedExtension> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    folders.sort();
    folders
        .into_iter()
        .filter_map(|folder| {
            let manifest = lightline::extensions::zed_manifest::Manifest::load(&folder)?;
            let id = folder.file_name()?.to_string_lossy().into_owned();
            let (kind, icon) = extension_kind_and_icon(&folder);
            // Only a language or checker has a server to set up.
            let missing_server =
                matches!(kind, ExtensionCategory::Language | ExtensionCategory::Tool)
                    .then(|| super::server_setup::missing_server(&folder))
                    .flatten();
            Some(ScannedExtension {
                id,
                name: manifest.name,
                version: manifest.version,
                description: manifest.description,
                kind,
                icon,
                missing_server,
            })
        })
        .collect()
}

/// The suffix whose file icon stands for a language: its first plain file
/// extension, since a whole file name such as TOML's `Cargo.lock` would draw
/// another kind's icon (a padlock). Else the first suffix.
fn icon_suffix(suffixes: Vec<String>) -> Option<String> {
    suffixes
        .iter()
        .find(|suffix| {
            !suffix.contains('.')
                && suffix
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
        .cloned()
        .or_else(|| suffixes.into_iter().next())
}

/// What an installed extension is, and its icon: a color theme's colors, an
/// icon theme's folder icon, or a language's file suffix.
fn extension_kind_and_icon(folder: &Path) -> (ExtensionCategory, Option<ExtensionIcon>) {
    use lightline::extensions::{language, zed_manifest};
    if language::is_language_extension(folder) {
        let suffix = language::language_configs(folder)
            .into_iter()
            .find_map(|(_, config)| icon_suffix(config.path_suffixes));
        return (
            ExtensionCategory::Language,
            suffix.map(ExtensionIcon::Language),
        );
    }
    if zed_manifest::is_icon_theme(folder) {
        let svg = lightline::icon_theme::IconTheme::load(folder)
            .and_then(|theme| theme.generic_folder_icon(false))
            .filter(|path| path.is_file());
        return (ExtensionCategory::IconTheme, svg.map(ExtensionIcon::Svg));
    }
    if zed_manifest::is_color_theme(folder) {
        let swatch = lightline::color_theme::ZedColorTheme::load(folder).and_then(|theme| {
            let color = |rgba: lightline::color_theme::Rgba| ui(rgba.r, rgba.g, rgba.b);
            let background = theme
                .style_color("editor.background")
                .or_else(|| theme.style_color("background"))
                .map(color)?;
            let syntax = |names: &[&str]| {
                names
                    .iter()
                    .find_map(|name| theme.syntax_color(name))
                    .map(color)
            };
            let text = theme
                .style_color("editor.foreground")
                .or_else(|| theme.style_color("text"))
                .map(color)
                .unwrap_or_else(|| blend(background, ui(255, 255, 255), 0.7));
            let lines = [
                syntax(&["keyword", "keyword.control"]).unwrap_or(text),
                syntax(&["string"]).unwrap_or(text),
                syntax(&["function", "function.method", "type"]).unwrap_or(text),
            ];
            Some(ExtensionIcon::Swatch {
                background,
                edge: blend(background, ui(255, 255, 255), 0.14),
                lines,
            })
        });
        return (ExtensionCategory::ColorTheme, swatch);
    }
    if lightline::extensions::snippets::is_snippet_pack(folder) {
        return (ExtensionCategory::Snippets, None);
    }
    if lightline::extensions::tools::is_tool_extension(folder) {
        return (ExtensionCategory::Tool, None);
    }
    (ExtensionCategory::Unknown, None)
}

const UPDATE_ALL: &str = "Update all";

/// The INSTALLED header's right-hand label: "1 update", or with more,
/// "2 updates · Update all".
pub(super) fn updates_label(updates: usize) -> String {
    match updates {
        0 => String::new(),
        1 => "1 update".to_owned(),
        count => format!("{count} updates \u{00b7} {UPDATE_ALL}"),
    }
}

/// Update All's status line: which one it's on, then how it went.
fn update_batch_status(batch: &ExtensionUpdateBatch) -> String {
    let total = batch.total;
    if !batch.pending.is_empty() {
        let on = total - batch.pending.len() + 1;
        return format!("Updating {total} extensions ({on} of {total})...");
    }
    match batch.failed.as_slice() {
        [] => format!("{total} extensions updated"),
        [(_, why), rest @ ..] => {
            let more = match rest.len() {
                0 => String::new(),
                count => format!(" ({count} more could not be updated)"),
            };
            format!(
                "Updated {} of {total} extensions. {why}{more}",
                total - batch.failed.len()
            )
        }
    }
}

// Whether `error` is Windows refusing to move a folder because a file in
// it is open (access denied, or a sharing violation).
pub(super) fn held_by_windows(error: &str) -> bool {
    error.contains("(os error 5)") || error.contains("(os error 32)")
}

/// A monogram for an extension without an icon: the first letters of its
/// id's words ("tokyo-night" -> "TN"; one word gives one letter), leaving
/// out "theme", "themes" and "zed", and which of eight hues it gets (the
/// same every time for the same id).
pub(super) fn monogram(id: &str) -> (String, usize) {
    let words: Vec<&str> = id
        .split(['-', '_', ' ', '.'])
        .filter(|word| !word.is_empty())
        .collect();
    let meaningful: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !matches!(word.to_lowercase().as_str(), "theme" | "themes" | "zed"))
        .collect();
    let parts = if meaningful.is_empty() {
        &words
    } else {
        &meaningful
    };
    let letters: String = parts
        .iter()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    // FNV-1a: the same id always lands on the same hue.
    let hash = id.bytes().fold(2_166_136_261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    let letters = if letters.is_empty() {
        "?".to_owned()
    } else {
        letters
    };
    (letters, hash as usize % 8)
}

#[cfg(test)]
mod tests {
    use super::{
        Extension, ExtensionCategory, ExtensionUpdateBatch, held_by_windows, icon_suffix,
        merge_extension_list, monogram, update_batch_status, updates_label,
    };
    use lightline::extensions::lightline_list;

    #[test]
    fn a_language_icon_uses_a_file_extension_over_a_file_name() {
        let list = |items: &[&str]| items.iter().map(|item| item.to_string()).collect();
        // TOML's config starts with Cargo.lock, whose icon is a padlock.
        assert_eq!(
            icon_suffix(list(&["Cargo.lock", "toml", "Pipfile"])).as_deref(),
            Some("toml")
        );
        assert_eq!(icon_suffix(list(&["ps1", "psm1"])).as_deref(), Some("ps1"));
        assert_eq!(
            icon_suffix(list(&["Dockerfile"])).as_deref(),
            Some("Dockerfile")
        );
        assert_eq!(icon_suffix(Vec::new()), None);
    }

    #[test]
    fn the_list_joins_the_extensions_already_known_by_id() {
        let mut extensions = vec![
            Extension {
                id: "material-icon-theme".into(),
                installed: true,
                kind: Some(ExtensionCategory::IconTheme),
                version: "1.3.2".into(),
                ..Extension::default()
            },
            Extension {
                id: "tokyo-night".into(),
                version: "0.10.0".into(),
                ..Extension::default()
            },
        ];
        let entries = lightline_list::parse(
            r#"
            format = 1
            [[extension]]
            id = "tokyo-night"
            from = "zed"
            kind = "color-theme"
            name = "Tokyo Night"
            description = "Night"
            publisher = "someone"
            recommended = true
            [[extension]]
            id = "material-icon-theme"
            from = "zed"
            kind = "icon-theme"
            name = "Material Icon Theme"
            [[extension]]
            id = "own"
            repository = "https://github.com/someone/own.git"
            commit = "92f46057151693648bd3acac1e0c138696f34433"
            version = "2.0.0"
            kind = "snippets"
            name = "Own"
            "#,
        )
        .unwrap();
        merge_extension_list(&mut extensions, entries.clone());
        assert_eq!(extensions.len(), 3);
        let tokyo = &extensions[1];
        assert_eq!(
            (tokyo.listed, tokyo.recommended, tokyo.name.as_str()),
            (Some(0), true, "Tokyo Night")
        );
        // Known up front: no "install to see whether LightLine supports it".
        assert_eq!(tokyo.category(), ExtensionCategory::ColorTheme);
        assert_eq!(tokyo.version, "0.10.0");
        assert!(extensions[0].installed && extensions[0].listed == Some(1));
        let own = &extensions[2];
        assert_eq!(own.version, "2.0.0");
        assert_eq!(
            own.repository,
            Some((
                "https://github.com/someone/own.git".into(),
                "92f46057151693648bd3acac1e0c138696f34433".into(),
                None
            ))
        );

        // A later list without Tokyo Night takes its badge away, not it.
        merge_extension_list(&mut extensions, entries[1..].to_vec());
        assert_eq!(extensions.len(), 3);
        assert_eq!(
            (extensions[1].listed, extensions[1].recommended),
            (None, false)
        );
        assert_eq!(extensions[2].listed, Some(1));
    }

    #[test]
    fn an_installed_extension_has_an_update_only_when_a_newer_version_is_pinned() {
        let installed = |id: &str, have: &str| Extension {
            id: id.into(),
            installed: true,
            installed_version: have.into(),
            ..Extension::default()
        };
        let mut extensions = vec![
            installed("own", "1.0.0"),
            installed("same", "1.1.0"),
            installed("older", "2.0.0"),
            installed("zed-theme", "1.9.2"),
            installed("unknown", "0.1.0"),
            Extension {
                id: "not-installed".into(),
                ..Extension::default()
            },
        ];
        let pin = |id: &str, version: &str| {
            format!(
                "[[extension]]\nid = \"{id}\"\nrepository = \"https://github.com/someone/{id}.git\"\n\
                 commit = \"92f46057151693648bd3acac1e0c138696f34433\"\nversion = \"{version}\"\n\
                 kind = \"color-theme\"\nname = \"{id}\"\n"
            )
        };
        let list = format!(
            "format = 1\n{}{}{}{}[[extension]]\nid = \"zed-theme\"\nfrom = \"zed\"\n\
             kind = \"color-theme\"\nname = \"Zed Theme\"\n",
            pin("own", "1.1.0"),
            pin("same", "1.1.0"),
            pin("older", "1.5.0"),
            pin("not-installed", "3.0.0"),
        );
        merge_extension_list(&mut extensions, lightline_list::parse(&list).unwrap());
        // The Zed registry's version, as poll_workers sets it for an entry
        // the list doesn't pin: compared by number, 1.10 after 1.9.
        extensions[3].version = "1.10.0".into();
        let updates: Vec<&str> = extensions
            .iter()
            .filter(|ext| ext.has_update())
            .map(|ext| ext.id.as_str())
            .collect();
        assert_eq!(updates, ["own", "zed-theme"]);
        // The row shows the version on this PC, never the one offered.
        assert_eq!(extensions[0].shown_version(), "1.0.0");
        assert_eq!(extensions[0].version, "1.1.0");
        assert_eq!(extensions[2].shown_version(), "2.0.0");
        assert_eq!(extensions[5].shown_version(), "3.0.0");
        // Prettier is found, not downloaded: nothing to update.
        let prettier = Extension {
            version: "9.0.0".into(),
            ..installed("prettier", "1.0.0")
        };
        assert!(!prettier.has_update());
    }

    #[test]
    fn the_header_and_status_line_say_how_updates_go() {
        assert_eq!(updates_label(0), "");
        assert_eq!(updates_label(1), "1 update");
        assert_eq!(updates_label(3), "3 updates \u{00b7} Update all");
        let mut batch = ExtensionUpdateBatch {
            pending: vec!["a".into(), "b".into()],
            total: 2,
            failed: Vec::new(),
        };
        assert_eq!(
            update_batch_status(&batch),
            "Updating 2 extensions (1 of 2)..."
        );
        batch.pending.remove(0);
        assert_eq!(
            update_batch_status(&batch),
            "Updating 2 extensions (2 of 2)..."
        );
        batch.pending.clear();
        assert_eq!(update_batch_status(&batch), "2 extensions updated");
        batch
            .failed
            .push(("Lua".into(), "Could not update Lua: offline".into()));
        assert_eq!(
            update_batch_status(&batch),
            "Updated 1 of 2 extensions. Could not update Lua: offline"
        );
        assert!(held_by_windows("Access is denied. (os error 5)"));
        assert!(!held_by_windows("could not reach github.com"));
    }

    #[test]
    fn the_built_in_list_covers_what_the_panel_used_to_hard_code() {
        let mut extensions = Vec::new();
        let entries = lightline_list::parse(lightline_list::BUILT_IN).unwrap();
        merge_extension_list(&mut extensions, entries);
        for id in ["prettier", "material-icon-theme", "dracula"] {
            let ext = extensions.iter().find(|ext| ext.id == id).unwrap();
            assert!(ext.recommended, "{id}");
            assert_ne!(ext.category(), ExtensionCategory::Unknown, "{id}");
        }
    }

    #[test]
    fn monograms_use_the_words_initials() {
        assert_eq!(monogram("tokyo-night").0, "TN");
        assert_eq!(monogram("nord").0, "N");
        assert_eq!(monogram("github-theme").0, "G");
        assert_eq!(monogram("kanagawa-themes").0, "K");
        assert_eq!(monogram("rose-pine-theme").0, "RP");
        assert_eq!(monogram("theme").0, "T");
        assert_eq!(monogram("").0, "?");
    }

    #[test]
    fn a_monogram_keeps_its_hue() {
        assert_eq!(monogram("tokyo-night").1, monogram("tokyo-night").1);
        assert!(monogram("tokyo-night").1 < 8);
        // Different ids spread over the hues.
        let hues: std::collections::HashSet<usize> = [
            "tokyo-night",
            "github-theme",
            "one-dark-pro",
            "gruvbox-material",
            "rose-pine-theme",
            "nord",
            "kanagawa-themes",
            "everforest",
        ]
        .iter()
        .map(|id| monogram(id).1)
        .collect();
        assert!(hues.len() >= 4, "{hues:?}");
    }
}
