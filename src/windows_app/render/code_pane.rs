use super::super::*;
use super::*;

// `amount` (0..=1) of `over` mixed into `base`; both are COLORREFs.
pub(in crate::windows_app) fn blend(base: u32, over: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let from = ((base >> shift) & 0xff) as f32;
        let to = ((over >> shift) & 0xff) as f32;
        ((from + (to - from) * amount).round() as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}

impl App {
    // What a pane shows when no file is open: how to open one, in place of
    // the stand-in document's empty line 1.
    fn paint_empty_pane(&self, hdc: HDC, bounds: RECT) {
        let lines = [
            ("No file is open", self.brand_font, self.theme.text),
            (
                "Choose one in the Explorer, or press Ctrl+P to find a file",
                self.ui_font,
                self.theme.muted,
            ),
            ("Ctrl+N starts a new file", self.ui_font, self.theme.muted),
        ];
        let row = self.scale(28);
        let top =
            bounds.top + ((bounds.bottom - bounds.top) - row * lines.len() as i32).max(0) * 2 / 5;
        unsafe {
            let saved = SaveDC(hdc);
            for (index, (text, font, color)) in lines.into_iter().enumerate() {
                SelectObject(hdc, font);
                let width = self.text_width(hdc, text);
                let x = (bounds.left + (bounds.right - bounds.left - width) / 2).max(bounds.left);
                Self::label(hdc, text, x, top + row * index as i32, color, bounds);
            }
            RestoreDC(hdc, saved);
        }
    }

    pub(in crate::windows_app) fn paint_code_pane(
        &self,
        hdc: HDC,
        hwnd: HWND,
        pane: usize,
        bounds: RECT,
        selection_bg: HBRUSH,
    ) {
        // The card ends a gap above the status bar (or the terminal's top
        // edge): nothing is drawn in that gap.
        let (left, right) = (bounds.left, bounds.right);
        let bottom = bounds.bottom - self.chrome_gap();
        if right <= left {
            return;
        }
        if let Some(image) = &self.tabs[self.tab_for_pane(pane)].image {
            self.paint_image_pane(
                hdc,
                image,
                RECT {
                    left,
                    top: self.editor_top(),
                    right,
                    bottom,
                },
            );
            return;
        }
        if let Some(preview) = &self.tabs[self.tab_for_pane(pane)].markdown {
            self.paint_markdown_pane(
                hdc,
                preview,
                RECT {
                    left,
                    top: self.editor_top(),
                    right,
                    bottom,
                },
            );
            return;
        }
        if self.tabs[self.tab_for_pane(pane)].is_placeholder() {
            self.paint_empty_pane(
                hdc,
                RECT {
                    left,
                    top: self.editor_top(),
                    right,
                    bottom,
                },
            );
            return;
        }
        unsafe {
            let saved = SaveDC(hdc);
            IntersectClipRect(hdc, left, self.editor_top(), right, bottom);
            let tab = &self.tabs[self.tab_for_pane(pane)];
            let doc = &tab.document;
            let view = self.view_for_pane(pane);
            // Tabs as wide as this file's .editorconfig says; text_width
            // measures with it too while this pane is drawn.
            let tab_width = self.tab_width_for(self.tab_for_pane(pane));
            self.measure_tab_width.set(Some(tab_width));
            let _measured = MeasureTabWidth(&self.measure_tab_width);
            let code_left = left + self.scale(GUTTER + PAD);
            let ordered = |cursor: Pos, anchor: Option<Pos>| {
                anchor.and_then(|anchor| {
                    if anchor == cursor {
                        None
                    } else if anchor < cursor {
                        Some((anchor, cursor))
                    } else {
                        Some((cursor, anchor))
                    }
                })
            };
            // The main caret's selection, and those of any other carets.
            let selections: Vec<(Pos, Pos)> = ordered(view.cursor, view.selection_anchor)
                .into_iter()
                .chain(
                    view.extra
                        .iter()
                        .filter_map(|caret| ordered(caret.cursor, caret.anchor)),
                )
                .collect();
            let visible = self.visible_lines(hwnd) + 1;
            SelectObject(hdc, self.font);
            let space_width = self.text_width(hdc, " ").max(1);
            let guide_brush = CreateSolidBrush(self.theme.edge);
            let git_added_brush = CreateSolidBrush(self.theme.green);
            let git_mod_brush = CreateSolidBrush(self.theme.blue);
            let git_del_brush = CreateSolidBrush(self.theme.error);
            let git_diff = doc.path.as_ref().and_then(|p| self.git_diff_cache.get(p));
            // The line a paused debug session stopped on in this file, marked
            // like VS Code: a yellow arrow in the breakpoint column and a
            // tinted line.
            let paused_line = if self.debug_paused() {
                self.debug_state.frames.first().and_then(|frame| {
                    let same_file = Self::same_path(frame.path.as_deref()?, doc.path.as_deref()?);
                    same_file.then(|| frame.line.saturating_sub(1) as usize)
                })
            } else {
                None
            };
            let paused_bg = blend(self.theme.editor_bg, ui(255, 204, 0), 0.14);
            // Screen rows from the top of the view. With word wrap a line
            // takes several: its gutter (number, breakpoint, fold) goes on
            // the first, and its text continues on the rest.
            let columns = self.wrap_columns(hwnd, pane);
            // Without wrap, how far the text is scrolled sideways (hscroll.rs).
            let scroll_x = self.scroll_x(pane);
            let (mut index, mut first_row) = self.view_top(hwnd, pane);
            let mut screen_row = 0usize;
            // A quiet boundary makes the three gutter lanes read as one
            // compact control without visually merging into the source text.
            Self::fill(
                hdc,
                RECT {
                    left: left + self.scale(GUTTER) - self.scale(1).max(1),
                    top: self.editor_top(),
                    right: left + self.scale(GUTTER),
                    bottom,
                },
                self.theme.edge,
            );
            let hint_bg = blend(self.theme.editor_bg, self.theme.text, 0.07);
            // The other uses of the name at the caret (occurrences.rs).
            let occurrences = self.occurrences_in(self.tab_for_pane(pane));
            let occurrence_bg = blend(self.theme.editor_bg, self.theme.text, 0.15);
            // Who last changed the caret's line (blame.rs), after its end.
            let blame = if pane == self.focused_pane {
                self.blame_label(self.tab_for_pane(pane), view.cursor.line)
            } else {
                None
            };
            let blame_color = blend(self.theme.editor_bg, self.theme.muted, 0.7);
            let text_right = self
                .minimap_rect(hwnd, pane)
                .map_or(right, |strip| strip.left);
            // The minimap and the scrollbar are opaque and drawn last over
            // the rows' right ends: a row redraws only if the area being
            // redrawn reaches left of them. Redrawing the minimap (after
            // every keystroke) otherwise redrew every row under it.
            let rows_right = self
                .scrollbar(hwnd, pane)
                .map_or(text_right, |(track, _)| track.left.min(text_right));
            // The caret's block's guide is drawn brighter (bracket_colors.rs).
            let active_guide = self.active_guide(pane);
            let guide_unit = self.guide_unit(pane);
            let active_guide_brush =
                CreateSolidBrush(blend(self.theme.editor_bg, self.theme.muted, 0.85));
            // Sticky scroll's pinned lines, drawn over the top rows after
            // them: the rows they cover entirely aren't drawn at all. A wheel
            // notch redraws that strip, so those rows were drawn and then
            // hidden on every notch.
            let sticky = self.sticky_lines(hwnd, pane);
            // Their strip ends with a one-pixel line, which covers the top of
            // the next row: that sliver alone being redrawn doesn't draw it.
            let sticky_bottom = if sticky.is_empty() {
                0
            } else {
                self.editor_top() + sticky.len() as i32 * self.line_height + self.scale(1).max(1)
            };
            // Bracket matching: the pair at the caret is highlighted after
            // the rows, where they drew it (`pair_marks`: x, y, width, the
            // bracket and its color).
            let pair_at: Vec<Pos> = self
                .bracket_pair(pane)
                .map(|(bracket, matching)| std::iter::once(bracket).chain(matching).collect())
                .unwrap_or_default();
            let mut pair_marks: Vec<(i32, i32, i32, &str, u32)> = Vec::new();
            // A tag's name and its matching tag's, outlined while the caret
            // is in one (linked_tag.rs).
            let tag_names: Vec<(Pos, Pos)> = self
                .tag_outline(self.tab_for_pane(pane))
                .filter(|_| pane == self.focused_pane)
                .map(|pair| vec![pair.open, pair.close])
                .unwrap_or_default();
            let tag_edge = blend(self.theme.editor_bg, self.theme.blue, 0.65);
            'lines: while screen_row < visible {
                let source = doc.line(index);
                let line_hints = self.hints_on_line(self.tab_for_pane(pane), index);
                let rows = super::super::wrap::layout_line(source, columns, tab_width);
                // Lines and rows outside the area being redrawn are skipped:
                // the backbuffer still shows them. Dragging a selection
                // redraws only the rows it changes.
                let line_top = self.editor_top() + screen_row as i32 * self.line_height;
                let line_shows = RectVisible(
                    hdc,
                    &RECT {
                        left,
                        top: line_top,
                        right: rows_right,
                        bottom: line_top
                            + (rows.count() - first_row).max(1) as i32 * self.line_height,
                    },
                ) != 0;
                let spans = match &tab.syntax {
                    Some(syntax) if line_shows && source.len() <= 16_384 => {
                        syntax.spans(doc, index)
                    }
                    _ => Vec::new(),
                };
                // TODO, FIXME, HACK and NOTE in the line's comments
                // (todo_highlight.rs).
                let todos = if self.settings.todo_highlight {
                    crate::windows_app::todo_highlight::todo_marks(source, &spans)
                } else {
                    Vec::new()
                };
                let lens = if line_shows {
                    self.lens_on_line(self.tab_for_pane(pane), index)
                } else {
                    None
                };
                // Each row's brackets are colored as it's drawn, from the
                // part of it that shows (bracket_colors.rs).
                let mut bracket_walker = if line_shows {
                    self.bracket_walker(self.tab_for_pane(pane), index)
                } else {
                    None
                };
                // The selected byte ranges of this line, and whether each
                // selection carries on past its end.
                let line_selections: Vec<(usize, usize, bool)> = selections
                    .iter()
                    .filter(|(start, end)| {
                        index >= start.line
                            && index <= end.line
                            && !(index == end.line && end.byte == 0)
                    })
                    .map(|(start, end)| {
                        (
                            if index == start.line { start.byte } else { 0 },
                            if index == end.line {
                                end.byte
                            } else {
                                source.len()
                            },
                            index < end.line,
                        )
                    })
                    .collect();
                let line_occurrences: Vec<(usize, usize)> = occurrences
                    .iter()
                    .filter(|(start, end)| start.line <= index && index <= end.line)
                    .map(|(start, end)| {
                        (
                            if index == start.line { start.byte } else { 0 },
                            if index == end.line {
                                end.byte
                            } else {
                                source.len()
                            },
                        )
                    })
                    .collect();
                let paused_here = paused_line == Some(index);
                for row in first_row..rows.count() {
                    let y = self.editor_top() + screen_row as i32 * self.line_height;
                    if screen_row >= visible || y >= bottom {
                        break 'lines;
                    }
                    screen_row += 1;
                    if !line_shows
                        || y + self.line_height <= sticky_bottom
                        || RectVisible(
                            hdc,
                            &RECT {
                                left,
                                top: y.max(sticky_bottom),
                                right: rows_right,
                                bottom: y + self.line_height,
                            },
                        ) == 0
                    {
                        continue;
                    }
                    let row_start = rows.start(row);
                    let row_end = rows.end(row, source.len());
                    let last_row = rows.is_last(row);
                    let text_left = code_left + rows.indent(row, self.char_width) - scroll_x;
                    // Scrolled sideways, a long row is measured and drawn
                    // from `anchor`, near the left edge (hscroll.rs), not
                    // from its start; hints before it shift it right.
                    let (anchor, anchor_x) =
                        self.row_anchor(hdc, doc, index, (row_start, row_end), scroll_x);
                    let anchor_left = text_left
                        + anchor_x
                        + line_hints
                            .iter()
                            .filter(|hint| hint.byte >= row_start && hint.byte < anchor)
                            .map(|hint| self.text_width(hdc, &hint.label))
                            .sum::<i32>();
                    // Only what fits before the right edge of a very long
                    // row can show (wrap.rs::visible_end): nothing past
                    // `shown_end` is measured or drawn.
                    let shown_end = super::super::wrap::visible_end(
                        source,
                        anchor,
                        row_end,
                        right - anchor_left,
                    );
                    let cut = shown_end < row_end;
                    let bracket_colors = bracket_walker.as_mut().map_or_else(Vec::new, |walker| {
                        self.walk_brackets_to(walker, doc, index, &spans, anchor);
                        walker.colors(source, &spans, anchor, shown_end)
                    });
                    // This row's inlay hints: at its end only on the line's
                    // last row, since the next row starts there.
                    let row_hints: Vec<&InlayHintAt> = line_hints
                        .iter()
                        .filter(|hint| {
                            hint.byte >= anchor
                                && hint.byte <= shown_end
                                && (hint.byte < row_end || (last_row && hint.byte == row_end))
                        })
                        .collect();
                    let hint_widths: Vec<i32> = row_hints
                        .iter()
                        .map(|hint| self.text_width(hdc, &hint.label))
                        .collect();
                    let hints_before = |byte: usize, at: bool| -> i32 {
                        row_hints
                            .iter()
                            .zip(&hint_widths)
                            .filter(|(hint, _)| hint.byte < byte || (at && hint.byte == byte))
                            .map(|(_, width)| width)
                            .sum()
                    };
                    // Where `byte` of this row is drawn: before any hint at
                    // it (the caret, the end of a range)... Bytes before the
                    // anchor are off the left edge.
                    // How wide the row's text from `anchor` to `byte` is:
                    // measured once for all that shows (one GDI call), and
                    // looked up for each piece drawn or range marked.
                    let widths =
                        self.prefix_widths(hdc, safe_slice_range(source, anchor, shown_end));
                    let width_to = |byte: usize| match widths.get(byte - anchor) {
                        Some(&width) => width,
                        None => self.text_width(hdc, safe_slice_range(source, anchor, byte)),
                    };
                    let x_of = |byte: usize| {
                        if byte < anchor {
                            return anchor_left;
                        }
                        anchor_left + width_to(byte) + hints_before(byte, false)
                    };
                    // ...and after it (text from `byte`).
                    let x_after = |byte: usize| {
                        if byte < anchor {
                            return anchor_left;
                        }
                        anchor_left + width_to(byte) + hints_before(byte, true)
                    };
                    // Where a range ending at `byte` stops: the right edge
                    // when `byte` is past the text that shows.
                    let x_to = |byte: usize| {
                        if byte > shown_end { right } else { x_of(byte) }
                    };
                    // Whether a range starting at `byte` begins off screen.
                    let starts_hidden = |byte: usize| cut && byte >= shown_end;
                    // Draws `from..to` of this row in `color`, in pieces
                    // that leave room for the hints inside it.
                    let draw_text = |from: usize, to: usize, color: u32, clip: &RECT| {
                        SetTextColor(hdc, color);
                        let mut piece_start = from;
                        let cuts = row_hints
                            .iter()
                            .map(|hint| hint.byte)
                            .filter(|&byte| byte > from && byte < to)
                            .chain(std::iter::once(to));
                        for cut in cuts {
                            if cut <= piece_start {
                                continue;
                            }
                            let text = safe_slice_range(source, piece_start, cut)
                                .replace('\t', &" ".repeat(tab_width));
                            let chars: Vec<u16> = text.encode_utf16().collect();
                            ExtTextOutW(
                                hdc,
                                x_after(piece_start),
                                y,
                                ETO_CLIPPED,
                                clip,
                                chars.as_ptr(),
                                chars.len() as u32,
                                null(),
                            );
                            piece_start = cut;
                        }
                    };
                    let row_bottom = (y + self.line_height).min(bottom);
                    if paused_here || index == view.cursor.line {
                        let line_bg = if paused_here {
                            paused_bg
                        } else {
                            self.theme.line_bg
                        };
                        Self::fill(
                            hdc,
                            RECT {
                                left,
                                top: y,
                                right,
                                bottom: row_bottom,
                            },
                            line_bg,
                        );
                    }
                    if row == 0 {
                        let number = format!("{}", index + 1);
                        let num: Vec<u16> = number.encode_utf16().collect();
                        SetTextColor(
                            hdc,
                            if index == view.cursor.line {
                                self.theme.line_number_active
                            } else {
                                self.theme.line_number
                            },
                        );
                        // The number lane is last and right-aligned, after the
                        // folding and breakpoint controls.
                        let number_right =
                            left + self.scale(GUTTER) - self.scale(GUTTER_NUMBER_RIGHT_INSET);
                        let number_clip = RECT {
                            left,
                            top: y,
                            right: number_right,
                            bottom,
                        };
                        ExtTextOutW(
                            hdc,
                            number_right - self.text_width(hdc, &number),
                            y,
                            ETO_CLIPPED,
                            &number_clip,
                            num.as_ptr(),
                            num.len() as u32,
                            null(),
                        );
                        // Breakpoint dots use the anti-aliased SVG path so
                        // their small circles stay clean at every DPI scale.
                        let marker_x = left + self.scale(GUTTER_BREAKPOINT_CENTER);
                        let marker_y = y + self.line_height / 2;
                        let breakpoint = |size: i32, shift: i32| {
                            let center_x = marker_x + shift;
                            self.icons.draw_glyph(
                                hdc,
                                DebugGlyph::GutterDot,
                                ui(246, 110, 120),
                                center_x - size / 2,
                                marker_y - size / 2,
                                size,
                            );
                        };
                        if paused_here {
                            let yellow = ui(255, 204, 0);
                            let size = self.scale(18);
                            self.icons.draw_glyph(
                                hdc,
                                DebugGlyph::ExecutionArrow,
                                yellow,
                                marker_x - size / 2,
                                marker_y - size / 2,
                                size,
                            );
                            if doc.has_breakpoint(index) {
                                breakpoint(self.scale(10), -self.scale(3));
                            }
                        } else if doc.has_breakpoint(index) {
                            breakpoint(self.scale(14), 0);
                        }
                        // Folding is the first lane, separate from the
                        // breakpoint target and the line number.
                        let is_folded = doc.is_folded_start(index).is_some();
                        let is_foldable = is_folded || doc.foldable_range(index).is_some();
                        if is_foldable {
                            // Drawn as vector strokes, like the Explorer's
                            // chevrons: the editor font may have no glyph for
                            // ⌄ or ›, which rendered as an empty box.
                            self.chevron(
                                hdc,
                                left + self.scale(GUTTER_FOLD_CENTER),
                                y + self.line_height / 2,
                                !is_folded,
                            );
                        }
                        // Blank lines carry the guides of the lines around them.
                        let levels = if self.settings.indent_guides {
                            self.guide_levels(doc, index, guide_unit).min(16)
                        } else {
                            0
                        };
                        for level in 1..=levels {
                            let guide_x = self.guide_x(hwnd, pane, level, space_width);
                            let active = active_guide.is_some_and(|guide| {
                                guide.level == level && (guide.start..=guide.end).contains(&index)
                            });
                            if guide_x >= code_left && guide_x < right {
                                FillRect(
                                    hdc,
                                    &RECT {
                                        left: guide_x,
                                        top: y,
                                        right: guide_x + 1,
                                        bottom: row_bottom,
                                    },
                                    if active {
                                        active_guide_brush
                                    } else {
                                        guide_brush
                                    },
                                );
                            }
                        }
                    }
                    if let Some(diff) = git_diff {
                        let gutter_edge = left + self.scale(GUTTER) - self.scale(3);
                        let bar = if diff.added.contains(&index) {
                            Some(git_added_brush)
                        } else if diff.modified.contains(&index) {
                            Some(git_mod_brush)
                        } else {
                            None
                        };
                        // The bar runs down every row of a wrapped line.
                        if let Some(brush) = bar {
                            FillRect(
                                hdc,
                                &RECT {
                                    left: gutter_edge,
                                    top: y,
                                    right: gutter_edge + self.scale(3),
                                    bottom: row_bottom,
                                },
                                brush,
                            );
                        }
                        if row == 0 && diff.deleted.contains(&index) {
                            let pts = [
                                POINT { x: gutter_edge, y },
                                POINT {
                                    x: gutter_edge + self.scale(3),
                                    y: y + self.scale(3),
                                },
                                POINT {
                                    x: gutter_edge,
                                    y: y + self.scale(6),
                                },
                            ];
                            let old_brush = SelectObject(hdc, git_del_brush);
                            let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
                            Polygon(hdc, pts.as_ptr(), 3);
                            SelectObject(hdc, old_pen);
                            SelectObject(hdc, old_brush);
                        }
                    }
                    for &(from, to) in &line_occurrences {
                        let (from, to) = (from.max(row_start), to.min(row_end));
                        if from < to && !starts_hidden(from) {
                            let (x1, x2) = (x_after(from).max(code_left), x_to(to));
                            if x2 > x1 && x1 < right {
                                Self::fill(
                                    hdc,
                                    RECT {
                                        left: x1,
                                        top: y,
                                        right: x2.min(right),
                                        bottom: row_bottom,
                                    },
                                    occurrence_bg,
                                );
                            }
                        }
                    }
                    for &(from, to, continues) in &line_selections {
                        let from = from.max(row_start);
                        let to = to.min(row_end);
                        let past_end = continues && last_row;
                        if (from < to || (past_end && from <= to)) && !starts_hidden(from) {
                            let x1 = x_after(from).max(code_left);
                            let x2 = x_to(to) + if past_end { self.scale(8) } else { 0 };
                            if x2 > x1 && x1 < right {
                                FillRect(
                                    hdc,
                                    &RECT {
                                        left: x1,
                                        top: y,
                                        right: x2.min(right),
                                        bottom: row_bottom,
                                    },
                                    selection_bg,
                                );
                            }
                        }
                    }
                    let clip = RECT {
                        left: code_left,
                        top: y,
                        right,
                        bottom,
                    };
                    // TODO, FIXME, HACK and NOTE on a faint tint of their
                    // colour, under the text; the tint is left out where the
                    // text is selected.
                    for &(start, end, kind) in &todos {
                        let (from, to) = (start.max(anchor), end.min(shown_end));
                        if from >= to {
                            continue;
                        }
                        let selected = line_selections
                            .iter()
                            .any(|&(s, e, past)| s < to && (e > from || past));
                        if !selected {
                            let x1 = x_after(from).max(code_left);
                            let x2 = x_to(to).min(right);
                            if x2 > x1 {
                                Self::fill(
                                    hdc,
                                    RECT {
                                        left: x1,
                                        top: y + self.scale(2),
                                        right: x2,
                                        bottom: (y + self.line_height - self.scale(2)).min(bottom),
                                    },
                                    self.todo_tint(kind),
                                );
                            }
                        }
                    }
                    // The text, drawn once in runs of one color: the syntax
                    // colors, then marker words, then bracket pair colors,
                    // each over the one before. Drawing the row in the plain
                    // color and then each colored piece over it cost a call
                    // per span on top of the row's own, and left the plain
                    // color's anti-aliased edges showing under the colors.
                    let layers: Vec<(usize, usize, u32)> = spans
                        .iter()
                        .map(|span| (span.start, span.end, self.theme.syntax(span.color)))
                        .chain(
                            todos
                                .iter()
                                .map(|&(start, end, kind)| (start, end, self.todo_color(kind))),
                        )
                        .chain(
                            bracket_colors
                                .iter()
                                .map(|&(byte, color)| (byte, byte + 1, color)),
                        )
                        .collect();
                    for (from, to, color) in
                        color_runs(source, anchor, shown_end, self.theme.text, &layers)
                    {
                        draw_text(from, to, color, &clip);
                    }
                    // The hints themselves, muted on a faint background.
                    let mut drawn_at: Option<(usize, i32)> = None;
                    for (hint, width) in row_hints.iter().zip(&hint_widths) {
                        // Hints at one byte go side by side.
                        let x = match drawn_at {
                            Some((byte, end)) if byte == hint.byte => end,
                            _ => x_of(hint.byte),
                        };
                        if let Some(color) = hint.swatch {
                            let side = self.scale(10).min(*width);
                            let top = y + (self.line_height - side) / 2;
                            if x >= code_left && x + side <= right && top + side <= bottom {
                                let square = RECT {
                                    left: x,
                                    top,
                                    right: x + side,
                                    bottom: top + side,
                                };
                                // An edge, so a colour like the background's shows.
                                Self::fill(hdc, square, self.theme.muted);
                                let edge = self.scale(1).max(1);
                                Self::fill(
                                    hdc,
                                    RECT {
                                        left: square.left + edge,
                                        top: square.top + edge,
                                        right: square.right - edge,
                                        bottom: square.bottom - edge,
                                    },
                                    color,
                                );
                            }
                        } else if x < right && x + width > code_left {
                            Self::fill(
                                hdc,
                                RECT {
                                    left: x.max(code_left),
                                    top: y + self.scale(2),
                                    right: (x + width).min(right),
                                    bottom: (y + self.line_height - self.scale(2)).min(bottom),
                                },
                                hint_bg,
                            );
                            Self::label(hdc, &hint.label, x, y, self.theme.muted, clip);
                        }
                        drawn_at = Some((hint.byte, x + width));
                    }
                    let folded = last_row && doc.is_folded_start(index).is_some();
                    // After the text, its hints and a fold's pill: the Run
                    // links (codelens.rs), then the blame.
                    // A cut row's text reaches the right edge: nothing fits
                    // after it.
                    let mut after = if cut {
                        right
                    } else {
                        drawn_at.map_or(x_after(row_end), |(_, end)| end.max(x_after(row_end)))
                            + if folded { self.scale(34) } else { 0 }
                    };
                    if last_row {
                        let mut hits = Vec::new();
                        if let Some(lens) = &lens {
                            let gap = self.text_width(hdc, "  ");
                            let mut x = after + self.scale(24);
                            // A conflict's links need doing; Run's are optional.
                            let color =
                                if matches!(lens, crate::windows_app::codelens::Lens::Conflict) {
                                    self.theme.sky
                                } else {
                                    self.theme.muted
                                };
                            for (label, action) in self.lens_links(self.tab_for_pane(pane), lens) {
                                let width = self.text_width(hdc, label);
                                if x < text_right && x >= code_left {
                                    Self::label(
                                        hdc,
                                        label,
                                        x,
                                        y,
                                        color,
                                        RECT {
                                            right: text_right,
                                            ..clip
                                        },
                                    );
                                    hits.push((x, (x + width).min(text_right), action));
                                }
                                x += width + gap;
                            }
                            after = x - gap;
                        }
                        self.record_lens_hits(doc.id(), index, hits);
                    }
                    // The line's worst problem, in words (inline_diagnostics.rs).
                    if last_row
                        && !cut
                        && let Some((problem, more)) =
                            crate::windows_app::inline_diagnostics::line_problem(
                                &tab.diagnostics,
                                index,
                                self.settings.inline_diagnostics.max_severity(),
                            )
                    {
                        after = self.paint_line_problem(
                            hdc,
                            problem,
                            more,
                            index == view.cursor.line,
                            (after, y, text_right),
                            clip,
                        );
                    }
                    if last_row
                        && index == view.cursor.line
                        && let Some(label) = &blame
                    {
                        let x = after + self.scale(36);
                        if x < text_right && x >= code_left {
                            Self::label(
                                hdc,
                                label,
                                x,
                                y,
                                blame_color,
                                RECT {
                                    right: text_right,
                                    ..clip
                                },
                            );
                        }
                    }
                    // Measured only for a folded row: on a long line,
                    // x_after(row_end) measures all of it.
                    let pill_x = if folded && !cut {
                        x_after(row_end) + self.scale(6)
                    } else {
                        code_left - 1
                    };
                    if folded && !cut && pill_x >= code_left {
                        let pill_w = self.scale(22);
                        let pill_h = self.scale(13);
                        let pill_y = y + (self.line_height - pill_h) / 2;
                        let pill_bg = CreateSolidBrush(self.theme.active_bg);
                        FillRect(
                            hdc,
                            &RECT {
                                left: pill_x,
                                top: pill_y,
                                right: pill_x + pill_w,
                                bottom: pill_y + pill_h,
                            },
                            pill_bg,
                        );
                        DeleteObject(pill_bg);
                        SetTextColor(hdc, self.theme.line_number_active);
                        let dots: Vec<u16> = "...".encode_utf16().collect();
                        ExtTextOutW(
                            hdc,
                            pill_x + self.scale(3),
                            pill_y - self.scale(1),
                            0,
                            null(),
                            dots.as_ptr(),
                            dots.len() as u32,
                            null(),
                        );
                    }
                    for at in &pair_at {
                        let byte = at.byte;
                        if at.line != index || byte < anchor || byte >= shown_end {
                            continue;
                        }
                        let Some(ch) = source.get(byte..).and_then(|rest| rest.chars().next())
                        else {
                            continue;
                        };
                        let bracket = &source[byte..byte + ch.len_utf8()];
                        let color = bracket_colors
                            .iter()
                            .find(|(colored, _)| *colored == byte)
                            .map_or(self.theme.text, |&(_, color)| color);
                        pair_marks.push((
                            x_after(byte),
                            y,
                            self.text_width(hdc, bracket),
                            bracket,
                            color,
                        ));
                    }
                    for &(start, end) in tag_names.iter().filter(|(start, _)| start.line == index) {
                        let (from, to) = (start.byte.max(row_start), end.byte.min(row_end));
                        if from >= to || starts_hidden(from) {
                            continue;
                        }
                        let x1 = x_after(from) - 1;
                        let x2 = x_to(to) + 1;
                        let (top, low) = (y, (y + self.line_height).min(bottom));
                        let edge = self.scale(1).max(1);
                        if x2 > code_left && x1 < right {
                            let (x1, x2) = (x1.max(code_left), x2.min(right));
                            for side in [
                                RECT {
                                    left: x1,
                                    top,
                                    right: x2,
                                    bottom: top + edge,
                                },
                                RECT {
                                    left: x1,
                                    top: low - edge,
                                    right: x2,
                                    bottom: low,
                                },
                                RECT {
                                    left: x1,
                                    top,
                                    right: x1 + edge,
                                    bottom: low,
                                },
                                RECT {
                                    left: x2 - edge,
                                    top,
                                    right: x2,
                                    bottom: low,
                                },
                            ] {
                                Self::fill(hdc, side, tag_edge);
                            }
                        }
                    }
                    for diagnostic in tab
                        .diagnostics
                        .iter()
                        .filter(|item| item.range.start.line as usize == index)
                        .take(3)
                    {
                        let color = if diagnostic.severity == 1 {
                            self.theme.error
                        } else {
                            self.theme.warning
                        };
                        let start_byte =
                            lsp::utf16_to_byte(source, diagnostic.range.start.character);
                        let end_byte = if diagnostic.range.end.line as usize == index {
                            lsp::utf16_to_byte(source, diagnostic.range.end.character)
                        } else {
                            source.len()
                        }
                        .max(start_byte);
                        // Underlined on each row the problem reaches; an
                        // empty range gets a short mark on its own row.
                        let on_row = if end_byte > start_byte {
                            start_byte < row_end && end_byte > row_start
                        } else {
                            rows.row_of(start_byte) == row
                        };
                        if !on_row || starts_hidden(start_byte.max(row_start)) {
                            continue;
                        }
                        let x1 = x_after(start_byte.max(row_start));
                        let x2 = x_to(end_byte.min(row_end)).max(x1 + self.scale(6));
                        if x1 < right && x2 > code_left {
                            Self::fill(
                                hdc,
                                RECT {
                                    left: x1.max(code_left),
                                    top: (y + self.line_height - self.scale(2)).min(bottom),
                                    right: x2.min(right),
                                    bottom: row_bottom,
                                },
                                color,
                            );
                        }
                    }
                }
                let next = doc.next_visible_line(index);
                if next == index {
                    break;
                }
                index = next;
                first_row = 0;
            }
            DeleteObject(guide_brush);
            DeleteObject(active_guide_brush);
            DeleteObject(git_added_brush);
            DeleteObject(git_mod_brush);
            DeleteObject(git_del_brush);
            // Bracket matching: highlight the matching bracket pair.
            if !pair_marks.is_empty() {
                let match_brush = CreateSolidBrush(ui(60, 80, 120));
                for &(x, y, width, bracket, color) in &pair_marks {
                    if x < right && x >= code_left {
                        FillRect(
                            hdc,
                            &RECT {
                                left: x,
                                top: y,
                                right: (x + width).min(right),
                                bottom: (y + self.line_height).min(bottom),
                            },
                            match_brush,
                        );
                        // The fill paints over the bracket the row drew:
                        // draw it again on top, in its color.
                        SetTextColor(hdc, color);
                        let chars: Vec<u16> = bracket.encode_utf16().collect();
                        TextOutW(hdc, x, y, chars.as_ptr(), chars.len() as i32);
                    }
                }
                DeleteObject(match_brush);
            }
            // Other carets (multiple cursors) don't blink: the caret-only
            // repaint reaches just the main one.
            if self.focused
                && !self.terminal_focus
                && !self.search_input
                && !self.panel_focus
                && pane == self.focused_pane
                && !view.extra.is_empty()
            {
                let caret_brush = CreateSolidBrush(self.theme.cursor);
                for caret in &view.extra {
                    let cursor = doc.clamp(caret.cursor);
                    if doc.is_line_hidden(cursor.line) {
                        continue;
                    }
                    let Some((row, row_start, indent)) = self.locate(hwnd, pane, cursor, visible)
                    else {
                        continue;
                    };
                    let line = doc.line(cursor.line);
                    if super::super::wrap::visible_end(
                        line,
                        row_start,
                        cursor.byte,
                        right - code_left - indent + scroll_x,
                    ) < cursor.byte
                    {
                        continue;
                    }
                    let hints = self.hints_on_line(self.tab_for_pane(pane), cursor.line);
                    let x = code_left - scroll_x
                        + indent
                        + self.text_width(hdc, safe_slice_range(line, row_start, cursor.byte))
                        + self.hint_shift(hdc, &hints, row_start, cursor.byte, false);
                    let y = self.editor_top() + row as i32 * self.line_height;
                    if y < bottom && x < right && x >= code_left {
                        FillRect(
                            hdc,
                            &RECT {
                                left: x,
                                top: y,
                                right: x + self.scale(2).max(2),
                                bottom: (y + self.line_height).min(bottom),
                            },
                            caret_brush,
                        );
                    }
                }
                DeleteObject(caret_brush);
            }
            if self.focused
                && self.caret_on
                && !self.terminal_focus
                && !self.search_input
                && !self.panel_focus
                && pane == self.focused_pane
                && !self.debug_prompt_has_keyboard(hwnd)
            {
                // Its screen row, not its document line: rows above it can be
                // wrapped (several per line) or folded (one per block).
                let cursor = doc.clamp(view.cursor);
                let located = (!doc.is_line_hidden(cursor.line))
                    .then(|| self.locate(hwnd, pane, cursor, visible))
                    .flatten();
                let (x, y) = match located {
                    // On a long line, the width before the caret is known
                    // from scrolling to it (hscroll.rs): not measured again.
                    Some((row, row_start, indent)) => (
                        code_left - scroll_x
                            + indent
                            + self.row_prefix_width(hdc, doc, cursor.line, row_start, cursor.byte)
                            + self.hint_shift(
                                hdc,
                                &self.hints_on_line(self.tab_for_pane(pane), cursor.line),
                                row_start,
                                cursor.byte,
                                false,
                            ),
                        self.editor_top() + row as i32 * self.line_height,
                    ),
                    None => (right, bottom),
                };
                if y < bottom && x < right && x >= code_left {
                    let caret = CreateSolidBrush(self.theme.cursor);
                    FillRect(
                        hdc,
                        &RECT {
                            left: x,
                            top: y,
                            right: x + self.scale(2).max(2),
                            bottom: (y + self.line_height).min(bottom),
                        },
                        caret,
                    );
                    DeleteObject(caret);
                    if let Some(ghost) = &self.ghost_text {
                        let active_tab = self.tab_for_pane(pane);
                        if ghost.tab == active_tab && ghost.pos == cursor {
                            SetTextColor(hdc, self.theme.muted);
                            let first_line = ghost.text.lines().next().unwrap_or("");
                            let display = if ghost.text.contains('\n') {
                                format!("{first_line} ...")
                            } else {
                                first_line.to_string()
                            };
                            let ghost_x = x + self.scale(2).max(2);
                            if ghost_x < right && !display.is_empty() {
                                let chars: Vec<u16> = display.encode_utf16().collect();
                                TextOutW(hdc, ghost_x, y, chars.as_ptr(), chars.len() as i32);
                            }
                        }
                    }
                }
            }
            // Sticky scroll's pinned lines go over the top rows (and any
            // caret there).
            self.paint_sticky(hdc, pane, sticky, left, right);
            // The minimap goes over the text's right end, like the scrollbar.
            self.paint_minimap(hdc, hwnd, pane);
            // The scrollbar goes over the text: a thin slider with no visible
            // track, wider and lighter under the mouse.
            if let Some((track, slider)) = self.scrollbar(hwnd, pane) {
                Self::fill(hdc, track, self.theme.editor_bg);
                // Thin until it is pointed at or held.
                let held = self.scrollbar_grab.is_some() && pane == self.focused_pane;
                let (strength, width, gap) = if held {
                    (0.45, 10, 2)
                } else if self.scrollbar_hover == Some(pane) {
                    (0.35, 10, 2)
                } else {
                    (0.18, 6, 3)
                };
                let right = slider.right - self.scale(gap);
                Self::rounded_fill(
                    hdc,
                    RECT {
                        left: right - self.scale(width),
                        right,
                        ..slider
                    },
                    self.scale(width),
                    blend(self.theme.editor_bg, self.theme.text, strength),
                );
                // TODO markers along the track (todo_highlight.rs).
                self.paint_todo_marks(hdc, hwnd, pane, track);
            }
            RestoreDC(hdc, saved);
        }
    }

    /// The bracket at or just before `pane`'s caret and the one it matches
    /// (found within 500 lines), when brackets are highlighted there.
    pub(in crate::windows_app) fn bracket_pair(&self, pane: usize) -> Option<(Pos, Option<Pos>)> {
        if !self.settings.bracket_matching || pane != self.focused_pane || self.terminal_focus {
            return None;
        }
        let tab = &self.tabs[self.tab_for_pane(pane)];
        let doc = &tab.document;
        let set = super::super::bracket_colors::tab_brackets(tab);
        let view = self.view_for_pane(pane);
        let bracket_at = |byte: usize, line_idx: usize| -> Option<(char, usize)> {
            let text = doc.line(line_idx);
            if byte >= text.len() || !text.is_char_boundary(byte) {
                return None;
            }
            let ch = text[byte..].chars().next()?;
            let counted = u8::try_from(ch)
                .ok()
                .and_then(super::super::bracket_colors::bracket_bit)
                .is_some_and(|bit| set & bit != 0);
            if counted { Some((ch, byte)) } else { None }
        };
        let cursor_line = view.cursor.line;
        let cursor_byte = view.cursor.byte;
        // Check the character at the cursor, then the one before it.
        let bracket = bracket_at(cursor_byte, cursor_line).or_else(|| {
            if cursor_byte > 0 {
                let text = doc.line(cursor_line);
                let prev_byte = safe_slice_prefix(text, cursor_byte)
                    .char_indices()
                    .last()
                    .map(|(i, _)| i)?;
                bracket_at(prev_byte, cursor_line)
            } else {
                None
            }
        });
        let (ch, byte) = bracket?;
        let (open, close, forward) = match ch {
            '(' => ('(', ')', true),
            ')' => ('(', ')', false),
            '[' => ('[', ']', true),
            ']' => ('[', ']', false),
            '{' => ('{', '}', true),
            '}' => ('{', '}', false),
            _ => ('(', ')', true),
        };
        let at = Pos {
            line: cursor_line,
            byte,
        };
        Some((at, matching_bracket(doc, at, open, close, forward)))
    }
}

/// Where the bracket matching the one at `at` is, found within 500 lines:
/// scanning on from an opening bracket (`forward`) or back from a closing
/// one, counting nested pairs of `open` and `close`.
fn matching_bracket(
    doc: &Document,
    at: Pos,
    open: char,
    close: char,
    forward: bool,
) -> Option<Pos> {
    let (cursor_line, byte) = (at.line, at.byte);
    let mut depth: i32 = 0;
    let mut match_pos: Option<(usize, usize)> = None;
    if forward {
        let mut scan_line = cursor_line;
        let mut scan_start = byte;
        'outer_fwd: while scan_line < doc.line_count() && scan_line < cursor_line + 500 {
            let text = doc.line(scan_line);
            let scan_text = if scan_start < text.len() && text.is_char_boundary(scan_start) {
                &text[scan_start..]
            } else {
                ""
            };
            for (i, c) in scan_text.char_indices() {
                let abs = scan_start + i;
                if c == open {
                    depth += 1;
                }
                if c == close {
                    depth -= 1;
                }
                if depth == 0 {
                    match_pos = Some((scan_line, abs));
                    break 'outer_fwd;
                }
            }
            scan_line += 1;
            scan_start = 0;
        }
    } else {
        let mut scan_line = cursor_line;
        let mut first = true;
        'outer_bwd: loop {
            let text = doc.line(scan_line);
            // Up to and including the closing bracket itself, which
            // starts the count: left out, the first character before it
            // was taken for its match.
            let end = if first {
                byte + close.len_utf8()
            } else {
                text.len()
            };
            first = false;
            let bwd_text = safe_slice_prefix(text, end);
            // From the bracket back: stops at the match, not walking
            // the whole start of a long line first.
            for (i, c) in bwd_text.char_indices().rev() {
                if c == close {
                    depth += 1;
                }
                if c == open {
                    depth -= 1;
                }
                if depth == 0 {
                    match_pos = Some((scan_line, i));
                    break 'outer_bwd;
                }
            }
            if scan_line == 0 || cursor_line - scan_line > 500 {
                break;
            }
            scan_line -= 1;
        }
    }
    match_pos.map(|(line, byte)| Pos { line, byte })
}

/// The colors `source[from..to]` is drawn in, as (start, end, color) runs
/// in order: `base`, with each of `layers` (start, end, color, in bytes of
/// `source`) painted over the ones before it. Spaces and tabs take the color
/// of the text before them, which looks the same and keeps the runs, and so
/// the calls that draw them, few.
fn color_runs(
    source: &str,
    from: usize,
    to: usize,
    base: u32,
    layers: &[(usize, usize, u32)],
) -> Vec<(usize, usize, u32)> {
    let to = to.min(source.len());
    if from >= to {
        return Vec::new();
    }
    if layers.is_empty() {
        return vec![(from, to, base)];
    }
    let mut colors = vec![base; to - from];
    for &(start, end, color) in layers {
        let (start, end) = (start.max(from), end.min(to));
        if start < end {
            colors[start - from..end - from].fill(color);
        }
    }
    let bytes = &source.as_bytes()[from..to];
    let mut runs: Vec<(usize, usize, u32)> = Vec::new();
    for (offset, &color) in colors.iter().enumerate() {
        let byte = from + offset;
        let blank = matches!(bytes[offset], b' ' | b'\t');
        match runs.last_mut() {
            Some(run) if run.2 == color || blank => run.1 = byte + 1,
            // A run starts only where a character does.
            Some(run) if !source.is_char_boundary(byte) => run.1 = byte + 1,
            _ => runs.push((byte, byte + 1, color)),
        }
    }
    runs
}

/// Clears `App::measure_tab_width` when a pane is done being drawn, however
/// the drawing returns.
struct MeasureTabWidth<'a>(&'a std::cell::Cell<Option<usize>>);

impl Drop for MeasureTabWidth<'_> {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        let mut doc = Document::new();
        doc.seed(text);
        doc
    }

    fn at(line: usize, byte: usize) -> Pos {
        Pos { line, byte }
    }

    #[test]
    fn a_row_is_drawn_in_one_run_per_color() {
        const TEXT: u32 = 1;
        const KEYWORD: u32 = 2;
        const NAME: u32 = 3;
        // "fn" and "main" colored, the space between them kept with "fn".
        let source = "fn main()";
        let runs = color_runs(
            source,
            0,
            source.len(),
            TEXT,
            &[(0, 2, KEYWORD), (3, 7, NAME)],
        );
        assert_eq!(runs, vec![(0, 3, KEYWORD), (3, 7, NAME), (7, 9, TEXT)]);
    }

    #[test]
    fn later_layers_are_drawn_over_earlier_ones() {
        let source = "// TODO: x";
        // A comment, its marker word, then a bracket color over one byte.
        let runs = color_runs(
            source,
            0,
            source.len(),
            1,
            &[(0, 10, 2), (3, 7, 3), (9, 10, 4)],
        );
        assert_eq!(runs, vec![(0, 3, 2), (3, 7, 3), (7, 9, 2), (9, 10, 4)]);
    }

    #[test]
    fn color_runs_cover_only_what_shows_and_whole_characters() {
        let source = "a \u{e9}b c";
        // Only bytes 2..5 show: "\u{e9}" (two bytes) and "b".
        let runs = color_runs(source, 2, 5, 1, &[(4, 5, 2)]);
        assert_eq!(runs, vec![(2, 4, 1), (4, 5, 2)]);
        // Spans past what shows are cut to it, and nothing shows: no runs.
        assert_eq!(color_runs(source, 3, 3, 1, &[(0, 7, 2)]), vec![]);
        // Leading blanks start a run of the plain color.
        assert_eq!(
            color_runs("  x", 0, 3, 1, &[(2, 3, 2)]),
            vec![(0, 2, 1), (2, 3, 2)]
        );
    }

    #[test]
    fn a_closing_bracket_finds_its_opening_one() {
        let text = doc("foo(a)");
        assert_eq!(
            matching_bracket(&text, at(0, 5), '(', ')', false),
            Some(at(0, 3))
        );
        let empty = doc("()");
        assert_eq!(
            matching_bracket(&empty, at(0, 1), '(', ')', false),
            Some(at(0, 0))
        );
    }

    #[test]
    fn a_closing_bracket_skips_the_pairs_inside_it() {
        let text = doc("f(g(x))");
        assert_eq!(
            matching_bracket(&text, at(0, 6), '(', ')', false),
            Some(at(0, 1))
        );
        let lines = doc("fn main() {\n    if x { y(); }\n}");
        assert_eq!(
            matching_bracket(&lines, at(2, 0), '{', '}', false),
            Some(at(0, 10))
        );
    }

    #[test]
    fn an_opening_bracket_finds_its_closing_one() {
        let text = doc("f(g(x))");
        assert_eq!(
            matching_bracket(&text, at(0, 1), '(', ')', true),
            Some(at(0, 6))
        );
        let lines = doc("[\n  [1],\n]");
        assert_eq!(
            matching_bracket(&lines, at(0, 0), '[', ']', true),
            Some(at(2, 0))
        );
    }
}
