//! The controls in the AI Assistant's question box, for every provider:
//! the + menu (files, problems, changes; images and the web for Claude
//! Code), the mode (Claude Code's edit modes, or the project access of the
//! other providers), the model with its effort, the / command list and
//! voice typing. Design: design/claude-code-input-design.html.

use super::render::blend;
use super::theme::label_on;
use super::*;
use lightline::settings::AiProjectAccess;
use lightline::{ai, claude_code};

/// A menu open over the question box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClaudeMenu {
    Add,
    Mode,
    Model,
}

/// What a menu row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ClaudeItem {
    /// A group title; not chosen.
    Header,
    AttachFiles,
    Mention,
    Image,
    Problems,
    Changes,
    Web,
    Mode(&'static str),
    /// The project access of a provider other than Claude Code.
    Access(AiProjectAccess),
    Model(String),
    Older,
    /// Opens AI: Choose Provider.
    Provider,
    /// "" is Claude Code's own choice.
    Effort(&'static str),
    Command(String),
}

/// A row: what it does, its label and the grey text after it.
pub(super) struct ClaudeRow {
    pub(super) item: ClaudeItem,
    pub(super) label: String,
    pub(super) detail: String,
}

fn row(item: ClaudeItem, label: impl Into<String>, detail: impl Into<String>) -> ClaudeRow {
    ClaudeRow {
        item,
        label: label.into(),
        detail: detail.into(),
    }
}

/// The edit modes: name, label, what it does, the chip's mark.
pub(super) const MODE_INFO: [(&str, &str, &str); 5] = [
    (
        "manual",
        "Ask before edits",
        "Every edit and command asks you first",
    ),
    (
        "acceptEdits",
        "Accept edits",
        "Edits go in without asking; commands still ask",
    ),
    (
        "plan",
        "Plan first",
        "Reads and plans; changes nothing until you approve",
    ),
    (
        "auto",
        "Auto",
        "Claude Code decides what's safe; asks only for risky steps",
    ),
    (
        "bypassPermissions",
        "Skip all questions",
        "Edits and commands run without asking",
    ),
];

pub(super) fn mode_label(mode: &str) -> &'static str {
    MODE_INFO
        .iter()
        .find(|(name, ..)| *name == mode)
        .map_or("Ask before edits", |(_, label, _)| label)
}

/// The mode after `mode` for Shift+Tab: the first four in turn.
pub(super) fn next_mode(mode: &str) -> &'static str {
    let cycle = &claude_code::MODES[..4];
    let at = cycle.iter().position(|name| *name == mode).unwrap_or(0);
    cycle[(at + 1) % cycle.len()]
}

pub(super) fn effort_label(effort: &str) -> &'static str {
    match effort {
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "XHigh",
        "max" => "Max",
        _ => "Auto",
    }
}

/// Project access for the providers other than Claude Code: the setting,
/// its label and what it does.
pub(super) const ACCESS_INFO: [(AiProjectAccess, &str, &str); 3] = [
    (
        AiProjectAccess::Ask,
        "Ask to read the project",
        "Asks once per chat before searching and reading files",
    ),
    (
        AiProjectAccess::Always,
        "Read the project",
        "Searches and reads files without asking; edits still need review",
    ),
    (
        AiProjectAccess::Off,
        "Chat only",
        "Sees only your question and the files you attach",
    ),
];

pub(super) fn access_label(access: AiProjectAccess) -> &'static str {
    ACCESS_INFO
        .iter()
        .find(|(value, ..)| *value == access)
        .map_or("Chat only", |(_, label, _)| label)
}

/// The access's short name on the chip, so the effort still fits beside it.
pub(super) fn access_chip(access: AiProjectAccess) -> &'static str {
    match access {
        AiProjectAccess::Ask => "Ask first",
        AiProjectAccess::Always => "Reads project",
        AiProjectAccess::Off => "Chat only",
    }
}

/// The access after `access` for Shift+Tab.
pub(super) fn next_access(access: AiProjectAccess) -> AiProjectAccess {
    match access {
        AiProjectAccess::Ask => AiProjectAccess::Always,
        AiProjectAccess::Always => AiProjectAccess::Off,
        AiProjectAccess::Off => AiProjectAccess::Ask,
    }
}

/// LightLine's own commands, for the providers other than Claude Code.
const LIGHTLINE_COMMANDS: [(&str, &str); 6] = [
    ("clear", "Start a new chat"),
    ("explain", "Explain the selection, or the whole file"),
    ("fix", "Fix the bugs in the selection"),
    ("tests", "Write tests for the selection"),
    ("comments", "Add comments to the selection"),
    ("review", "Review the uncommitted changes"),
];

/// Claude Code's own commands, offered until the program lists its own.
const BUILT_IN_COMMANDS: [(&str, &str); 5] = [
    ("clear", "Start a new conversation"),
    ("compact", "Shorten the conversation to save context"),
    ("review", "Review the uncommitted changes"),
    ("init", "Write a CLAUDE.md for this project"),
    ("context", "What fills the context"),
];

/// The word after a leading "/" while it's the only thing typed.
pub(super) fn command_query(input: &str) -> Option<&str> {
    let rest = input.strip_prefix('/')?;
    (!rest.contains(char::is_whitespace)).then_some(rest)
}

/// Text that asks Claude Code to fix `problems` in `file`: line and message.
pub(super) fn problems_prompt(file: &str, problems: &[(u32, String)]) -> String {
    let mut text = format!("Fix these problems in {file}:\n");
    for (line, message) in problems {
        let message = message.lines().next().unwrap_or_default();
        text.push_str(&format!("- line {}: {message}\n", line + 1));
    }
    text
}

impl App {
    /// The AI Assistant is set to Claude Code.
    pub(super) fn claude_code_on(&self) -> bool {
        claude_code::is_endpoint(&self.settings.ai_endpoint)
    }

    /// The / list shows: Claude Code, the box focused and "/word" typed.
    pub(super) fn claude_commands_open(&self) -> bool {
        self.ai.focused && self.ai.claude_menu.is_none() && command_query(&self.ai.input).is_some()
    }

    /// The rows of the open menu, or of the / list.
    pub(super) fn claude_menu_rows(&self) -> Vec<ClaudeRow> {
        if self.claude_commands_open() {
            let query = command_query(&self.ai.input)
                .unwrap_or_default()
                .to_lowercase();
            let listed: Vec<(String, String)> = if !self.claude_code_on() {
                LIGHTLINE_COMMANDS
                    .iter()
                    .map(|(name, about)| (name.to_string(), about.to_string()))
                    .collect()
            } else if self.ai.claude_commands.is_empty() {
                BUILT_IN_COMMANDS
                    .iter()
                    .map(|(name, about)| (name.to_string(), about.to_string()))
                    .collect()
            } else {
                self.ai
                    .claude_commands
                    .iter()
                    .map(|command| (command.name.clone(), command.description.clone()))
                    .collect()
            };
            return listed
                .into_iter()
                .filter(|(name, _)| name.to_lowercase().contains(&query))
                .map(|(name, about)| {
                    row(ClaudeItem::Command(name.clone()), format!("/{name}"), about)
                })
                .collect();
        }
        match self.ai.claude_menu {
            Some(ClaudeMenu::Add) => {
                let problems = self.tab().diagnostics.len();
                let web = if self.settings.claude_code_web {
                    "On"
                } else {
                    "Off"
                };
                let claude = self.claude_code_on();
                let mut rows = vec![
                    row(ClaudeItem::Header, "Add to the question", ""),
                    row(ClaudeItem::AttachFiles, "Attach files\u{2026}", "from disk"),
                    row(ClaudeItem::Mention, "Mention a project file", "@"),
                ];
                if claude {
                    rows.push(row(
                        ClaudeItem::Image,
                        "Image or screenshot\u{2026}",
                        "a picture file",
                    ));
                }
                rows.push(row(
                    ClaudeItem::Problems,
                    "Problems in this file",
                    problems.to_string(),
                ));
                rows.push(row(ClaudeItem::Changes, "Uncommitted changes", "git diff"));
                if claude {
                    rows.push(row(ClaudeItem::Header, "The web", ""));
                    rows.push(row(ClaudeItem::Web, "Web search and pages", web));
                }
                rows
            }
            Some(ClaudeMenu::Mode) if !self.claude_code_on() => ACCESS_INFO
                .iter()
                .map(|(access, label, about)| row(ClaudeItem::Access(*access), *label, *about))
                .collect(),
            Some(ClaudeMenu::Mode) => MODE_INFO
                .iter()
                .filter(|(name, ..)| {
                    *name != "bypassPermissions" || self.settings.claude_code_allow_bypass
                })
                .map(|(name, label, about)| row(ClaudeItem::Mode(name), *label, *about))
                .collect(),
            Some(ClaudeMenu::Model) if !self.claude_code_on() => vec![
                row(ClaudeItem::Header, "Effort", ""),
                row(ClaudeItem::Effort(""), "", ""),
            ],
            Some(ClaudeMenu::Model) => {
                let mut rows = Vec::new();
                let models = &self.ai.claude_models;
                if models.is_empty() {
                    for model in claude_code::MODELS {
                        rows.push(row(
                            ClaudeItem::Model(model.into()),
                            ai::model_label(model),
                            "",
                        ));
                    }
                } else {
                    let older: Vec<_> = models
                        .iter()
                        .filter(|model| model.value.starts_with("claude-"))
                        .collect();
                    for model in models.iter().filter(|m| !m.value.starts_with("claude-")) {
                        rows.push(row(
                            ClaudeItem::Model(model.value.clone()),
                            &model.name,
                            &model.description,
                        ));
                    }
                    if !older.is_empty() {
                        let mark = if self.ai.claude_older { '▾' } else { '▸' };
                        rows.push(row(
                            ClaudeItem::Older,
                            format!("{mark} Older models ({})", older.len()),
                            "",
                        ));
                        if self.ai.claude_older {
                            for model in older {
                                rows.push(row(
                                    ClaudeItem::Model(model.value.clone()),
                                    &model.name,
                                    &model.description,
                                ));
                            }
                        }
                    }
                }
                rows.push(row(ClaudeItem::Header, "Effort", ""));
                rows.push(row(ClaudeItem::Effort(""), "", ""));
                rows.push(row(ClaudeItem::Provider, "Claude Code", "Change provider"));
                rows
            }
            None => Vec::new(),
        }
    }

    /// The effort chosen for the provider in use ("" for its own choice).
    pub(super) fn ai_effort_now(&self) -> &str {
        if self.claude_code_on() {
            &self.settings.claude_code_effort
        } else {
            &self.settings.ai_effort
        }
    }

    /// Whether the provider and model in use take an effort level.
    pub(super) fn ai_effort_offered(&self) -> bool {
        self.claude_code_on()
            || self
                .settings
                .ai_model
                .as_deref()
                .is_some_and(|model| ai::takes_effort(&self.settings.ai_endpoint, model))
    }

    /// Picks the project access (providers other than Claude Code).
    pub(super) fn ai_set_access(&mut self, access: AiProjectAccess) {
        self.settings.ai_project_access = access;
        let _ = self.settings.save();
    }

    /// The chip's name for the model in use.
    pub(super) fn claude_model_label(&self) -> String {
        if !self.claude_code_on() {
            return self
                .settings
                .ai_model
                .as_deref()
                .map(ai::model_label)
                .unwrap_or_else(|| "Choose a model".into());
        }
        let model = self.settings.ai_model.as_deref().unwrap_or("default");
        if model == "default" {
            return "Default".into();
        }
        self.ai
            .claude_models
            .iter()
            .find(|info| info.value == model)
            .map(|info| info.name.clone())
            .unwrap_or_else(|| ai::model_label(model))
    }

    fn claude_toggle_menu(&mut self, hwnd: HWND, menu: ClaudeMenu) {
        self.ai.claude_menu = (self.ai.claude_menu != Some(menu)).then_some(menu);
        self.ai.model_menu_open = false;
        self.ai.claude_menu_row = self
            .claude_menu_rows()
            .iter()
            .position(|row| self.claude_row_chosen(&row.item))
            .or_else(|| {
                self.claude_menu_rows()
                    .iter()
                    .position(|row| row.item != ClaudeItem::Header)
            })
            .unwrap_or(0);
        self.ai.claude_scroll.set(0);
        self.ai.claude_reveal.set(true);
        self.ai.focused = true;
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// The wheel over an open menu scrolls its list; true when it did.
    pub(super) fn claude_menu_scroll(&mut self, hwnd: HWND, delta: i32) -> bool {
        if self.ai.claude_menu.is_none() && !self.claude_commands_open() {
            return false;
        }
        let max = self.ai.hits.borrow().claude_scroll_max;
        let step = self.scale(40) * delta / 120;
        let scroll = (self.ai.claude_scroll.get() - step).clamp(0, max.max(0));
        if scroll != self.ai.claude_scroll.get() {
            self.ai.claude_scroll.set(scroll);
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
        true
    }

    /// The list's scrollbar thumb is dragged to `y`.
    pub(super) fn claude_thumb_drag(&mut self, hwnd: HWND, y: i32) {
        let (Some(grab), hits) = (self.ai.claude_thumb_grab, self.ai.hits.borrow()) else {
            return;
        };
        let (Some(track), Some(thumb)) = (hits.claude_track, hits.claude_thumb) else {
            return;
        };
        let room = (track.bottom - track.top) - (thumb.bottom - thumb.top);
        if room <= 0 {
            return;
        }
        let top = (y - grab - track.top).clamp(0, room);
        let scroll = (top as i64 * hits.claude_scroll_max as i64 / room as i64) as i32;
        drop(hits);
        if scroll != self.ai.claude_scroll.get() {
            self.ai.claude_scroll.set(scroll);
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
    }

    /// Whether `item` is the current choice (ticked in the menu).
    pub(super) fn claude_row_chosen(&self, item: &ClaudeItem) -> bool {
        match item {
            ClaudeItem::Mode(mode) => *mode == self.settings.claude_code_mode,
            ClaudeItem::Access(access) => *access == self.settings.ai_project_access,
            ClaudeItem::Model(model) => {
                self.settings.ai_model.as_deref().unwrap_or("default") == model
            }
            _ => false,
        }
    }

    /// Does what a row says.
    pub(super) fn claude_activate(&mut self, hwnd: HWND, item: ClaudeItem) {
        let mut close = true;
        match item {
            ClaudeItem::Header => close = false,
            ClaudeItem::AttachFiles => {
                self.ai.claude_menu = None;
                for path in open_files(hwnd, "All files\0*.*\0") {
                    self.ai_attach(hwnd, path);
                }
            }
            ClaudeItem::Mention => {
                self.ai.claude_menu = None;
                self.ai_insert("@");
                self.ai_input_changed();
            }
            ClaudeItem::Image => {
                self.ai.claude_menu = None;
                let filter = "Images\0*.png;*.jpg;*.jpeg;*.gif;*.webp\0All files\0*.*\0";
                for path in open_files(hwnd, filter) {
                    // Claude Code reads the picture itself.
                    self.ai_insert(&format!("Look at the image {}\n", display_path(&path)));
                }
            }
            ClaudeItem::Problems => {
                let problems: Vec<(u32, String)> = self
                    .tab()
                    .diagnostics
                    .iter()
                    .take(50)
                    .map(|problem| (problem.range.start.line, problem.message.clone()))
                    .collect();
                if problems.is_empty() {
                    self.status = "This file has no problems".into();
                } else {
                    let file = self
                        .doc()
                        .path
                        .as_deref()
                        .map(|path| self.ai_file_name(path))
                        .unwrap_or_else(|| "this file".into());
                    self.ai_insert(&problems_prompt(&file, &problems));
                }
            }
            // Attached as a file for every provider: asking Claude Code to
            // run `git diff` itself is refused in its Ask before edits mode.
            ClaudeItem::Changes => self.ai_attach_changes(hwnd, false),
            ClaudeItem::Web => {
                self.settings.claude_code_web = !self.settings.claude_code_web;
                let _ = self.settings.save();
                close = false;
            }
            ClaudeItem::Mode(mode) => self.ai_set_claude_mode(mode),
            ClaudeItem::Access(access) => self.ai_set_access(access),
            ClaudeItem::Model(model) => {
                self.settings.ai_model = Some(model);
                let _ = self.settings.save();
            }
            ClaudeItem::Provider => {
                self.ai.claude_menu = None;
                self.show_ai_provider(hwnd, false);
                return;
            }
            ClaudeItem::Older => {
                self.ai.claude_older = !self.ai.claude_older;
                close = false;
            }
            ClaudeItem::Effort(effort) => {
                self.ai_set_claude_effort(effort);
                close = false;
            }
            ClaudeItem::Command(name) if !self.claude_code_on() => {
                self.ai_clear_input();
                self.ai.claude_menu = None;
                self.ai_lightline_command(hwnd, &name);
            }
            ClaudeItem::Command(name) => {
                self.ai_clear_input();
                if name == "clear" {
                    self.ai_new_chat(hwnd);
                } else if name == "review" {
                    // Claude Code's own /review reviews a pull request and,
                    // sent as a question, ends without an answer.
                    self.ai_attach_changes(hwnd, true);
                } else {
                    self.ai_insert(&format!("/{name}"));
                    self.ai_send(hwnd);
                }
            }
        }
        if close {
            self.ai.claude_menu = None;
        }
        self.ai.focused = true;
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// A / command for a provider other than Claude Code: LightLine's own
    /// AI tasks.
    fn ai_lightline_command(&mut self, hwnd: HWND, name: &str) {
        match name {
            "clear" => self.ai_new_chat(hwnd),
            "explain" if self.ai_selection_label().is_some() => {
                self.ai_run_task(hwnd, AiTask::Explain);
            }
            "explain" => self.ai_run_task(hwnd, AiTask::ExplainFile),
            "fix" => self.ai_run_task(hwnd, AiTask::Fix),
            "tests" => self.ai_run_task(hwnd, AiTask::Tests),
            "comments" => self.ai_run_task(hwnd, AiTask::Comments),
            "review" => self.ai_attach_changes(hwnd, true),
            _ => {}
        }
    }

    /// Attaches the uncommitted changes (`git diff HEAD`, read on a worker)
    /// as a file; with `review`, then asks for a review of them.
    pub(super) fn ai_attach_changes(&mut self, hwnd: HWND, review: bool) {
        let Some(root) = self.workspace_root.clone() else {
            self.status = "Open a folder first: the changes come from its Git repository".into();
            return;
        };
        if review && self.ai.busy() {
            self.status = "The assistant is still answering (Esc in its box stops it)".into();
            return;
        }
        self.status = "Reading the uncommitted changes\u{2026}".into();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            tx.send(WorkerMessage::AiChanges(changes_file(&root), review));
        });
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// The worker's answer to `ai_attach_changes`.
    pub(super) fn ai_changes_ready(
        &mut self,
        hwnd: HWND,
        result: Result<PathBuf, String>,
        review: bool,
    ) {
        match result {
            Err(error) => self.status = error,
            Ok(path) => {
                let before = self.ai.attachments.len();
                self.ai_attach(hwnd, path);
                if let Some(attached) = self.ai.attachments.get_mut(before) {
                    attached.name = CHANGES_FILE.into();
                    self.status = "Attached the uncommitted changes".into();
                }
                if review {
                    self.ai_clear_input();
                    self.ai_insert("Review these uncommitted changes and point out bugs.");
                    self.ai_send(hwnd);
                }
            }
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Keys for the question box's controls; None when they don't take it.
    pub(super) fn claude_input_key(
        &mut self,
        hwnd: HWND,
        key: u32,
        ctrl: bool,
        shift: bool,
    ) -> Option<bool> {
        let menu_open = self.ai.claude_menu.is_some() || self.claude_commands_open();
        if !menu_open {
            return match key {
                k if k == VK_TAB as u32 && shift && !ctrl && !self.claude_code_on() => {
                    let next = next_access(self.settings.ai_project_access);
                    self.ai_set_access(next);
                    self.status = format!("AI Assistant: {}", access_label(next));
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                    Some(true)
                }
                k if k == VK_TAB as u32 && shift && !ctrl => {
                    let next = next_mode(&self.settings.claude_code_mode);
                    self.ai_set_claude_mode(next);
                    self.status = format!("Claude Code: {}", mode_label(next));
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                    Some(true)
                }
                // Ctrl+Shift+A: the + menu.
                0x41 if ctrl && shift => {
                    self.claude_toggle_menu(hwnd, ClaudeMenu::Add);
                    Some(true)
                }
                // Ctrl+Shift+M: voice typing.
                0x4D if ctrl && shift => {
                    start_voice_typing();
                    Some(true)
                }
                _ => None,
            };
        }
        let rows = self.claude_menu_rows();
        let selectable: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.item != ClaudeItem::Header)
            .map(|(index, _)| index)
            .collect();
        let at = selectable
            .iter()
            .position(|index| *index == self.ai.claude_menu_row)
            .unwrap_or(0);
        let handled = match key {
            k if k == VK_ESCAPE as u32 => {
                if self.ai.claude_menu.take().is_none() {
                    self.ai_clear_input();
                }
                true
            }
            k if k == VK_DOWN as u32 && !selectable.is_empty() => {
                self.ai.claude_menu_row = selectable[(at + 1) % selectable.len()];
                self.ai.claude_reveal.set(true);
                true
            }
            k if k == VK_UP as u32 && !selectable.is_empty() => {
                self.ai.claude_menu_row =
                    selectable[(at + selectable.len() - 1) % selectable.len()];
                self.ai.claude_reveal.set(true);
                true
            }
            k if (k == VK_LEFT as u32 || k == VK_RIGHT as u32)
                && self.ai.claude_menu == Some(ClaudeMenu::Model) =>
            {
                let levels = effort_levels();
                let now = levels
                    .iter()
                    .position(|level| *level == self.ai_effort_now())
                    .unwrap_or(0);
                let next = if k == VK_RIGHT as u32 {
                    (now + 1).min(levels.len() - 1)
                } else {
                    now.saturating_sub(1)
                };
                self.ai_set_claude_effort(levels[next]);
                true
            }
            k if k == VK_RETURN as u32 || (k == VK_TAB as u32 && !shift) => {
                if let Some(index) = selectable.get(at) {
                    let item = rows[*index].item.clone();
                    if k == VK_TAB as u32
                        && let ClaudeItem::Command(name) = &item
                    {
                        self.ai_clear_input();
                        self.ai_insert(&format!("/{name} "));
                    } else {
                        self.claude_activate(hwnd, item);
                    }
                }
                true
            }
            _ => {
                return if self.ai.claude_menu.is_some() {
                    Some(true)
                } else {
                    None
                };
            }
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
        Some(handled)
    }

    /// A click on a Claude Code control; true when it took the click.
    pub(super) fn claude_input_click(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        let inside =
            |rect: &RECT| x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
        let hits = self.ai.hits.borrow().clone();
        if let Some(track) = hits.claude_track.filter(inside) {
            let thumb = hits.claude_thumb.unwrap_or(track);
            if inside(&thumb) {
                self.ai.claude_thumb_grab = Some(y - thumb.top);
                unsafe { SetCapture(hwnd) };
            } else {
                // A click on the track pages toward it.
                let page = (track.bottom - track.top) * 9 / 10;
                let step = if y < thumb.top { -page } else { page };
                let scroll = (self.ai.claude_scroll.get() + step).clamp(0, hits.claude_scroll_max);
                self.ai.claude_scroll.set(scroll);
            }
            unsafe { InvalidateRect(hwnd, null(), 0) };
            return true;
        }
        if let Some((_, item)) = hits.claude_rows.iter().find(|(rect, _)| inside(rect)) {
            self.claude_activate(hwnd, item.clone());
            return true;
        }
        if hits.claude_menu.as_ref().is_some_and(inside) {
            return true;
        }
        let menu = if hits.claude_plus.as_ref().is_some_and(inside) {
            Some(ClaudeMenu::Add)
        } else if hits.claude_mode.as_ref().is_some_and(inside) {
            Some(ClaudeMenu::Mode)
        } else if hits.claude_effort.as_ref().is_some_and(inside)
            || (self.claude_code_on() && hits.model.as_ref().is_some_and(inside))
        {
            Some(ClaudeMenu::Model)
        } else {
            None
        };
        if let Some(menu) = menu {
            self.claude_toggle_menu(hwnd, menu);
            return true;
        }
        if hits.claude_mic.as_ref().is_some_and(inside) {
            self.ai.claude_menu = None;
            self.focus_ai_input();
            start_voice_typing();
            unsafe { InvalidateRect(hwnd, null(), 0) };
            return true;
        }
        if self.ai.claude_menu.take().is_some() {
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
        false
    }

    /// The controls under the text: +, the mode on the left; the effort,
    /// the model and the microphone on the right, before Send at `send_left`.
    pub(super) fn paint_claude_footer(&self, hdc: HDC, input: RECT, row_mid: i32, send_left: i32) {
        let s = |value: i32| self.scale(value);
        let open = self.ai.claude_menu;
        let lit = blend(self.theme.editor_bg, self.theme.violet, 0.25);
        let chip_rect = |left: i32, width: i32| RECT {
            left,
            top: row_mid - s(12),
            right: left + width,
            bottom: row_mid + s(12),
        };
        let mut hits = self.ai.hits.borrow_mut();
        // +
        let plus = chip_rect(input.left + s(6), s(24));
        if open == Some(ClaudeMenu::Add) {
            Self::rounded_fill(hdc, plus, s(5), lit);
        }
        self.card_outline(hdc, plus, s(5), self.theme.edge);
        self.glyph_in(hdc, DebugGlyph::Plus, self.theme.text, plus, s(12));
        hits.claude_plus = Some(plus);
        unsafe { SelectObject(hdc, self.small_font) };
        // The mode (or the project access), in its colour.
        let (label, color) = if self.claude_code_on() {
            let mode = self.claude_mode();
            let color = match mode.as_str() {
                "acceptEdits" => self.theme.green,
                "plan" => self.theme.sky,
                "auto" => self.theme.warning,
                "bypassPermissions" => self.theme.error,
                _ => blend(self.theme.violet, self.theme.text, 0.35),
            };
            (mode_label(&mode), color)
        } else {
            let access = self.settings.ai_project_access;
            let color = match access {
                AiProjectAccess::Always => self.theme.green,
                AiProjectAccess::Ask => blend(self.theme.violet, self.theme.text, 0.35),
                AiProjectAccess::Off => self.theme.muted,
            };
            (access_chip(access), color)
        };
        let chip = chip_rect(plus.right + s(6), self.text_width(hdc, label) + s(16));
        // The right side, from Send leftwards.
        let mic = chip_rect(send_left - s(4) - s(24), s(24));
        let model = self.claude_model_label();
        let model_width = self.text_width(hdc, &model) + s(26);
        let model_chip = chip_rect(mic.left - s(4) - model_width, model_width);
        let effort = format!("Effort: {}", effort_label(self.ai_effort_now()));
        let effort_width = if self.ai_effort_offered() {
            self.text_width(hdc, &effort) + s(14)
        } else {
            0
        };
        let effort_chip = chip_rect(model_chip.left - s(4) - effort_width, effort_width);
        if chip.right < model_chip.left - s(4) {
            if open == Some(ClaudeMenu::Mode) {
                Self::rounded_fill(hdc, chip, s(4), lit);
            }
            self.card_outline(hdc, chip, s(4), blend(self.theme.editor_bg, color, 0.55));
            self.label_mid(hdc, label, chip.left + s(8), row_mid, color, chip);
            hits.claude_mode = Some(chip);
        }
        if effort_width > 0 && effort_chip.left > chip.right + s(4) {
            self.label_mid(
                hdc,
                &effort,
                effort_chip.left + s(7),
                row_mid,
                blend(self.theme.warning, self.theme.muted, 0.35),
                effort_chip,
            );
            hits.claude_effort = Some(effort_chip);
        }
        if model_chip.left > chip.right + s(4) {
            if open == Some(ClaudeMenu::Model) {
                Self::rounded_fill(hdc, model_chip, s(4), lit);
            }
            self.label_ellipsis(
                hdc,
                &model,
                model_chip.left + s(8),
                row_mid - self.text_height(hdc) / 2,
                blend(self.theme.muted, self.theme.text, 0.5),
                RECT {
                    right: model_chip.right - s(18),
                    ..model_chip
                },
            );
            let chevron = if open == Some(ClaudeMenu::Model) {
                DebugGlyph::ChevronUp
            } else {
                DebugGlyph::ChevronDown
            };
            self.glyph_in(
                hdc,
                chevron,
                self.theme.muted,
                RECT {
                    left: model_chip.right - s(18),
                    right: model_chip.right - s(4),
                    ..model_chip
                },
                s(12),
            );
            hits.model = Some(model_chip);
        }
        self.paint_mic(hdc, mic);
        hits.claude_mic = Some(mic);
        unsafe { SelectObject(hdc, self.ui_font) };
    }

    // A microphone drawn with shapes: Segoe UI has no glyph for it.
    fn paint_mic(&self, hdc: HDC, rect: RECT) {
        let s = |value: i32| self.scale(value);
        let color = self.theme.muted;
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        let head = RECT {
            left: cx - s(3),
            top: cy - s(8),
            right: cx + s(3) + 1,
            bottom: cy + s(3),
        };
        Self::rounded_fill(hdc, head, s(6), color);
        let line = |rect: RECT| Self::fill(hdc, rect, color);
        let w = s(1).max(1);
        // The cradle: two sides and a bottom, then the stand.
        line(RECT {
            left: cx - s(6),
            top: cy - s(2),
            right: cx - s(6) + w,
            bottom: cy + s(3),
        });
        line(RECT {
            left: cx + s(6),
            top: cy - s(2),
            right: cx + s(6) + w,
            bottom: cy + s(3),
        });
        line(RECT {
            left: cx - s(6),
            top: cy + s(3),
            right: cx + s(6) + w,
            bottom: cy + s(3) + w,
        });
        line(RECT {
            left: cx,
            top: cy + s(3),
            right: cx + w,
            bottom: cy + s(7),
        });
        line(RECT {
            left: cx - s(3),
            top: cy + s(7),
            right: cx + s(4),
            bottom: cy + s(7) + w,
        });
    }

    /// The open menu (or the / list) above the question box.
    pub(super) fn paint_claude_menu(&self, hdc: HDC, composer: RECT, top_limit: i32) {
        let rows = self.claude_menu_rows();
        let mut hits = self.ai.hits.borrow_mut();
        hits.claude_rows.clear();
        hits.claude_menu = None;
        if rows.is_empty() {
            return;
        }
        let s = |value: i32| self.scale(value);
        let height = |row: &ClaudeRow| match row.item {
            ClaudeItem::Header => s(22),
            ClaudeItem::Provider => s(38),
            ClaudeItem::Mode(_) | ClaudeItem::Model(_) if !row.detail.is_empty() => s(40),
            _ => s(28),
        };
        // The model menu's Effort and provider rows stay put under a list
        // that scrolls; other menus scroll as a whole.
        let fixed_from = if self.ai.claude_menu == Some(ClaudeMenu::Model) {
            rows.iter()
                .position(|row| row.item == ClaudeItem::Header && row.label == "Effort")
                .unwrap_or(rows.len())
        } else {
            rows.len()
        };
        let list_full: i32 = rows[..fixed_from].iter().map(height).sum();
        let fixed: i32 = rows[fixed_from..].iter().map(height).sum();
        let bottom = composer.top - s(6);
        let room = bottom - (top_limit + s(4)) - s(8) - fixed;
        // In a short window the list gives way, so Effort and the provider
        // row always show whole.
        let list_height = list_full.min(s(MENU_LIST_MAX)).min(room).max(0);
        let scroll_max = (list_full - list_height).max(0);
        hits.claude_scroll_max = scroll_max;
        hits.claude_track = None;
        hits.claude_thumb = None;
        let scrolls = scroll_max > 0;
        let mut scroll = self.ai.claude_scroll.get();
        if self.ai.claude_reveal.replace(false) && self.ai.claude_menu_row < fixed_from {
            let above: i32 = rows[..self.ai.claude_menu_row].iter().map(height).sum();
            let below = above + height(&rows[self.ai.claude_menu_row]);
            if above < scroll {
                scroll = above;
            } else if below > scroll + list_height {
                scroll = below - list_height;
            }
        }
        let scroll = scroll.clamp(0, scroll_max);
        self.ai.claude_scroll.set(scroll);
        let total = list_height + fixed + s(8);
        let top = (bottom - total).max(top_limit + s(4));
        let (left, right) = match self.ai.claude_menu {
            Some(ClaudeMenu::Model) => {
                ((composer.right - s(330)).max(composer.left), composer.right)
            }
            Some(_) => (composer.left, (composer.left + s(360)).min(composer.right)),
            None => (composer.left, composer.right),
        };
        let card = RECT {
            left,
            top,
            right,
            bottom,
        };
        self.panel_card(
            hdc,
            card,
            s(6),
            blend(self.theme.sidebar_bg, self.theme.blue, 0.4),
            self.theme.editor_bg,
        );
        hits.claude_menu = Some(card);
        let saved = unsafe { SaveDC(hdc) };
        unsafe {
            IntersectClipRect(hdc, card.left, card.top + 1, card.right, card.bottom - 1);
            SelectObject(hdc, self.ui_font);
        }
        let list = RECT {
            left: card.left + s(1),
            top: card.top + s(4),
            right: card.right - s(1),
            bottom: card.top + s(4) + list_height,
        };
        let mut inner = (fixed_from > 0).then(|| unsafe {
            let inner = SaveDC(hdc);
            IntersectClipRect(hdc, list.left, list.top, list.right, list.bottom);
            inner
        });
        let mut y = list.top - scroll;
        for (index, entry) in rows.iter().enumerate() {
            if index == fixed_from {
                if let Some(inner) = inner.take() {
                    unsafe { RestoreDC(hdc, inner) };
                }
                y = list.bottom;
            }
            let in_list = index < fixed_from;
            let rect = RECT {
                left: card.left + s(1),
                top: y,
                right: card.right - if in_list && scrolls { s(10) } else { s(1) },
                bottom: y + height(entry),
            };
            y = rect.bottom;
            if in_list && (rect.bottom <= list.top || rect.top >= list.bottom) {
                continue;
            }
            // Only the part that shows takes clicks.
            let hit = if in_list {
                RECT {
                    top: rect.top.max(list.top),
                    bottom: rect.bottom.min(list.bottom),
                    ..rect
                }
            } else {
                rect
            };
            let middle = (rect.top + rect.bottom) / 2;
            match &entry.item {
                ClaudeItem::Header => {
                    unsafe { SelectObject(hdc, self.small_font) };
                    self.label_mid(
                        hdc,
                        &entry.label.to_uppercase(),
                        rect.left + s(10),
                        middle,
                        self.theme.muted,
                        rect,
                    );
                    unsafe { SelectObject(hdc, self.ui_font) };
                    continue;
                }
                ClaudeItem::Effort(_) => {
                    self.paint_effort_row(hdc, rect, &mut hits.claude_rows);
                    continue;
                }
                ClaudeItem::Provider => {
                    self.paint_provider_row(hdc, rect, entry, index == self.ai.claude_menu_row);
                    hits.claude_rows.push((rect, entry.item.clone()));
                    continue;
                }
                _ => {}
            }
            if index == self.ai.claude_menu_row {
                Self::fill(hdc, rect, self.theme.select_bg);
            }
            let chosen = self.claude_row_chosen(&entry.item);
            let label_left = rect.left + s(28);
            if chosen {
                self.glyph_in(
                    hdc,
                    DebugGlyph::Check,
                    self.theme.violet,
                    RECT {
                        left: rect.left + s(6),
                        right: rect.left + s(24),
                        ..rect
                    },
                    s(13),
                );
            }
            let two_lines = height(entry) > s(30);
            let label_mid = if two_lines { rect.top + s(13) } else { middle };
            let label_color = if entry.item == ClaudeItem::Mode("bypassPermissions") {
                self.theme.warning
            } else {
                self.theme.text
            };
            self.label_mid(hdc, &entry.label, label_left, label_mid, label_color, rect);
            unsafe { SelectObject(hdc, self.small_font) };
            if two_lines {
                self.label_ellipsis(
                    hdc,
                    &entry.detail,
                    label_left,
                    rect.top + s(21),
                    self.theme.muted,
                    RECT {
                        right: rect.right - s(8),
                        ..rect
                    },
                );
            } else if !entry.detail.is_empty() {
                let label_right = label_left + self.text_width(hdc, &entry.label) + s(16);
                let width = self.text_width(hdc, &entry.detail);
                let detail_left = if matches!(entry.item, ClaudeItem::Command(_)) {
                    label_right
                } else {
                    (rect.right - s(10) - width).max(label_right)
                };
                let color = if entry.item == ClaudeItem::Web && self.settings.claude_code_web {
                    self.theme.green
                } else {
                    self.theme.muted
                };
                self.label_ellipsis(
                    hdc,
                    &entry.detail,
                    detail_left,
                    middle - self.text_height(hdc) / 2,
                    color,
                    RECT {
                        right: rect.right - s(8),
                        ..rect
                    },
                );
            }
            unsafe { SelectObject(hdc, self.ui_font) };
            hits.claude_rows.push((hit, entry.item.clone()));
        }
        if let Some(inner) = inner {
            unsafe { RestoreDC(hdc, inner) };
        }
        if scrolls {
            let track = RECT {
                left: list.right - s(8),
                top: list.top + s(2),
                right: list.right - s(2),
                bottom: list.bottom - s(2),
            };
            let span = track.bottom - track.top;
            let thumb_height = (span * list_height / list_full).max(s(24)).min(span);
            let thumb_top = track.top
                + ((span - thumb_height) as i64 * scroll as i64 / scroll_max as i64) as i32;
            let thumb = RECT {
                top: thumb_top,
                bottom: thumb_top + thumb_height,
                ..track
            };
            let held = self.ai.claude_thumb_grab.is_some();
            Self::rounded_fill(
                hdc,
                thumb,
                s(3),
                blend(
                    self.theme.editor_bg,
                    self.theme.muted,
                    if held { 0.75 } else { 0.45 },
                ),
            );
            hits.claude_track = Some(track);
            hits.claude_thumb = Some(thumb);
        }
        unsafe { RestoreDC(hdc, saved) };
    }

    // The menu's footer: a line, the provider in use, and "Change provider ›".
    fn paint_provider_row(&self, hdc: HDC, rect: RECT, entry: &ClaudeRow, selected: bool) {
        let s = |value: i32| self.scale(value);
        Self::fill(
            hdc,
            RECT {
                left: rect.left + s(8),
                top: rect.top + s(4),
                right: rect.right - s(8),
                bottom: rect.top + s(4) + 1,
            },
            self.theme.edge,
        );
        let inner = RECT {
            left: rect.left + s(5),
            top: rect.top + s(8),
            right: rect.right - s(5),
            bottom: rect.bottom - s(2),
        };
        if selected {
            Self::rounded_fill(hdc, inner, s(4), self.theme.select_bg);
        }
        let middle = (inner.top + inner.bottom) / 2;
        self.glyph_in(
            hdc,
            DebugGlyph::Sparkle,
            self.theme.orange,
            RECT {
                left: inner.left + s(4),
                right: inner.left + s(22),
                ..inner
            },
            s(15),
        );
        self.label_mid(
            hdc,
            &entry.label,
            inner.left + s(28),
            middle,
            self.theme.text,
            inner,
        );
        unsafe { SelectObject(hdc, self.small_font) };
        let chevron = s(12);
        let width = self.text_width(hdc, &entry.detail);
        let chevron_left = inner.right - s(6) - chevron;
        let color = if selected {
            self.theme.text
        } else {
            self.theme.sky
        };
        self.label_mid(
            hdc,
            &entry.detail,
            chevron_left - s(2) - width,
            middle,
            color,
            inner,
        );
        self.glyph_in(
            hdc,
            DebugGlyph::ChevronRight,
            color,
            RECT {
                left: chevron_left,
                right: chevron_left + chevron,
                ..inner
            },
            chevron,
        );
        unsafe { SelectObject(hdc, self.ui_font) };
    }

    // Auto, Low … Max as one row of buttons.
    fn paint_effort_row(&self, hdc: HDC, rect: RECT, rows: &mut Vec<(RECT, ClaudeItem)>) {
        let s = |value: i32| self.scale(value);
        let levels = effort_levels();
        let inner = RECT {
            left: rect.left + s(10),
            top: rect.top + s(3),
            right: rect.right - s(10),
            bottom: rect.bottom - s(3),
        };
        let width = (inner.right - inner.left) / levels.len() as i32;
        unsafe { SelectObject(hdc, self.small_font) };
        self.card_outline(hdc, inner, s(5), self.theme.edge);
        for (index, level) in levels.iter().enumerate() {
            let cell = RECT {
                left: inner.left + width * index as i32,
                right: if index + 1 == levels.len() {
                    inner.right
                } else {
                    inner.left + width * (index as i32 + 1)
                },
                ..inner
            };
            let on = self.ai_effort_now() == *level;
            if on {
                Self::rounded_fill(hdc, cell, s(4), self.theme.violet);
            }
            let label = effort_label(level);
            let text_left = cell.left + (cell.right - cell.left - self.text_width(hdc, label)) / 2;
            let color = if on {
                label_on(self.theme.violet, 255, 255, 255)
            } else {
                self.theme.muted
            };
            self.label_mid(
                hdc,
                label,
                text_left,
                (cell.top + cell.bottom) / 2,
                color,
                cell,
            );
            rows.push((cell, ClaudeItem::Effort(level)));
        }
        unsafe { SelectObject(hdc, self.ui_font) };
    }
}

/// Auto (Claude Code's own) first, then `--effort`'s levels.
fn effort_levels() -> [&'static str; 6] {
    let [a, b, c, d, e] = claude_code::EFFORTS;
    ["", a, b, c, d, e]
}

/// The tallest a menu's list gets before it scrolls: about seven models.
const MENU_LIST_MAX: i32 = 290;

/// The name the uncommitted changes go by in the question.
const CHANGES_FILE: &str = "uncommitted-changes.diff";

/// Writes the repository's uncommitted changes at `root` to a file in the
/// temp folder, for attaching.
fn changes_file(root: &Path) -> Result<PathBuf, String> {
    let diff = workflow::git_output(root, &["diff", "HEAD", "--no-color"])?;
    if diff.trim().is_empty() {
        return Err("There are no uncommitted changes".into());
    }
    let folder = std::env::temp_dir().join("lightline-ai");
    let path = folder.join(CHANGES_FILE);
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&path, diff))
        .map_err(|error| format!("Could not keep the changes for the question: {error}"))?;
    Ok(path)
}

/// Windows' file picker for one or more files.
fn open_files(hwnd: HWND, filter: &str) -> Vec<PathBuf> {
    let mut buffer = vec![0u16; 65536];
    let filter = wide(filter);
    let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = hwnd;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.nFilterIndex = 1;
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return Vec::new();
    }
    picked_files(&buffer)
}

/// The picker's answer: one full path, or a folder then names, each ended
/// by a zero and the list by two.
fn picked_files(buffer: &[u16]) -> Vec<PathBuf> {
    let parts: Vec<String> = buffer
        .split(|unit| *unit == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![PathBuf::from(one)],
        [folder, names @ ..] => names
            .iter()
            .map(|name| Path::new(folder).join(name))
            .collect(),
    }
}

/// Starts Windows voice typing (the same as Win+H) for the focused box.
fn start_voice_typing() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LWIN,
    };
    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        key(VK_LWIN, false),
        key(0x48, false),
        key(0x48, true),
        key(VK_LWIN, true),
    ];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_tab_cycles_the_first_four_modes() {
        assert_eq!(next_mode("manual"), "acceptEdits");
        assert_eq!(next_mode("acceptEdits"), "plan");
        assert_eq!(next_mode("plan"), "auto");
        assert_eq!(next_mode("auto"), "manual");
        assert_eq!(next_mode("bypassPermissions"), "acceptEdits");
        assert_eq!(mode_label("plan"), "Plan first");
        assert_eq!(effort_label(""), "Auto");
        assert_eq!(effort_label("xhigh"), "XHigh");
    }

    #[test]
    fn the_command_list_opens_only_for_one_slash_word() {
        assert_eq!(command_query("/rev"), Some("rev"));
        assert_eq!(command_query("/"), Some(""));
        assert_eq!(command_query("/review this"), None);
        assert_eq!(command_query("hi /x"), None);
    }

    #[test]
    fn problems_become_a_request_with_lines_from_one() {
        let text = problems_prompt("src/a.rs", &[(4, "unused\nmore".into())]);
        assert_eq!(text, "Fix these problems in src/a.rs:\n- line 5: unused\n");
    }

    #[test]
    fn the_picker_answer_is_one_path_or_a_folder_with_names() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(
            picked_files(&wide("C:\\a\\b.png\0\0")),
            vec![PathBuf::from("C:\\a\\b.png")]
        );
        assert_eq!(
            picked_files(&wide("C:\\a\0x.png\0y.png\0\0")),
            vec![PathBuf::from("C:\\a\\x.png"), PathBuf::from("C:\\a\\y.png")]
        );
    }
}
