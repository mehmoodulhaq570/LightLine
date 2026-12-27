use super::super::*;
use super::{blend, process_age_ms};

// The status bar names the language the way an editor does ("Rust", not "RS"),
// falling back to the bare extension for types we have no display name for.
// Whether all of `region` lies inside `areas`.
fn region_within(region: HRGN, areas: &[RECT]) -> bool {
    unsafe {
        let allowed = CreateRectRgn(0, 0, 0, 0);
        let outside = CreateRectRgn(0, 0, 0, 0);
        if allowed.is_null() || outside.is_null() {
            DeleteObject(allowed);
            DeleteObject(outside);
            return false;
        }
        for area in areas {
            let part = CreateRectRgnIndirect(area);
            CombineRgn(allowed, allowed, part, RGN_OR);
            DeleteObject(part);
        }
        let left_over = CombineRgn(outside, region, allowed, RGN_DIFF);
        DeleteObject(allowed);
        DeleteObject(outside);
        left_over == NULLREGION
    }
}

pub(in crate::windows_app) fn language_label(path: Option<&Path>) -> String {
    let extension = path
        .and_then(Path::extension)
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    match extension.as_deref() {
        Some("rs") => "Rust".into(),
        Some("py" | "pyw") => "Python".into(),
        Some("toml") => "TOML".into(),
        Some("json" | "jsonc") => "JSON".into(),
        Some("md" | "markdown") => "Markdown".into(),
        Some("yaml" | "yml") => "YAML".into(),
        Some("js" | "mjs" | "jsx") => "JavaScript".into(),
        Some("ts" | "tsx") => "TypeScript".into(),
        Some("html" | "htm") => "HTML".into(),
        Some("css") => "CSS".into(),
        Some("c" | "h") => "C".into(),
        Some("cc" | "cpp" | "cxx" | "hpp") => "C++".into(),
        Some(other) => other.to_uppercase(),
        None => "Plain Text".into(),
    }
}

/// The status bar's left side (`App::status_left`).
pub(in crate::windows_app) struct StatusLeft {
    pub(in crate::windows_app) branch: String,
    pub(in crate::windows_app) errors: String,
    pub(in crate::windows_app) warnings: String,
    pub(in crate::windows_app) branch_x: i32,
    pub(in crate::windows_app) branch_text_x: i32,
    pub(in crate::windows_app) health_left: i32,
    pub(in crate::windows_app) error_text_x: i32,
    pub(in crate::windows_app) warning_x: i32,
    pub(in crate::windows_app) warning_text_x: i32,
    pub(in crate::windows_app) health_right: i32,
}

impl App {
    /// The status bar's left side, measured in `hdc`'s font (the small
    /// font): the branch, then the error and warning counts, each after its
    /// icon. Shared by painting and clicks.
    pub(in crate::windows_app) fn status_left(&self, hdc: HDC) -> StatusLeft {
        let s = |v: i32| self.scale(v);
        let icon = s(14);
        let branch = self.git_head_label();
        let (errors, warnings) = self.problem_counts();
        let (errors, warnings) = (errors.to_string(), warnings.to_string());
        let branch_x = s(10);
        let branch_text_x = branch_x + icon + s(5);
        let health_left = branch_text_x + self.text_width(hdc, &branch) + s(18);
        let error_text_x = health_left + icon + s(4);
        let warning_x = error_text_x + self.text_width(hdc, &errors) + s(12);
        let warning_text_x = warning_x + icon + s(4);
        let health_right = warning_text_x + self.text_width(hdc, &warnings);
        StatusLeft {
            branch,
            errors,
            warnings,
            branch_x,
            branch_text_x,
            health_left,
            error_text_x,
            warning_x,
            warning_text_x,
            health_right,
        }
    }

    /// Where "Ready" (and its dot) starts at the status bar's right end.
    pub(in crate::windows_app) fn status_ready_x(&self, hdc: HDC, rect: RECT) -> i32 {
        rect.right - self.text_width(hdc, &self.status_ready_label().0) - self.scale(16 + 14)
    }

    /// The status bar's right-hand indicator and its dot's color:
    /// "Debugging" during a debug session (the bar turns amber too), else
    /// the file's language server if it isn't running ("Starting gopls…",
    /// "gopls not installed"), else "Ready".
    fn status_ready_label(&self) -> (std::borrow::Cow<'static, str>, u32) {
        if self.debug_session_shown() {
            ("Debugging".into(), ui(245, 184, 95))
        } else if let Some((label, color)) = self.server_indicator() {
            (label.into(), color)
        } else {
            ("Ready".into(), ui(52, 211, 153))
        }
    }

    // Geometry for the bottom status bar's middle line, "Ln X, Col Y
    // Spaces: 4  UTF-8  {Language}". Shared between painting and the click
    // handler (input.rs) so clicks land on exactly what was drawn. The
    // language name is clickable, and so is the indent when it comes from
    // an .editorconfig ("Spaces: 2 · .editorconfig").
    pub(in crate::windows_app) fn status_language_control(
        &self,
        hdc: HDC,
        rect: RECT,
        editor_bottom: i32,
        chip_right: i32,
        branch_x: i32,
    ) -> StatusMiddle {
        let s = |v: i32| self.scale(v);
        let left_bound = chip_right + s(24);
        let clip_right = (branch_x - s(16)).max(left_bound);
        let (spaces, indent_size) = self.indent_style();
        let indent_label = if spaces { "Spaces" } else { "Tab Size" };
        let from_file = self
            .editorconfig_for(self.active)
            .is_some_and(|rules| rules.sets_indent());
        // "Column" in Column Selection Mode, and how many selections there
        // are when there's more than one caret.
        let carets = 1 + self.view().extra.len();
        let position = format!(
            "{}{}Ln {}, Col {}    ",
            if self.column_mode { "Column    " } else { "" },
            if carets > 1 {
                format!("{carets} selections    ")
            } else {
                String::new()
            },
            self.view().cursor.line + 1,
            self.doc().line(self.view().cursor.line)[..self.view().cursor.byte]
                .chars()
                .count()
                + 1,
        );
        let indent = if from_file {
            format!("{indent_label}: {indent_size} \u{b7} .editorconfig")
        } else {
            format!("{indent_label}: {indent_size}")
        };
        let rest = "    UTF-8    ";
        let (position_width, indent_width, rest_width) = (
            self.text_width(hdc, &position),
            self.text_width(hdc, &indent),
            self.text_width(hdc, rest),
        );
        let language = self.language_name();
        let language_width = self.text_width(hdc, &language);
        let mid_x = (clip_right - position_width - indent_width - rest_width - language_width)
            .max(left_bound);
        let indent_left = (mid_x + position_width).min(clip_right);
        let language_left = (indent_left + indent_width + rest_width).min(clip_right);
        let rect_from = |left: i32, width: i32| RECT {
            left,
            top: editor_bottom,
            right: (left + width).min(clip_right),
            bottom: rect.bottom,
        };
        StatusMiddle {
            mid_x,
            clip_right,
            position,
            indent,
            indent_rect: rect_from(indent_left, indent_width),
            indent_from_file: from_file,
            rest: rest.into(),
            rest_x: indent_left + indent_width,
            language_rect: rect_from(language_left, language_width),
        }
    }

    // Mirrors the paint-time geometry in status_language_control using a
    // throwaway HDC, the same way App::position_at_pane measures text for
    // click-to-cursor mapping outside of a paint call.
    pub(in crate::windows_app) fn click_status_language(
        &mut self,
        hwnd: HWND,
        rect: RECT,
        x: i32,
        y: i32,
    ) {
        if self.tab().is_placeholder() || self.tab().markdown.is_some() {
            return;
        }
        let editor_bottom = (rect.bottom - self.scale(STATUS)).max(0);
        let (health_left, health_right, middle, ready_x) = unsafe {
            let hdc = GetDC(hwnd);
            let old = SelectObject(hdc, self.small_font);
            let left = self.status_left(hdc);
            let (health_left, left_info_right) = (left.health_left, left.health_right);
            let ready_x = self.status_ready_x(hdc, rect);
            let middle =
                self.status_language_control(hdc, rect, editor_bottom, left_info_right, ready_x);
            SelectObject(hdc, old);
            ReleaseDC(hwnd, hdc);
            (health_left, left_info_right, middle, ready_x)
        };
        let (language_rect, indent_rect) = (middle.language_rect, middle.indent_rect);
        // The language server's state at the right end says what it's doing
        // and offers a restart.
        if x >= ready_x - self.scale(6) && !self.debug_session_shown() {
            self.server_indicator_click(hwnd);
        // The error and warning counts open the Problems list.
        } else if x >= health_left - self.scale(6) && x < health_right + self.scale(6) {
            self.show_problems(hwnd);
        } else if x >= language_rect.left && x < language_rect.right && y >= language_rect.top {
            self.show_language_pick(hwnd);
        } else if middle.indent_from_file
            && x >= indent_rect.left
            && x < indent_rect.right
            && y >= indent_rect.top
        {
            self.show_editorconfig_rules(hwnd, indent_rect.left, indent_rect.top);
        }
    }

    // VS Code's "Open Preview to the Side" glyph: a page split in two, lines
    // of text on the left half and a magnifying glass on the right.
    fn paint_preview_icon(&self, hdc: HDC, button: RECT) {
        let s = |value: i32| self.scale(value);
        let size = s(16);
        let x = button.left + (button.right - button.left - size) / 2;
        let y = button.top + (button.bottom - button.top - size) / 2;
        unsafe {
            let pen = CreatePen(PS_SOLID, (s(3) / 2).max(1), self.theme.muted);
            let old_pen = SelectObject(hdc, pen);
            let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            Rectangle(hdc, x + s(1), y + s(2), x + s(16), y + s(15));
            MoveToEx(hdc, x + s(8), y + s(2), null_mut());
            LineTo(hdc, x + s(8), y + s(15));
            for row in [5, 8, 11] {
                MoveToEx(hdc, x + s(3), y + s(row), null_mut());
                LineTo(hdc, x + s(6), y + s(row));
            }
            Ellipse(hdc, x + s(9), y + s(4), x + s(14), y + s(9));
            MoveToEx(hdc, x + s(13), y + s(8), null_mut());
            LineTo(hdc, x + s(15), y + s(12));
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            DeleteObject(pen);
        }
    }

    // When everything to redraw lies inside the focused pane (a caret blink,
    // the rows a keystroke changed, the rows a wheel scroll revealed and its
    // scrollbar) and the status bar, draws only those: the code pane and
    // whatever floats over it, and the status bar. A full frame took 3–5 ms
    // per blink, and about as long per keystroke, nearly all of it on panels
    // outside the redrawn area, which the backbuffer still holds unchanged.
    // `update` is the region to redraw, if known. False when the full frame
    // is needed.
    fn paint_code_area_only(
        &self,
        hwnd: HWND,
        hdc: HDC,
        dirty: RECT,
        window: RECT,
        update: HRGN,
    ) -> bool {
        let pane = self.focused_pane;
        let editor_bottom = (window.bottom - self.scale(STATUS)).max(0);
        let code_bottom = editor_bottom - self.terminal_panel();
        let bounds = RECT {
            left: self.pane_left(hwnd, pane),
            top: self.editor_top(),
            right: self.pane_right(hwnd, pane),
            bottom: code_bottom,
        };
        // Inside the card's border and rounded corners, the scrollbar strip
        // and the split divider: what the code pane alone draws.
        let code = RECT {
            left: bounds.left + self.scale(1).max(1),
            top: bounds.top,
            right: bounds.right - self.scale(SCROLLBAR),
            bottom: bounds.bottom - self.scale(CARD_RADIUS) - self.chrome_gap(),
        };
        let status = self.status_area(hwnd);
        // The rows a keystroke changed and the status bar have a bounding
        // box that takes in the side panel, so the region itself is checked.
        let inside = if update.is_null() {
            dirty.right > dirty.left
                && dirty.left >= self.code_left(hwnd)
                && dirty.top >= bounds.top
                && dirty.right <= code.right
                && dirty.bottom <= bounds.bottom
        } else {
            // Not the gap below the card, which the code pane leaves alone.
            let pane = RECT {
                bottom: bounds.bottom - self.chrome_gap(),
                ..bounds
            };
            region_within(update, &[pane, status])
        };
        // Past the code's own area, the card's body, border and the divider
        // are drawn too, in the full frame's order.
        let edges = !update.is_null() && !region_within(update, &[code, status]);
        // A crossfade or a diff view draws over this area differently.
        if !inside
            || self.run_choice.is_some()
            || self.run_config_panel.is_some()
            || self.ai_provider.is_some()
            || self.transition.is_some()
            || self.popup_fade.is_some()
            || self.showing_diff()
        {
            return false;
        }
        let card = self.editor_card(hwnd, editor_bottom);
        unsafe {
            if edges {
                Self::fill(hdc, dirty, self.theme.shell_bg);
                self.paint_editor_card_body(hdc, card);
            } else {
                Self::fill(hdc, dirty, self.theme.editor_bg);
            }
            let selection_bg = CreateSolidBrush(self.theme.select_bg);
            self.paint_code_pane(hdc, hwnd, pane, bounds, selection_bg);
            DeleteObject(selection_bg);
            if edges {
                if self.split_visible {
                    self.paint_pane_divider(hdc, hwnd, code_bottom);
                }
                self.card_outline(hdc, card, self.scale(CARD_RADIUS), self.theme.card_edge);
            }
            SelectObject(hdc, self.ui_font);
            if RectVisible(hdc, &status) != 0 {
                self.paint_status_bar(hdc, window, editor_bottom);
            }
        }
        self.paint_search_preview(hdc, bounds.left, bounds.right, code_bottom);
        self.faded(hdc, motion::POPUP_QUICK, || {
            self.paint_quick_open(hdc, window)
        });
        self.paint_find_widget(hdc, hwnd);
        self.paint_rename_box(hdc, hwnd);
        self.paint_signature(hdc, hwnd);
        self.paint_code_actions(hdc, hwnd);
        self.paint_hover_card(hdc, window, editor_bottom);
        self.paint_completion(hdc, window, editor_bottom);
        self.faded(hdc, motion::POPUP_CONTEXT, || {
            self.paint_editor_context_menu(hdc, hwnd)
        });
        self.paint_git_card(hdc, hwnd);
        self.paint_more_menu(hdc, hwnd);
        self.paint_hot_tip(hdc, hwnd);
        self.faded(hdc, motion::POPUP_MENU, || self.paint_menu_bar(hdc, hwnd));
        true
    }

    // The editor card: tab strip, code panes and terminal.
    fn editor_card(&self, hwnd: HWND, editor_bottom: i32) -> RECT {
        RECT {
            left: self.editor_left(),
            top: self.chrome_top(),
            right: self.editor_right(hwnd),
            bottom: editor_bottom - self.chrome_gap(),
        }
    }

    // The editor card before anything goes in it: the rounded body first,
    // then square fills for the code and gutter below the tab strip, which
    // stay clear of the rounded corners.
    fn paint_editor_card_body(&self, hdc: HDC, card: RECT) {
        let radius = self.scale(CARD_RADIUS);
        let edge = self.scale(1).max(1);
        let tab_strip_bottom = self.tab_strip_bottom();
        self.panel_card(
            hdc,
            card,
            radius,
            self.theme.card_edge,
            self.theme.editor_bg,
        );
        Self::fill(
            hdc,
            RECT {
                left: card.left + radius,
                top: tab_strip_bottom,
                right: card.right - radius,
                bottom: card.bottom - edge,
            },
            self.theme.editor_bg,
        );
        Self::fill(
            hdc,
            RECT {
                left: card.left + edge,
                top: tab_strip_bottom,
                right: card.left + self.scale(GUTTER),
                bottom: card.bottom - edge,
            },
            self.theme.editor_bg,
        );
    }

    // The line between split panes, lit while it's dragged.
    fn paint_pane_divider(&self, hdc: HDC, hwnd: HWND, code_bottom: i32) {
        let divider = self.pane_divider(hwnd);
        Self::fill(
            hdc,
            RECT {
                left: divider - self.scale(1),
                top: self.tab_strip_bottom(),
                right: divider + self.scale(1),
                bottom: code_bottom,
            },
            if self.divider_dragging {
                self.theme.blue
            } else {
                self.theme.edge
            },
        );
    }

    // The status bar along the bottom of the window, from `editor_bottom`
    // down: background, branch, problem counts, position and the last
    // status message.
    fn paint_status_bar(&self, hdc: HDC, rect: RECT, editor_bottom: i32) {
        unsafe {
            Self::fill(
                hdc,
                RECT {
                    left: 0,
                    top: editor_bottom,
                    right: rect.right,
                    bottom: rect.bottom,
                },
                if self.debug_session_shown() {
                    // Amber while debugging, as in VS Code, so a session is
                    // visible with the Run & Debug panel closed.
                    blend(self.theme.status_bg, ui(245, 166, 35), 0.22)
                } else {
                    self.theme.status_bg
                },
            );
            // Throwaway: one changed pixel, to prove the screenshot check fails.
            Self::fill(
                hdc,
                RECT {
                    left: 3,
                    top: editor_bottom + 3,
                    right: 4,
                    bottom: editor_bottom + 4,
                },
                0x0000ff,
            );
            Self::fill(
                hdc,
                RECT {
                    left: 0,
                    top: editor_bottom,
                    right: rect.right,
                    bottom: editor_bottom + self.scale(1).max(1),
                },
                self.theme.edge,
            );
            SelectObject(hdc, self.small_font);
            // The status bar's contents; its background is filled above.
            if RectVisible(
                hdc,
                &RECT {
                    left: 0,
                    top: editor_bottom,
                    right: rect.right,
                    bottom: rect.bottom,
                },
            ) != 0
            {
                // Durable repository health stays on the left; editor-specific
                // details sit on the right beside the Ready indicator.
                let bar = RECT {
                    top: editor_bottom,
                    ..rect
                };
                let middle = (bar.top + bar.bottom) / 2;
                let icon = self.scale(14);
                let icon_at = |x: i32| RECT {
                    left: x,
                    right: x + icon,
                    ..bar
                };
                let left = self.status_left(hdc);
                self.glyph_in(
                    hdc,
                    DebugGlyph::Branch,
                    self.theme.text,
                    icon_at(left.branch_x),
                    icon,
                );
                self.label_mid(
                    hdc,
                    &left.branch,
                    left.branch_text_x,
                    middle,
                    self.theme.text,
                    rect,
                );
                let (errors, warnings) = self.problem_counts();
                self.glyph_in(
                    hdc,
                    DebugGlyph::Error,
                    if errors > 0 {
                        self.theme.error
                    } else {
                        self.theme.muted
                    },
                    icon_at(left.health_left),
                    icon,
                );
                self.label_mid(
                    hdc,
                    &left.errors,
                    left.error_text_x,
                    middle,
                    self.theme.muted,
                    rect,
                );
                self.glyph_in(
                    hdc,
                    DebugGlyph::Warning,
                    if warnings > 0 {
                        self.theme.warning
                    } else {
                        self.theme.muted
                    },
                    icon_at(left.warning_x),
                    icon,
                );
                self.label_mid(
                    hdc,
                    &left.warnings,
                    left.warning_text_x,
                    middle,
                    self.theme.muted,
                    rect,
                );
                let left_info_right = left.health_right;

                let ready_x = self.status_ready_x(hdc, rect);
                let dot = self.scale(8);
                let (ready_label, ready_color) = self.status_ready_label();
                self.icons.draw_glyph(
                    hdc,
                    DebugGlyph::GutterDot,
                    ready_color,
                    ready_x,
                    middle - dot / 2,
                    dot,
                );
                self.label_mid(
                    hdc,
                    &ready_label,
                    ready_x + self.scale(14),
                    middle,
                    self.theme.text,
                    rect,
                );

                // Middle info: Ln, Col, Spaces, Encoding, Language. The language
                // name is a real clickable control (see status_language_control),
                // so it's drawn in the accent color used for other clickable
                // labels instead of blending into the plain muted text.
                // With no file open there is no document to describe, so the
                // status message may use the space up to the Ready indicator.
                let mid_x = if self.tab().is_placeholder() || self.tab().markdown.is_some() {
                    ready_x
                } else {
                    let line = self.status_language_control(
                        hdc,
                        rect,
                        editor_bottom,
                        left_info_right,
                        ready_x,
                    );
                    let label_clip = RECT {
                        left: line.mid_x,
                        top: editor_bottom,
                        right: line.clip_right,
                        bottom: rect.bottom,
                    };
                    let link = ui(80, 160, 220);
                    let muted = self.theme.muted;
                    self.label_mid(hdc, &line.position, line.mid_x, middle, muted, label_clip);
                    let indent_color = if line.indent_from_file { link } else { muted };
                    let indent_x = line.indent_rect.left;
                    self.label_mid(
                        hdc,
                        &line.indent,
                        indent_x,
                        middle,
                        indent_color,
                        label_clip,
                    );
                    self.label_mid(hdc, &line.rest, line.rest_x, middle, muted, label_clip);
                    let language = self.language_name();
                    let language_x = line.language_rect.left;
                    self.label_mid(hdc, &language, language_x, middle, link, label_clip);
                    line.mid_x
                };
                // What the last action reported ("Formatted with ...", "WSL is not
                // available ..."), shown for a few seconds in the free space
                // between the problem counts and the cursor info.
                if let Some(message) = self.fresh_status() {
                    let left = left_info_right + self.scale(24);
                    let right = mid_x - self.scale(16);
                    if right > left + self.scale(40) {
                        let lower = message.to_ascii_lowercase();
                        let failed = [
                            "fail",
                            "error",
                            "not available",
                            "could not",
                            "skipped",
                            "invalid",
                        ]
                        .iter()
                        .any(|word| lower.contains(word));
                        self.label_mid(
                            hdc,
                            message,
                            left,
                            middle,
                            if failed {
                                self.theme.error
                            } else {
                                self.theme.muted
                            },
                            RECT {
                                left,
                                top: editor_bottom,
                                right,
                                bottom: rect.bottom,
                            },
                        );
                    }
                }
            }
        }
    }

    pub(in crate::windows_app) fn paint(&mut self, hwnd: HWND) {
        // Launch to first frame, for the Welcome page: one call, once.
        if self.startup_ms.is_none() {
            self.startup_ms = Some(process_age_ms().unwrap_or(0));
        }
        self.arm_recovery();
        self.sync_terminal_motion(hwnd);
        self.sync_popup_fade(hwnd);
        unsafe {
            // The update region itself, read before BeginPaint validates it.
            let update = CreateRectRgn(0, 0, 0, 0);
            let region = if update.is_null() {
                ERROR
            } else {
                GetUpdateRgn(hwnd, update, 0)
            };
            let has_update = region == SIMPLEREGION || region == COMPLEXREGION;
            let mut ps = PAINTSTRUCT::default();
            let window_dc = BeginPaint(hwnd, &mut ps);
            // Nothing to redraw (an empty update region): the whole frame's
            // logic would run only to be clipped away.
            if region == NULLREGION {
                DeleteObject(update);
                EndPaint(hwnd, &ps);
                return;
            }
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            // Only the invalid area is drawn and copied to the screen: a caret
            // blink used to redraw the whole window twice a second. The rest
            // of the backbuffer still holds the last frame. A new backbuffer
            // is blank, so it is drawn in full.
            let mut dirty = ps.rcPaint;
            let mut fresh = false;
            if self
                .backbuffer
                .as_ref()
                .is_none_or(|buffer| buffer.width != rect.right || buffer.height != rect.bottom)
            {
                self.backbuffer = Surface::new(window_dc, rect.right, rect.bottom);
                self.transition = None;
                KillTimer(hwnd, 3);
                dirty = rect;
                fresh = true;
            }
            // Rows a wheel scroll moved in the backbuffer since the last
            // paint (scroll_blit.rs), which go to the screen with this frame.
            let moved = self.blitted.take().filter(|_| !fresh);
            let hdc = self
                .backbuffer
                .as_ref()
                .map_or(window_dc, |buffer| buffer.dc);
            // The backbuffer's DC outlives this paint, so its clip is undone
            // before the frame is copied out. It's the update region itself,
            // not its bounding box: typing redraws the editor and the status
            // bar, whose box would cover nearly the whole window. The sections
            // it misses are skipped below (`shows`).
            let clip_state = SaveDC(hdc);
            if has_update && !fresh {
                SelectClipRgn(hdc, update);
            } else {
                IntersectClipRect(hdc, dirty.left, dirty.top, dirty.right, dirty.bottom);
            }
            // Kept for the fast path's check below, then freed.
            let fast_region = if has_update && !fresh {
                update
            } else {
                null_mut()
            };
            let free_update = || {
                if !update.is_null() {
                    DeleteObject(update);
                }
            };
            // Whether any of `area` is being redrawn.
            let shows = |area: RECT| RectVisible(hdc, &area) != 0;
            let present = |hdc: HDC| {
                RestoreDC(hdc, clip_state);
                if hdc != window_dc {
                    match moved {
                        // BeginPaint's DC draws only inside the update region,
                        // which leaves out most of the moved rows. A window DC
                        // copies them and what was drawn in one go: copying
                        // each separately sent most of the pane twice.
                        Some(moved) => {
                            let both = RECT {
                                left: dirty.left.min(moved.left),
                                top: dirty.top.min(moved.top),
                                right: dirty.right.max(moved.right),
                                bottom: dirty.bottom.max(moved.bottom),
                            };
                            let screen = GetDC(hwnd);
                            BitBlt(
                                screen,
                                both.left,
                                both.top,
                                both.right - both.left,
                                both.bottom - both.top,
                                hdc,
                                both.left,
                                both.top,
                                SRCCOPY,
                            );
                            ReleaseDC(hwnd, screen);
                        }
                        None => {
                            BitBlt(
                                window_dc,
                                dirty.left,
                                dirty.top,
                                dirty.right - dirty.left,
                                dirty.bottom - dirty.top,
                                hdc,
                                dirty.left,
                                dirty.top,
                                SRCCOPY,
                            );
                        }
                    }
                }
            };
            let old_font = SelectObject(hdc, self.font);
            SelectObject(hdc, self.ui_font);
            SetBkMode(hdc, TRANSPARENT as i32);
            if self.welcome {
                self.paint_welcome(hwnd, hdc, rect);
                self.paint_hot_tip(hdc, hwnd);
                self.faded(hdc, motion::POPUP_QUICK, || {
                    self.paint_quick_open(hdc, rect)
                });
                self.paint_run_configurations(hwnd, hdc);
                self.paint_ai_provider(hwnd, hdc);
                self.faded(hdc, motion::POPUP_MENU, || self.paint_menu_bar(hdc, hwnd));
                SelectObject(hdc, old_font);
                present(hdc);
                EndPaint(hwnd, &ps);
                free_update();
                return;
            }
            let fast = self.paint_code_area_only(hwnd, hdc, dirty, rect, fast_region);
            free_update();
            if fast {
                SelectObject(hdc, old_font);
                present(hdc);
                EndPaint(hwnd, &ps);
                return;
            }
            let editor_bottom = (rect.bottom - self.scale(STATUS)).max(0);
            let code_bottom = editor_bottom - self.terminal_panel();
            let editor_left = self.editor_left();
            let gap = self.chrome_gap();
            let chrome_top = self.chrome_top();
            let tab_strip_bottom = self.tab_strip_bottom();
            let card_bottom = editor_bottom - gap;
            let card_radius = self.scale(CARD_RADIUS);
            let selection_bg = CreateSolidBrush(self.theme.select_bg);
            // The backdrop the cards float on. The rail stays flush to the
            // window edge; only the side panel and editor become cards.
            Self::fill(hdc, rect, self.theme.shell_bg);
            Self::fill(
                hdc,
                RECT {
                    left: 0,
                    top: 0,
                    right: self.scale(RAIL),
                    bottom: editor_bottom,
                },
                self.theme.rail_bg,
            );
            // Dedicated workbench header: brand at left, command center in the
            // middle, and the native window controls remain in the OS frame.
            Self::fill(
                hdc,
                RECT {
                    left: 0,
                    top: 0,
                    right: rect.right,
                    bottom: chrome_top,
                },
                self.theme.tab_bg,
            );
            Self::fill(
                hdc,
                RECT {
                    left: 0,
                    top: chrome_top - self.scale(1).max(1),
                    right: rect.right,
                    bottom: chrome_top,
                },
                self.theme.edge,
            );
            let header = RECT {
                left: 0,
                top: 0,
                right: rect.right,
                bottom: chrome_top,
            };
            if shows(header) {
                self.paint_brand(hdc, chrome_top);
                self.paint_menu_titles(hdc, hwnd);
                self.paint_title_controls(hdc, hwnd, chrome_top);
            }
            if self.sidebar_width > 0 {
                let panel = RECT {
                    left: self.scale(RAIL) + gap,
                    top: chrome_top,
                    right: self.sidebar_right(),
                    bottom: card_bottom,
                };
                self.panel_card(
                    hdc,
                    panel,
                    card_radius,
                    self.theme.card_edge,
                    self.theme.sidebar_bg,
                );
            }
            let editor_card = self.editor_card(hwnd, editor_bottom);
            self.paint_editor_card_body(hdc, editor_card);
            let tab_bg = CreateSolidBrush(self.theme.tab_bg);
            let active_bg = CreateSolidBrush(self.theme.active_bg);
            // Tab strip rides the card's rounded top, so it is drawn as a
            // rounded fill clipped to the strip's height.
            Self::rounded_fill(
                hdc,
                RECT {
                    left: editor_left + self.scale(1).max(1),
                    top: chrome_top + self.scale(1).max(1),
                    right: editor_card.right - self.scale(1).max(1),
                    bottom: tab_strip_bottom + card_radius,
                },
                card_radius,
                self.theme.tab_bg,
            );
            FillRect(
                hdc,
                &RECT {
                    left: editor_left + self.scale(1).max(1),
                    top: tab_strip_bottom - card_radius,
                    right: editor_card.right - self.scale(1).max(1),
                    bottom: tab_strip_bottom,
                },
                tab_bg,
            );
            // The breadcrumbs sit on the editor's own background; a line
            // under the tab strip, which the active tab covers, as VS Code.
            Self::fill(
                hdc,
                RECT {
                    left: editor_left + self.scale(1).max(1),
                    top: tab_strip_bottom,
                    right: editor_card.right - self.scale(1).max(1),
                    bottom: tab_strip_bottom + self.scale(BREADCRUMB_HEIGHT),
                },
                self.theme.editor_bg,
            );
            Self::fill(
                hdc,
                RECT {
                    left: editor_left + self.scale(1).max(1),
                    top: tab_strip_bottom - self.scale(1).max(1),
                    right: editor_card.right - self.scale(1).max(1),
                    bottom: tab_strip_bottom,
                },
                self.theme.edge,
            );
            // Tabs and breadcrumbs: a syntax or gutter update doesn't reach them.
            if shows(RECT {
                left: editor_left,
                top: chrome_top,
                right: editor_card.right,
                bottom: self.editor_top(),
            }) {
                for pane in 0..if self.split_visible { 2 } else { 1 } {
                    let left = self.pane_left(hwnd, pane);
                    let right = self.pane_right(hwnd, pane);
                    // Both glyphs below are centered inside the rects the mouse
                    // handler tests, so the control a click lands on is the control
                    // actually drawn there.
                    let (split_rect, more_rect) = self.pane_actions(right);
                    let tab_index = self.tab_for_pane(pane);
                    // No file is open: no "Editor > Untitled" path, no controls.
                    if self.tabs[tab_index].is_placeholder() {
                        continue;
                    }
                    let path_part = self.tabs[tab_index]
                        .display_path()
                        .and_then(Path::parent)
                        .and_then(Path::file_name)
                        .map(|part| part.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Editor".into());
                    let crumb_middle = tab_strip_bottom + self.scale(BREADCRUMB_HEIGHT) / 2;
                    SelectObject(hdc, self.small_font);
                    self.label_mid(
                        hdc,
                        &format!("{}  \u{203a}  {}", path_part, self.tab_label(tab_index)),
                        left + self.scale(18),
                        crumb_middle,
                        if pane == self.focused_pane {
                            self.theme.text
                        } else {
                            self.theme.muted
                        },
                        RECT {
                            left,
                            top: tab_strip_bottom,
                            right: split_rect.left - self.scale(6),
                            bottom: self.editor_top(),
                        },
                    );
                    SelectObject(hdc, self.ui_font);
                    for (rect, glyph) in [
                        (split_rect, DebugGlyph::SplitEditor),
                        (more_rect, DebugGlyph::More),
                    ] {
                        self.glyph_in(hdc, glyph, self.theme.muted, rect, self.scale(16));
                    }
                    if self.split_visible && pane == self.focused_pane {
                        Self::fill(
                            hdc,
                            RECT {
                                left,
                                top: tab_strip_bottom + self.scale(BREADCRUMB_HEIGHT - 2),
                                right,
                                bottom: tab_strip_bottom + self.scale(BREADCRUMB_HEIGHT),
                            },
                            self.theme.blue,
                        );
                    }
                }
                let tab_width = self.scale(TAB_WIDTH);
                for slot in 0..self.visible_tab_count(hwnd) {
                    let index = self.tab_first + slot;
                    if index >= self.tabs.len() {
                        break;
                    }
                    if self.tabs[index].is_placeholder() {
                        continue;
                    }
                    let left = editor_left + slot as i32 * tab_width;
                    if left >= editor_card.right {
                        break;
                    }
                    let bounds = RECT {
                        left,
                        top: chrome_top,
                        right: (left + tab_width).min(editor_card.right),
                        bottom: tab_strip_bottom,
                    };
                    if index != self.active && self.hot == Some(Hot::Tab(slot)) {
                        let lit = self.hot_color(self.theme.tab_bg, hover_fill());
                        Self::fill(hdc, bounds, lit);
                    }
                    if index == self.active {
                        Self::fill(hdc, bounds, self.theme.editor_bg);
                        Self::fill(
                            hdc,
                            RECT {
                                left,
                                top: chrome_top,
                                right: bounds.right,
                                bottom: chrome_top + self.scale(2),
                            },
                            self.theme.violet,
                        );
                    }
                    let use_theme = self.has_extension("material-icon-theme");
                    match self.tabs[index].display_path() {
                        Some(path) => {
                            if !self.icons.draw_for_path(
                                hdc,
                                path,
                                false,
                                false,
                                use_theme,
                                left + self.scale(11),
                                chrome_top + (self.scale(TAB_HEIGHT) - self.scale(18)) / 2,
                                self.scale(18),
                            ) {
                                self.draw_vector_file(
                                    hdc,
                                    path,
                                    left + self.scale(11),
                                    chrome_top + (self.scale(TAB_HEIGHT) - self.scale(18)) / 2,
                                    self.scale(18),
                                );
                            }
                        }
                        None => {
                            if !self.icons.draw_generic(
                                hdc,
                                GenericIcon::File,
                                left + self.scale(11),
                                chrome_top + (self.scale(TAB_HEIGHT) - self.scale(18)) / 2,
                                self.scale(18),
                            ) {
                                self.draw_vector_file(
                                    hdc,
                                    std::path::Path::new("untitled"),
                                    left + self.scale(11),
                                    chrome_top + (self.scale(TAB_HEIGHT) - self.scale(18)) / 2,
                                    self.scale(18),
                                );
                            }
                        }
                    }
                    let label = self.tab_label(index);
                    let mut chars: Vec<u16> = label.encode_utf16().collect();
                    SetTextColor(
                        hdc,
                        if index == self.active {
                            self.theme.text
                        } else {
                            self.theme.muted
                        },
                    );
                    let clip = RECT {
                        left: left + self.scale(37),
                        top: chrome_top,
                        right: (left + tab_width - self.scale(30)).min(editor_card.right),
                        bottom: tab_strip_bottom,
                    };
                    fit_with_ellipsis(hdc, &mut chars, clip.right - clip.left);
                    ExtTextOutW(
                        hdc,
                        clip.left,
                        chrome_top + (self.scale(TAB_HEIGHT) - self.text_height(hdc)) / 2,
                        ETO_CLIPPED,
                        &clip,
                        chars.as_ptr(),
                        chars.len() as u32,
                        null(),
                    );
                    self.glyph_in(
                        hdc,
                        DebugGlyph::Close,
                        if index == self.active {
                            self.theme.text
                        } else {
                            self.theme.muted
                        },
                        RECT {
                            left: left + tab_width - self.scale(30),
                            top: chrome_top,
                            right: left + tab_width - self.scale(8),
                            bottom: tab_strip_bottom,
                        },
                        self.scale(14),
                    );
                }
                // The active file's action button: run it, or preview Markdown.
                if let Some(action) = self.shown_file_action(hwnd) {
                    let button = self.file_action_rect(hwnd);
                    match action {
                        FileAction::PreviewMarkdown => {
                            // Highlighted while the preview is open, like a toggle.
                            if self.preview_beside().is_some() {
                                let size = self.scale(26);
                                let left = button.left + (button.right - button.left - size) / 2;
                                let top = button.top + (button.bottom - button.top - size) / 2;
                                Self::rounded_fill(
                                    hdc,
                                    RECT {
                                        left,
                                        top,
                                        right: left + size,
                                        bottom: top + size,
                                    },
                                    self.scale(5),
                                    self.theme.select_bg,
                                );
                            }
                            self.paint_preview_icon(hdc, button);
                        }
                        FileAction::Run => {
                            self.glyph_in(
                                hdc,
                                DebugGlyph::Start,
                                self.theme.green,
                                button,
                                self.scale(18),
                            );
                        }
                    }
                }
                self.paint_run_choice_button(hwnd, hdc);
            }

            // The search box (Ctrl+P), in the title bar.
            let command_rect = self.command_center_rect(hwnd);
            if command_rect.right > command_rect.left && shows(command_rect) {
                self.paint_command_center(hdc, hwnd);
            }
            if shows(RECT {
                left: 0,
                top: chrome_top,
                right: self.scale(RAIL),
                bottom: editor_bottom,
            }) {
                let rail_state = SaveDC(hdc);
                SetViewportOrgEx(hdc, 0, chrome_top, null_mut());
                self.paint_rail(hdc, editor_bottom - chrome_top);
                RestoreDC(hdc, rail_state);
            }
            if shows(RECT {
                left: self.scale(RAIL) + gap,
                top: chrome_top,
                right: self.sidebar_right(),
                bottom: card_bottom,
            }) {
                let sidebar_state = SaveDC(hdc);
                // Clip the side panel to its card so its contents cannot spill
                // into the gap between the cards.
                IntersectClipRect(
                    hdc,
                    self.scale(RAIL) + gap,
                    chrome_top,
                    self.sidebar_right(),
                    card_bottom,
                );
                // The panel's header is laid out 40 px tall; drawn from
                // side_origin, the clip above hides its top 5 px.
                SetViewportOrgEx(hdc, 0, self.side_origin(), null_mut());
                let sidebar_bottom = card_bottom - self.side_origin();
                if self.sidebar_width > 0 && self.side_view != SideView::Files {
                    self.paint_side_panel(hdc, self.sidebar_right(), sidebar_bottom);
                }
                if self.sidebar_width > 0 && self.side_view == SideView::Files {
                    if let Some(root) = self.workspace_root.clone()
                        && !self.directory_cache.contains_key(&root)
                    {
                        self.load_directory(&root);
                    }
                    let sidebar_clip = RECT {
                        left: self.scale(RAIL),
                        top: 0,
                        right: editor_left,
                        bottom: sidebar_bottom,
                    };
                    Self::label(
                        hdc,
                        "EXPLORER",
                        self.scale(RAIL + 16),
                        self.scale(11),
                        self.theme.muted,
                        sidebar_clip,
                    );
                    // Collapse all subfolders icon at top right
                    let collapse_all_rect = RECT {
                        left: editor_left - self.scale(48),
                        top: self.scale(10),
                        right: editor_left - self.scale(28),
                        bottom: self.scale(30),
                    };
                    self.draw_collapse_all_icon(hdc, collapse_all_rect, self.theme.muted);
                    // Collapse sidebar button at top right
                    let collapse_rect = RECT {
                        left: editor_left - self.scale(26),
                        top: self.scale(10),
                        right: editor_left - self.scale(6),
                        bottom: self.scale(30),
                    };
                    self.draw_close_icon(hdc, collapse_rect, self.theme.muted);
                    Self::fill(
                        hdc,
                        RECT {
                            left: self.scale(RAIL),
                            top: self.scale(39),
                            right: editor_left,
                            bottom: self.scale(40),
                        },
                        self.theme.edge,
                    );
                    if let Some(root) = &self.workspace_root {
                        let root_name = root
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| display_path(root));
                        let root_expanded = self.expanded_dirs.contains(root);
                        // The workspace row: 40 to EXPLORER_TOP, centred on 52.
                        let root_middle = self.scale(52);
                        self.chevron(hdc, self.scale(RAIL + 16), root_middle, root_expanded);
                        let root_clip = RECT {
                            left: self.scale(RAIL + 28),
                            top: self.scale(40),
                            right: editor_left - self.scale(96),
                            bottom: self.scale(EXPLORER_TOP),
                        };
                        self.label_mid(
                            hdc,
                            &root_name,
                            self.scale(RAIL + 28),
                            root_middle,
                            self.theme.text,
                            root_clip,
                        );
                        // Toolbar action buttons on the workspace header
                        let s = |v: i32| self.scale(v);
                        let btn_y = root_middle - s(10);
                        let btn_h = s(20);

                        // New File button
                        let rect_file = RECT {
                            left: editor_left - s(92),
                            top: btn_y,
                            right: editor_left - s(72),
                            bottom: btn_y + btn_h,
                        };
                        self.draw_new_file_icon(hdc, rect_file, self.theme.muted);

                        // New Folder button
                        let rect_folder = RECT {
                            left: editor_left - s(70),
                            top: btn_y,
                            right: editor_left - s(50),
                            bottom: btn_y + btn_h,
                        };
                        self.draw_new_folder_icon(hdc, rect_folder, self.theme.muted);

                        // Refresh button
                        let rect_refresh = RECT {
                            left: editor_left - s(48),
                            top: btn_y,
                            right: editor_left - s(28),
                            bottom: btn_y + btn_h,
                        };
                        self.draw_refresh_icon(hdc, rect_refresh, self.theme.muted);

                        // Close Workspace button
                        let rect_close = RECT {
                            left: editor_left - s(26),
                            top: btn_y,
                            right: editor_left - s(6),
                            bottom: btn_y + btn_h,
                        };
                        self.draw_close_icon(hdc, rect_close, self.theme.muted);

                        let input_is_new = self
                            .explorer_input
                            .as_ref()
                            .is_some_and(|inp| !inp.is_rename);
                        if let Some(input) = &self.explorer_input
                            && !input.is_rename
                        {
                            let top = self.scale(EXPLORER_TOP);
                            let input_rect = RECT {
                                left: self.scale(RAIL + 20),
                                top,
                                right: editor_left - self.scale(8),
                                bottom: top + self.scale(EXPLORER_ROW - 2),
                            };
                            self.panel_card(
                                hdc,
                                input_rect,
                                self.scale(4),
                                self.theme.blue,
                                ui(16, 26, 48),
                            );
                            if input.is_folder {
                                if !self.icons.draw_generic(
                                    hdc,
                                    GenericIcon::FolderOpen,
                                    self.scale(RAIL + 25),
                                    top + self.scale(2),
                                    self.scale(18),
                                ) {
                                    self.draw_vector_folder(
                                        hdc,
                                        self.scale(RAIL + 25),
                                        top + self.scale(2),
                                        self.scale(18),
                                        true,
                                    );
                                }
                            } else {
                                if !self.icons.draw_generic(
                                    hdc,
                                    GenericIcon::File,
                                    self.scale(RAIL + 25),
                                    top + self.scale(2),
                                    self.scale(18),
                                ) {
                                    self.draw_vector_file(
                                        hdc,
                                        std::path::Path::new(&input.buffer),
                                        self.scale(RAIL + 25),
                                        top + self.scale(2),
                                        self.scale(18),
                                    );
                                }
                            }
                            let text_x = self.scale(RAIL + 49);
                            Self::label(
                                hdc,
                                &input.buffer,
                                text_x,
                                top + self.scale(1),
                                self.theme.text,
                                input_rect,
                            );
                            let text_w = self.text_width(hdc, &input.buffer);
                            let caret_x = text_x + text_w;
                            if caret_x < input_rect.right - self.scale(4) {
                                Self::fill(
                                    hdc,
                                    RECT {
                                        left: caret_x,
                                        top: top + self.scale(3),
                                        right: caret_x + self.scale(2),
                                        bottom: top + self.scale(EXPLORER_ROW - 5),
                                    },
                                    self.theme.text,
                                );
                            }
                        }

                        let row_offset = if input_is_new { 1 } else { 0 };

                        for (row, item) in self
                            .explorer_rows()
                            .iter()
                            .enumerate()
                            .skip(self.explorer_first_row)
                        {
                            let top = self.scale(
                                EXPLORER_TOP
                                    + (row + row_offset - self.explorer_first_row) as i32
                                        * EXPLORER_ROW,
                            );
                            if top >= sidebar_bottom - self.scale(38) {
                                break;
                            }
                            let is_being_renamed =
                                self.explorer_input.as_ref().is_some_and(|inp| {
                                    inp.is_rename
                                        && inp.old_path.as_deref() == Some(&item.entry.path)
                                });
                            let selected = self.selected_explorer_path.as_deref()
                                == Some(&item.entry.path)
                                || self
                                    .doc()
                                    .path
                                    .as_deref()
                                    .is_some_and(|path| path == item.entry.path);
                            if !selected
                                && self.hot == Some(Hot::Explorer(row - self.explorer_first_row))
                            {
                                Self::rounded_fill(
                                    hdc,
                                    RECT {
                                        left: self.scale(RAIL + 7),
                                        top,
                                        right: editor_left - self.scale(8),
                                        bottom: top + self.scale(EXPLORER_ROW - 2),
                                    },
                                    self.scale(ROW_ROUND),
                                    self.hot_color(self.theme.sidebar_bg, hover_fill()),
                                );
                            }
                            if selected || is_being_renamed {
                                let sel_rect = RECT {
                                    left: self.scale(RAIL + 7),
                                    top,
                                    right: editor_left - self.scale(8),
                                    bottom: top + self.scale(EXPLORER_ROW - 2),
                                };
                                self.panel_card(
                                    hdc,
                                    sel_rect,
                                    self.scale(ROW_ROUND),
                                    if is_being_renamed {
                                        self.theme.blue
                                    } else {
                                        ui(48, 84, 156)
                                    },
                                    if is_being_renamed {
                                        ui(16, 26, 48)
                                    } else {
                                        ui(26, 44, 90)
                                    },
                                );
                            }
                            let name = item
                                .entry
                                .path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy();
                            // Draw subtle vertical indent guidelines for nested levels
                            for d in 0..item.depth.min(6) {
                                let guide_x = self.scale(RAIL + 23 + d as i32 * 14 + 5);
                                Self::fill(
                                    hdc,
                                    RECT {
                                        left: guide_x,
                                        top,
                                        right: guide_x + 1.max(self.scale(1)),
                                        bottom: top + self.scale(EXPLORER_ROW),
                                    },
                                    ui(38, 52, 78),
                                );
                            }

                            let left = self.scale(RAIL + 23 + item.depth.min(6) as i32 * 14);
                            if item.entry.is_dir {
                                self.chevron(
                                    hdc,
                                    left + self.scale(5),
                                    top + self.scale(EXPLORER_ROW / 2),
                                    item.expanded,
                                );
                            }
                            if !self.icons.draw_for_path(
                                hdc,
                                &item.entry.path,
                                item.entry.is_dir,
                                item.expanded,
                                self.has_extension("material-icon-theme"),
                                left + self.scale(12),
                                top + self.scale(2),
                                self.scale(18),
                            ) {
                                if item.entry.is_dir {
                                    self.draw_vector_folder(
                                        hdc,
                                        left + self.scale(12),
                                        top + self.scale(2),
                                        self.scale(18),
                                        item.expanded,
                                    );
                                } else {
                                    self.draw_vector_file(
                                        hdc,
                                        &item.entry.path,
                                        left + self.scale(12),
                                        top + self.scale(2),
                                        self.scale(18),
                                    );
                                }
                            }
                            if is_being_renamed {
                                let input_buf = self
                                    .explorer_input
                                    .as_ref()
                                    .map(|i| i.buffer.as_str())
                                    .unwrap_or("");
                                let text_x = left + self.scale(36);
                                let text_clip = RECT {
                                    left: text_x,
                                    top,
                                    right: editor_left - self.scale(10),
                                    bottom: top + self.scale(EXPLORER_ROW),
                                };
                                Self::label(
                                    hdc,
                                    input_buf,
                                    text_x,
                                    top + self.scale(1),
                                    self.theme.text,
                                    text_clip,
                                );
                                let text_w = self.text_width(hdc, input_buf);
                                let caret_x = text_x + text_w;
                                if caret_x < text_clip.right {
                                    Self::fill(
                                        hdc,
                                        RECT {
                                            left: caret_x,
                                            top: top + self.scale(1),
                                            right: caret_x + self.scale(2),
                                            bottom: top + self.scale(EXPLORER_ROW - 1),
                                        },
                                        self.theme.text,
                                    );
                                }
                            } else {
                                Self::label(
                                    hdc,
                                    &name,
                                    left + self.scale(36),
                                    top + self.scale(1),
                                    if selected {
                                        self.theme.text
                                    } else if item.entry.is_dir {
                                        self.theme.muted
                                    } else {
                                        ui(185, 205, 230)
                                    },
                                    RECT {
                                        left: left + self.scale(36),
                                        top,
                                        right: editor_left - self.scale(10),
                                        bottom: top + self.scale(EXPLORER_ROW),
                                    },
                                );
                            }
                        }
                    } else {
                        Self::label(
                            hdc,
                            "No folder opened",
                            self.scale(RAIL + 16),
                            self.scale(49),
                            self.theme.text,
                            sidebar_clip,
                        );
                        Self::label(
                            hdc,
                            "Open a folder to see its files here.",
                            self.scale(RAIL + 16),
                            self.scale(73),
                            self.theme.muted,
                            sidebar_clip,
                        );
                        let button = self.open_folder_button();
                        if button.right > button.left {
                            Self::rounded_fill(hdc, button, self.scale(6), self.theme.select_bg);
                            let label = "Open Folder (Ctrl+Shift+O)";
                            let width = self.text_width(hdc, label);
                            self.label_mid(
                                hdc,
                                label,
                                button.left + ((button.right - button.left - width) / 2).max(0),
                                (button.top + button.bottom) / 2,
                                self.theme.text,
                                button,
                            );
                        }
                    }
                }
                RestoreDC(hdc, sidebar_state);
            }
            if self.showing_diff() {
                self.paint_diff(hdc, editor_left, editor_card.right, code_bottom);
            } else {
                let divider = if self.split_visible {
                    self.pane_divider(hwnd)
                } else {
                    editor_card.right
                };
                self.paint_code_pane(
                    hdc,
                    hwnd,
                    0,
                    RECT {
                        left: editor_left,
                        top: self.editor_top(),
                        right: divider,
                        bottom: code_bottom,
                    },
                    selection_bg,
                );
                if self.split_visible {
                    self.paint_code_pane(
                        hdc,
                        hwnd,
                        1,
                        RECT {
                            left: divider,
                            top: self.editor_top(),
                            right: editor_card.right,
                            bottom: code_bottom,
                        },
                        selection_bg,
                    );
                    self.paint_pane_divider(hdc, hwnd, code_bottom);
                }
            }
            self.paint_search_preview(
                hdc,
                self.pane_left(hwnd, self.focused_pane),
                self.pane_right(hwnd, self.focused_pane),
                code_bottom,
            );
            if self.terminal_panel() > 0
                && shows(RECT {
                    left: editor_left,
                    top: code_bottom,
                    right: editor_card.right,
                    bottom: card_bottom,
                })
            {
                self.paint_terminal(hwnd, hdc, editor_left, editor_card.right, card_bottom);
            }
            // Card borders go on last: the interior fills above are square, so
            // drawing the outlines now is what keeps the rounded corners and
            // the 1px edge from being painted over.
            if self.sidebar_width > 0 {
                self.card_outline(
                    hdc,
                    RECT {
                        left: self.scale(RAIL) + gap,
                        top: chrome_top,
                        right: self.sidebar_right(),
                        bottom: card_bottom,
                    },
                    card_radius,
                    self.theme.card_edge,
                );
            }
            self.card_outline(hdc, editor_card, card_radius, self.theme.card_edge);
            if self.ai_assistant_visible {
                let ai_card = RECT {
                    left: editor_card.right + gap,
                    top: chrome_top,
                    right: rect.right - gap,
                    bottom: card_bottom,
                };
                if shows(ai_card) {
                    self.paint_ai_assistant(hdc, ai_card);
                    self.card_outline(hdc, ai_card, card_radius, self.theme.card_edge);
                }
            }
            self.paint_status_bar(hdc, rect, editor_bottom);
            DeleteObject(selection_bg);
            DeleteObject(tab_bg);
            DeleteObject(active_bg);
            if let Some(transition) = &self.transition {
                let elapsed = transition.started.elapsed().as_millis();
                if elapsed < TRANSITION_MS
                    && transition.left == editor_left
                    && transition.top == self.editor_top()
                    && transition.previous_frame.width == rect.right - editor_left
                    && transition.previous_frame.height == editor_bottom - self.editor_top()
                {
                    let left = editor_left;
                    let top = self.editor_top();
                    let width = (rect.right - left).max(0);
                    let height = (editor_bottom - top).max(0);
                    AlphaBlend(
                        hdc,
                        left,
                        top,
                        width,
                        height,
                        transition.previous_frame.dc,
                        0,
                        0,
                        width,
                        height,
                        BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: ((TRANSITION_MS - elapsed) * 255 / TRANSITION_MS)
                                as u8,
                            AlphaFormat: 0,
                        },
                    );
                } else {
                    self.transition = None;
                    KillTimer(hwnd, 3);
                }
            }
            SelectObject(hdc, self.ui_font);
            self.faded(hdc, motion::POPUP_QUICK, || {
                self.paint_quick_open(hdc, rect)
            });
            self.paint_find_widget(hdc, hwnd);
            self.paint_rename_box(hdc, hwnd);
            self.paint_signature(hdc, hwnd);
            self.paint_code_actions(hdc, hwnd);
            self.paint_hover_card(hdc, rect, editor_bottom);
            self.paint_completion(hdc, rect, editor_bottom);
            self.faded(hdc, motion::POPUP_CONTEXT, || {
                self.paint_editor_context_menu(hdc, hwnd)
            });
            self.paint_git_card(hdc, hwnd);
            self.paint_more_menu(hdc, hwnd);
            self.paint_run_choice_list(hwnd, hdc);
            self.paint_run_configurations(hwnd, hdc);
            self.paint_ai_provider(hwnd, hdc);
            self.paint_hot_tip(hdc, hwnd);
            self.faded(hdc, motion::POPUP_MENU, || self.paint_menu_bar(hdc, hwnd));
            SelectObject(hdc, old_font);
            present(hdc);
            EndPaint(hwnd, &ps);
        }
    }

    // The Explorer's header buttons, centred in their rects.
    pub(in crate::windows_app) fn draw_new_file_icon(&self, hdc: HDC, rect: RECT, color: u32) {
        self.glyph_in(hdc, DebugGlyph::NewFile, color, rect, self.scale(16));
    }

    pub(in crate::windows_app) fn draw_new_folder_icon(&self, hdc: HDC, rect: RECT, color: u32) {
        self.glyph_in(hdc, DebugGlyph::NewFolder, color, rect, self.scale(16));
    }

    pub(in crate::windows_app) fn draw_refresh_icon(&self, hdc: HDC, rect: RECT, color: u32) {
        self.glyph_in(hdc, DebugGlyph::Refresh, color, rect, self.scale(16));
    }

    pub(in crate::windows_app) fn draw_close_icon(&self, hdc: HDC, rect: RECT, color: u32) {
        self.glyph_in(hdc, DebugGlyph::Close, color, rect, self.scale(16));
    }

    pub(in crate::windows_app) fn draw_collapse_all_icon(&self, hdc: HDC, rect: RECT, color: u32) {
        self.glyph_in(hdc, DebugGlyph::CollapseAll, color, rect, self.scale(16));
    }
}

/// The status bar's middle line, in pieces (`status_language_control`).
pub(in crate::windows_app) struct StatusMiddle {
    pub mid_x: i32,
    pub clip_right: i32,
    pub position: String,
    pub indent: String,
    pub indent_rect: RECT,
    pub indent_from_file: bool,
    pub rest: String,
    pub rest_x: i32,
    pub language_rect: RECT,
}

/// Shortens `chars` to fit `max` pixels in the font selected into `hdc`,
/// ending in "…" when something was cut, so a long name never runs under a
/// button beside it.
fn fit_with_ellipsis(hdc: HDC, chars: &mut Vec<u16>, max: i32) {
    const ELLIPSIS: u16 = 0x2026;
    unsafe {
        let mut size = SIZE::default();
        GetTextExtentPoint32W(hdc, chars.as_ptr(), chars.len() as i32, &mut size);
        if size.cx <= max {
            return;
        }
        let mut dots = SIZE::default();
        GetTextExtentPoint32W(hdc, &ELLIPSIS, 1, &mut dots);
        let mut fit = 0;
        GetTextExtentExPointW(
            hdc,
            chars.as_ptr(),
            chars.len() as i32,
            (max - dots.cx).max(0),
            &mut fit,
            null_mut(),
            &mut size,
        );
        chars.truncate(fit.max(0) as usize);
        // Never leave half of a surrogate pair before the dots.
        if chars.last().is_some_and(|c| (0xD800..0xDC00).contains(c)) {
            chars.pop();
        }
        chars.push(ELLIPSIS);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    fn width(hdc: HDC, chars: &[u16]) -> i32 {
        let mut size = SIZE::default();
        unsafe { GetTextExtentPoint32W(hdc, chars.as_ptr(), chars.len() as i32, &mut size) };
        size.cx
    }

    #[test]
    fn a_long_name_is_cut_with_dots_and_a_short_one_is_not() {
        unsafe {
            let hdc = GetDC(null_mut());
            let mut long: Vec<u16> = "ARCHITECTURE-of-the-whole-thing.md"
                .encode_utf16()
                .collect();
            fit_with_ellipsis(hdc, &mut long, 100);
            assert_eq!(long.last(), Some(&0x2026));
            assert!(width(hdc, &long) <= 100);
            let mut short: Vec<u16> = "a.md".encode_utf16().collect();
            fit_with_ellipsis(hdc, &mut short, 100);
            assert_eq!(String::from_utf16_lossy(&short), "a.md");
            ReleaseDC(null_mut(), hdc);
        }
    }
}
