// Inlay hints: text the language server shows inside lines without it being
// in the file, such as a variable's type after its name. They're asked for
// when a file's server has looked at it and after typing pauses
// (INLAY_TIMER), never per keystroke; until new ones come, those an edit
// moved go with their text.
//
// A hint sits before the character at its byte: the caret at that byte is
// drawn before the hint, the text from that byte after it. `hint_shift` says
// how far hints push a byte along its screen row, and everything that turns
// a byte into an x (drawing, carets, clicks) adds it.

use super::*;
use lightline::document::TextChange;
use lightline::lsp::{
    Command as LspCommand, InlayHint, Position as LspPosition, Range as LspRange,
};
use std::borrow::Cow;

pub(super) const INLAY_TIMER: usize = 21;
// How long typing must pause before hints are asked for again.
const INLAY_DELAY_MS: u32 = 400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlayHintAt {
    pub(super) line: usize,
    pub(super) byte: usize,
    pub(super) label: String,
    /// Set for a colour swatch: a square of this colour, not a server's hint.
    pub(super) swatch: Option<u32>,
}

/// Files whose colour codes get a swatch. Elsewhere `#add` is rarely a colour.
const SWATCH_FILES: [&str; 14] = [
    "css", "scss", "less", "html", "htm", "json", "jsonc", "toml", "yaml", "yml", "svg", "js",
    "ts", "vue",
];

pub(super) struct InlayRequest {
    id: u64,
    uri: String,
    version: i32,
}

impl App {
    /// Asks for the active file's hints, unless those shown are for its
    /// current text or a request for it is on its way.
    pub(super) fn request_inlay_hints(&mut self) {
        if !self.settings.inlay_hints || self.welcome {
            return;
        }
        let tab = self.tab();
        let (true, Some(path)) = (tab.lsp_opened, tab.document.path.as_deref()) else {
            return;
        };
        if tab.inlay_version == Some(tab.lsp_version) {
            return;
        }
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        if self
            .inlay_request
            .as_ref()
            .is_some_and(|request| request.uri == uri && request.version == version)
        {
            return;
        }
        // Up to the real end: a line past it is an error to rust-analyzer.
        let end = tab.document.end();
        let range = LspRange {
            start: LspPosition {
                line: 0,
                character: 0,
            },
            end: LspPosition {
                line: end.line as u32,
                character: tab.document.utf16_column(end) as u32,
            },
        };
        self.request_id += 1;
        let id = self.request_id;
        if self.tab_lsp(self.active).is_some_and(|client| {
            client.send(LspCommand::InlayHints {
                id,
                uri: uri.clone(),
                version,
                range,
            })
        }) {
            self.inlay_request = Some(InlayRequest { id, uri, version });
        }
    }

    /// After an edit: asks again once typing pauses.
    pub(super) fn schedule_inlay_hints(&self) {
        if self.settings.inlay_hints {
            unsafe { SetTimer(self.hwnd.0, INLAY_TIMER, INLAY_DELAY_MS, None) };
        }
    }

    pub(super) fn finish_inlay_hints(
        &mut self,
        hwnd: Win,
        id: u64,
        uri: &str,
        version: i32,
        hints: Option<Vec<InlayHint>>,
    ) {
        if self
            .inlay_request
            .as_ref()
            .is_none_or(|request| request.id != id)
        {
            return;
        }
        self.inlay_request = None;
        // An error (often "content modified" while the server loads): the
        // hints shown stay until it sends its refresh.
        let Some(hints) = hints else {
            return;
        };
        let Some(index) = self.open_tab_for_uri(uri) else {
            return;
        };
        let tab = &mut self.tabs[index];
        // Edited since: the request after the pause brings newer ones.
        if tab.lsp_version != version {
            return;
        }
        let doc = &tab.document;
        let placed: Vec<InlayHintAt> = hints
            .into_iter()
            .filter(|hint| (hint.position.line as usize) < doc.line_count())
            .map(|hint| {
                let line = hint.position.line as usize;
                InlayHintAt {
                    line,
                    byte: lsp::utf16_to_byte(doc.line(line), hint.position.character),
                    label: hint.label,
                    swatch: None,
                }
            })
            .collect();
        // None while there are none: a server still loading answers with
        // nothing, so the next look asks again.
        tab.inlay_version = (!placed.is_empty()).then_some(version);
        if tab.inlay_hints == placed {
            return;
        }
        tab.inlay_hints = placed;
        let panes = if self.split_visible { 0..2 } else { 0..1 };
        for pane in panes.filter(|&pane| self.tab_for_pane(pane) == index) {
            let area = RECT {
                left: self.pane_left(hwnd, pane),
                right: self.pane_right(hwnd, pane),
                ..self.editor_area(hwnd, false)
            };
            unsafe { InvalidateRect(hwnd.0, &area, 0) };
        }
    }

    /// What's drawn inside `line` of tab `tab` without being in it: the
    /// server's hints, and a swatch before each colour code.
    // shortcut: wrap.rs doesn't count these widths, so a full wrapped row can
    // end past the edge; count them there if that's reported.
    pub(super) fn hints_on_line(&self, tab: usize, line: usize) -> Cow<'_, [InlayHintAt]> {
        let tab = &self.tabs[tab];
        let hints: &[InlayHintAt] = if self.settings.inlay_hints {
            let from = tab.inlay_hints.partition_point(|hint| hint.line < line);
            let to = tab.inlay_hints.partition_point(|hint| hint.line <= line);
            &tab.inlay_hints[from..to]
        } else {
            &[]
        };
        let colors = self.settings.color_swatches
            && tab
                .document
                .path
                .as_deref()
                .and_then(|path| path.extension()?.to_str())
                .is_some_and(|ext| SWATCH_FILES.iter().any(|f| ext.eq_ignore_ascii_case(f)));
        let text = tab.document.line(line);
        if !colors || text.len() > 16_384 {
            return Cow::Borrowed(hints);
        }
        let found = lightline::color_theme::color_codes(text);
        if found.is_empty() {
            return Cow::Borrowed(hints);
        }
        let mut all = hints.to_vec();
        all.extend(found.into_iter().map(|(byte, [r, g, b])| InlayHintAt {
            line,
            byte,
            label: "  ".into(),
            swatch: Some(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16),
        }));
        all.sort_by_key(|hint| hint.byte);
        Cow::Owned(all)
    }

    /// How far the hints of a screen row starting at `row_start` push `byte`
    /// along it: the widths of those before it, and with `at` those at it
    /// too (for drawing the text from `byte`, which goes after them).
    pub(super) fn hint_shift(
        &self,
        hdc: Dc,
        hints: &[InlayHintAt],
        row_start: usize,
        byte: usize,
        at: bool,
    ) -> i32 {
        hints
            .iter()
            .filter(|hint| {
                hint.byte >= row_start && (hint.byte < byte || (at && hint.byte == byte))
            })
            .map(|hint| self.text_width(hdc, &hint.label))
            .sum()
    }
}

/// Moves hints along with an edit: those after it go with their text, those
/// inside what it replaced go.
pub(super) fn shift_inlay_hints(hints: &mut Vec<InlayHintAt>, change: &TextChange) {
    if hints.is_empty() {
        return;
    }
    let (start, end, new_end) = (change.start, change.end, change.new_end());
    hints.retain_mut(|hint| {
        let at = Pos {
            line: hint.line,
            byte: hint.byte,
        };
        if at < start || (at == start && start != end) {
            true
        } else if at >= end {
            if hint.line == end.line {
                hint.line = new_end.line;
                hint.byte = new_end.byte + (at.byte - end.byte);
            } else {
                hint.line = hint.line - end.line + new_end.line;
            }
            true
        } else {
            false
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(line: usize, byte: usize) -> InlayHintAt {
        InlayHintAt {
            line,
            byte,
            label: ": i32".into(),
            swatch: None,
        }
    }

    fn change(start: (usize, usize), end: (usize, usize), text: &str) -> TextChange {
        TextChange {
            serial: 1,
            start: Pos {
                line: start.0,
                byte: start.1,
            },
            end: Pos {
                line: end.0,
                byte: end.1,
            },
            start_utf16: start.1,
            end_utf16: end.1,
            text: text.into(),
        }
    }

    #[test]
    fn hints_move_with_their_text() {
        let places = |hints: &[InlayHintAt]| -> Vec<(usize, usize)> {
            hints.iter().map(|hint| (hint.line, hint.byte)).collect()
        };
        // Typing before a hint on its line moves it; one at the typing
        // place goes after what's typed; earlier ones stay.
        let mut hints = vec![hint(0, 2), hint(1, 5), hint(1, 9), hint(4, 1)];
        shift_inlay_hints(&mut hints, &change((1, 5), (1, 5), "ab"));
        assert_eq!(places(&hints), [(0, 2), (1, 7), (1, 11), (4, 1)]);
        // A new line moves later lines down, and the rest of its line.
        shift_inlay_hints(&mut hints, &change((1, 3), (1, 3), "\n"));
        assert_eq!(places(&hints), [(0, 2), (2, 4), (2, 8), (5, 1)]);
        // Deleting text with a hint inside drops it; one at the deletion's
        // start stays.
        let mut hints = vec![hint(0, 2), hint(0, 4), hint(0, 8)];
        shift_inlay_hints(&mut hints, &change((0, 2), (0, 6), ""));
        assert_eq!(places(&hints), [(0, 2), (0, 4)]);
    }
}
