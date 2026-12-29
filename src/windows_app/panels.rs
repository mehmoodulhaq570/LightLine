use super::run_language::RunLanguage;
use super::*;

// Quick Open's list: centred under the title bar, as wide as the command
// center at its widest, and as tall as the rows it shows.
const QUICK_WIDTH: i32 = 520;
const QUICK_ROW: i32 = 26;
const QUICK_PAD: i32 = 4;
const QUICK_FOOTER: i32 = 30;

/// Why Run, Run test, Debug or Install debugpy can't start a Python file.
pub(super) const PYTHON_NOT_FOUND: &str = "Python was not found. Install it from https://www.python.org/downloads/, then restart LightLine. If it's installed somewhere else, pick it with Select Python interpreter in the Command Palette.";

/// Said while the user's shell is asked for its PATH.
const ASKING_FOR_PATH: &str = "Looking for your programs...";

/// Why Run can't build a C or C++ file.
pub(super) fn c_compiler_missing(cpp: bool) -> String {
    let (kind, names) = if cpp {
        ("C++", "g++ or clang++")
    } else {
        ("C", "gcc or clang")
    };
    format!(
        "No {kind} compiler was found ({names}). {}, then restart LightLine.",
        if cfg!(windows) {
            "Install MinGW-w64 or LLVM/Clang, add its bin folder to PATH"
        } else if cfg!(target_os = "macos") {
            "Install Apple's command line tools (`xcode-select --install`)"
        } else {
            "Install one with your package manager (`sudo apt install g++`)"
        }
    )
}

/// The footer's mode buttons: the prefix each types, and its name.
pub(super) const QUICK_MODES: [(char, &str); 4] = [
    ('>', "Commands"),
    ('@', "Symbols"),
    ('#', "Workspace"),
    (':', "Line"),
];

/// Where Quick Open's parts are, in the window. Painting and clicks share it.
pub(super) struct QuickLayout {
    pub(super) card: Rect,
    // The rows shown (one, for the message, when nothing matches).
    pub(super) rows: Vec<Rect>,
    pub(super) footer: Rect,
    // The mode buttons, with their prefixes; none in the pickers.
    pub(super) modes: Vec<(Rect, char)>,
}

/// The Command Palette's commands: name and the id `run_command` runs.
/// Ids are global (the menu bar uses them too); pick an unused one.
pub(super) const QUICK_COMMANDS: &[(&str, u8)] = &[
    ("Search in files", 0),
    ("Replace in Files", 63),
    ("Find TODOs in Workspace", 71),
    ("Run Rust tests", 1),
    ("Run Python File", 8),
    ("Run Active File (Ctrl+Shift+R)", 48),
    ("Stop Running Program", 49),
    ("Run: Configure / Select Saved Configuration", 50),
    ("Run: Choose the File's Language", 59),
    ("Review Git changes", 2),
    ("Open folder", 3),
    ("New file", 4),
    ("Select Python interpreter", 5),
    ("Select Python virtual environment", 6),
    // Named "Close editor split" while the editor is split (quick_commands).
    ("Split editor", 7),
    ("New Terminal (Default)", 9),
    ("New Terminal: PowerShell", 25),
    ("New Terminal: Command Prompt", 26),
    ("New Terminal: Git Bash", 27),
    ("New Terminal: WSL", 28),
    // The shells of Linux and macOS (terminal::command_offered).
    ("New Terminal: Your Shell", 84),
    ("New Terminal: bash", 85),
    ("New Terminal: zsh", 86),
    ("New Terminal: fish", 87),
    ("New Terminal: sh", 88),
    ("Terminal: Set Default to PowerShell", 29),
    ("Terminal: Set Default to Command Prompt", 30),
    ("Terminal: Set Default to Git Bash", 31),
    ("Terminal: Set Default to WSL", 32),
    ("Terminal: Set Default to Your Shell", 89),
    ("Terminal: Set Default to bash", 90),
    ("Terminal: Set Default to zsh", 91),
    ("Terminal: Set Default to fish", 92),
    ("Terminal: Set Default to sh", 93),
    ("Kill Active Terminal", 15),
    ("Restart Terminal", 10),
    ("Restart Terminal (No Profile)", 11),
    ("Go to Definition", 12),
    ("Format Document", 13),
    ("Trigger Completion", 14),
    ("Preferences: Open Settings (Ctrl+,)", 47),
    ("Open Settings (JSON)", 16),
    (
        "Open Keyboard Shortcuts (JSON)",
        super::keybindings::OPEN_KEYBINDINGS,
    ),
    ("Find in File", 17),
    ("Toggle Line Comment (Ctrl+/)", 70),
    ("Find and Replace", 18),
    ("Run C/C++ File", 19),
    ("Find All References", 20),
    ("Show Incoming Calls (Shift+Alt+H)", 81),
    ("Show Outgoing Calls", 82),
    ("Git: Stash Changes", 83),
    ("Rename Symbol (F2)", 51),
    ("Restart Language Server", 74),
    ("Quick Fix (Ctrl+.)", 52),
    ("Go to Line (Ctrl+G, :)", 62),
    ("Go to Symbol in File (@)", 53),
    ("Go to Symbol in Workspace (Ctrl+T, #)", 56),
    ("View: Problems (Ctrl+Shift+M)", 57),
    ("View: Debug Console (Ctrl+Shift+Y)", 58),
    ("Source Action...", 54),
    ("Organize Imports (Shift+Alt+O)", 55),
    ("Close Workspace", 21),
    ("New File in Workspace", 22),
    ("New Folder in Workspace", 23),
    ("Refresh Explorer", 24),
    ("Debug: Start Debugging", 33),
    ("Debug: Select Configuration", 34),
    ("Python: Install debugpy (for debugging)", 35),
    (
        "Debug: Download CodeLLDB (for Rust)",
        super::debugger::DOWNLOAD_CODELLDB,
    ),
    ("Markdown: Open Preview", 36),
    ("Markdown: Open Preview to the Side", 37),
    ("View: Toggle Word Wrap (Alt+Z)", 38),
    ("File: Toggle Auto Save", super::auto_save::TOGGLE_AUTO_SAVE),
    ("Help: Check for Updates", super::updates::CHECK_FOR_UPDATES),
    (
        "Selection: Column Selection Mode",
        super::column_select::TOGGLE_COLUMN_MODE,
    ),
    (
        "View: Move Editor Left (Ctrl+Shift+PageUp)",
        super::tab_drag::MOVE_EDITOR_LEFT,
    ),
    (
        "View: Move Editor Right (Ctrl+Shift+PageDown)",
        super::tab_drag::MOVE_EDITOR_RIGHT,
    ),
    ("Preferences: Color Theme", 39),
    ("AI: Explain Selection", 40),
    ("AI: Fix Selection", 41),
    ("AI: Write Tests for Selection", 42),
    ("AI: Add Comments to Selection", 43),
    ("AI: Explain Error at Cursor", 44),
    ("AI: Fix Error at Cursor", 45),
    ("AI: New Chat", 46),
    ("AI: Show Earlier Chats", 72),
    ("AI: Delete All Chats", 73),
    ("AI: Choose Provider\u{2026}", 64),
    ("Local History: Show File History", 65),
    ("Merge Conflict: Next Conflict", 66),
    ("Merge Conflict: Accept All Current", 67),
    ("Merge Conflict: Accept All Incoming", 68),
    ("Merge Conflict: Accept All Both", 69),
    ("AI: Set API Key\u{2026}", 60),
    ("AI: Remove API Key", 61),
];

impl App {
    pub(super) fn show_quick_open(&mut self, hwnd: Win) {
        self.quick_open = true;
        self.language_pick = false;
        self.history_pick = None;
        self.panel_focus = false;
        self.terminal_focus = false;
        self.quick_query.clear();
        self.quick_selected = 0;
        self.quick_first = 0;
        self.quick_loading = false;
        self.load_quick_files();
        hwnd.invalidate();
    }

    /// Reads the workspace's file list on a worker, for Quick Open and the
    /// AI's @ list. The last list (cleared when the workspace changes) is
    /// used until the fresh one arrives.
    pub(super) fn load_quick_files(&mut self) {
        if let Some(root) = self.workspace_root.clone() {
            self.quick_loading = self.quick_files.is_empty();
            let tx = self.worker_tx.clone();
            std::thread::spawn(move || {
                // Each file's lowercase relative path is computed here once,
                // so filtering per keystroke doesn't allocate for every file.
                let files = workflow::workspace_files(&root)
                    .into_iter()
                    .map(|path| {
                        let key = path
                            .strip_prefix(&root)
                            .unwrap_or(&path)
                            .to_string_lossy()
                            .to_ascii_lowercase();
                        (path, key)
                    })
                    .collect();
                tx.send(WorkerMessage::Files(root, files));
            });
        }
    }

    pub(super) fn quick_commands(&self) -> Vec<(&'static str, u8)> {
        let query = self
            .quick_query
            .trim_start_matches('>')
            .trim()
            .to_ascii_lowercase();
        QUICK_COMMANDS
            .iter()
            .map(|&(name, id)| match id {
                7 if self.split_visible => ("Close editor split", id),
                _ => (name, id),
            })
            .filter(|(name, _)| name.to_ascii_lowercase().contains(&query))
            .filter(|&(_, id)| terminal::command_offered(id))
            .collect()
    }

    /// Quick Open's layout for a window `client_right` wide, with `count`
    /// items. `hdc` measures the mode buttons' names.
    pub(super) fn quick_layout(&self, hdc: Dc, client_right: i32, count: usize) -> QuickLayout {
        let s = |value: i32| self.scale(value);
        let (left, right) = self.quick_span(client_right);
        let width = right - left;
        // Joined to the input above it: they share a 1 px edge.
        let top = s(WORKBENCH_HEADER - 4) - s(1).max(1);
        let shown = count.saturating_sub(self.quick_first).clamp(1, QUICK_ROWS);
        let rows = (0..shown as i32)
            .map(|row| Rect {
                left: left + s(4),
                top: top + s(QUICK_PAD) + row * s(QUICK_ROW),
                right: left + width - s(4),
                bottom: top + s(QUICK_PAD) + (row + 1) * s(QUICK_ROW),
            })
            .collect();
        let footer_top = top + s(QUICK_PAD * 2) + shown as i32 * s(QUICK_ROW);
        let footer = Rect {
            left,
            top: footer_top,
            right: left + width,
            bottom: footer_top + s(QUICK_FOOTER),
        };
        let mut modes = Vec::new();
        if !self.language_pick && self.history_pick.is_none() {
            let old = hdc.swap_font(self.small_font);
            let mut x = left + s(6);
            for (prefix, name) in QUICK_MODES {
                let width = self.text_width(hdc, &format!("{prefix}  {name}")) + s(14);
                modes.push((
                    Rect {
                        left: x,
                        top: footer.top + s(5),
                        right: x + width,
                        bottom: footer.bottom - s(5),
                    },
                    prefix,
                ));
                x += width + s(2);
            }
            hdc.use_font(old);
        }
        QuickLayout {
            card: Rect {
                left,
                top,
                right: left + width,
                bottom: footer.bottom,
            },
            rows,
            footer,
            modes,
        }
    }

    /// `quick_layout` for the window as it is, outside a paint.
    pub(super) fn quick_layout_now(&self, hwnd: Win) -> QuickLayout {
        let client = hwnd.client_rect();
        hwnd.measuring(None, |hdc| {
            self.quick_layout(hdc, client.right, self.quick_count())
        })
    }

    /// Quick Open's left and right edges, centred on the window.
    fn quick_span(&self, client_right: i32) -> (i32, i32) {
        let s = |value: i32| self.scale(value);
        let width = s(QUICK_WIDTH).min(client_right - s(32)).max(s(240));
        let left = (client_right - width) / 2;
        (left, left + width)
    }

    /// Where Quick Open's text is typed while it's open: the command
    /// center, widened to the list below it (over the menu titles, which
    /// can't be used while it's open).
    pub(super) fn quick_input_rect(&self, hwnd: Win) -> Rect {
        let client = hwnd.client_rect();
        let (left, right) = self.quick_span(client.right);
        Rect {
            left,
            right,
            ..self.command_center_rect(hwnd)
        }
    }

    /// A mode button: the query starts with `prefix` (or, when it already
    /// does, goes back to file names), keeping what was typed after it.
    pub(super) fn quick_mode(&mut self, hwnd: Win, prefix: char) {
        let rest = self
            .quick_query
            .strip_prefix(['>', '@', '#', ':'])
            .unwrap_or(&self.quick_query)
            .to_string();
        self.quick_query = if self.quick_query.starts_with(prefix) {
            rest
        } else {
            format!("{prefix}{rest}")
        };
        self.quick_selected = 0;
        self.quick_first = 0;
        self.ensure_symbols(hwnd);
        self.ensure_workspace_symbols();
        hwnd.invalidate();
    }

    pub(super) fn quick_count(&self) -> usize {
        if self.language_pick {
            self.language_picks().len()
        } else if self.history_pick.is_some() {
            self.history_picks().len()
        } else if self.quick_query.starts_with('>') {
            self.quick_commands().len()
        } else if self.quick_query.starts_with('@') {
            self.quick_symbols().len()
        } else if self.quick_query.starts_with('#') {
            self.quick_workspace_symbols().len()
        } else if self.quick_query.starts_with(':') {
            self.goto_line_items().len()
        } else {
            self.quick_matches().len()
        }
    }

    // Selects a Quick Open row, scrolling the list just enough to show it.
    pub(super) fn quick_select(&mut self, index: usize) {
        self.quick_selected = index.min(self.quick_count().saturating_sub(1));
        if self.quick_selected < self.quick_first {
            self.quick_first = self.quick_selected;
        } else if self.quick_selected >= self.quick_first + QUICK_ROWS {
            self.quick_first = self.quick_selected + 1 - QUICK_ROWS;
        }
    }

    // Mouse wheel over Quick Open scrolls its list, not the editor behind it.
    pub(super) fn scroll_quick_open(&mut self, hwnd: Win, delta: i32) {
        let max_first = self.quick_count().saturating_sub(QUICK_ROWS);
        let first = if delta > 0 {
            self.quick_first.saturating_sub(3)
        } else {
            (self.quick_first + 3).min(max_first)
        };
        if first != self.quick_first {
            self.quick_first = first;
            // Keep the selection on screen so Enter never runs a hidden row.
            let last = first + QUICK_ROWS - 1;
            self.quick_selected = self.quick_selected.clamp(first, last);
            hwnd.invalidate();
        }
    }

    /// Runs Command Palette command `id` (the numbers in `quick_commands`);
    /// the menu bar runs its commands through here too.
    pub(super) fn run_command(&mut self, hwnd: Win, id: u8) {
        match id {
            0 => self.open_project_search(hwnd),
            super::todo_highlight::FIND_TODOS => self.find_todos(hwnd),
            super::updates::CHECK_FOR_UPDATES => self.check_for_updates(hwnd),
            63 => {
                self.open_project_search(hwnd);
                self.replace_focus = !self.project_query.is_empty();
            }
            1 => self.run_project(hwnd),
            8 => self.run_python_file(hwnd),
            48 => self.run_active_file(hwnd),
            49 => self.stop_running_program(hwnd),
            50 => self.show_run_configurations(hwnd),
            59 => self.show_language_pick(hwnd),
            2 => self.show_review(hwnd),
            3 => self.open_folder(hwnd),
            4 => self.new_file(hwnd),
            5 => self.select_python_interpreter(hwnd),
            6 => self.select_python_environment(hwnd),
            7 => self.toggle_split(hwnd),
            9 => {
                self.new_terminal(hwnd, false);
            }
            15 => self.close_active_terminal(hwnd),
            10 => self.restart_terminal(hwnd, false),
            11 => self.restart_terminal(hwnd, true),
            12 => self.goto_definition(hwnd),
            20 => self.find_references(hwnd),
            81 => self.show_calls(hwnd, false),
            82 => self.show_calls(hwnd, true),
            83 => self.git_stash(hwnd),
            51 => self.start_rename(hwnd),
            74 => self.restart_language_server(hwnd),
            super::auto_save::TOGGLE_AUTO_SAVE => self.toggle_auto_save(hwnd),
            super::column_select::TOGGLE_COLUMN_MODE => self.toggle_column_mode(hwnd),
            super::tab_drag::MOVE_EDITOR_LEFT => self.move_active_tab(hwnd, false),
            super::tab_drag::MOVE_EDITOR_RIGHT => self.move_active_tab(hwnd, true),
            52 => self.request_code_actions(hwnd),
            56 => self.show_workspace_symbols(hwnd),
            62 => self.show_goto_line(hwnd),
            57 => self.show_problems(hwnd),
            58 => self.show_debug_console(hwnd),
            54 => self.request_source_actions(hwnd),
            55 => self.organize_imports(hwnd),
            53 => {
                self.show_quick_open(hwnd);
                self.quick_query = "@".into();
                self.ensure_symbols(hwnd);
            }
            13 => self.format_document(hwnd),
            14 => self.trigger_completion(hwnd),
            16 => self.open_settings(hwnd),
            super::keybindings::OPEN_KEYBINDINGS => self.open_keybindings(hwnd),
            47 => self.open_settings_panel(hwnd),
            17 => self.open_find(hwnd, false),
            70 => self.toggle_comment(hwnd),
            18 => self.open_find(hwnd, true),
            19 => self.run_c_file(hwnd),
            21 => self.close_workspace(hwnd),
            22 => {
                if let Some(root) = self.workspace_root.clone() {
                    self.start_explorer_input(root, false, false, None, hwnd);
                }
            }
            23 => {
                if let Some(root) = self.workspace_root.clone() {
                    self.start_explorer_input(root, true, false, None, hwnd);
                }
            }
            24 => {
                self.directory_cache.clear();
                self.directory_requests.clear();
                if let Some(root) = self.workspace_root.clone() {
                    self.load_directory(&root);
                }
                self.refresh(hwnd);
            }
            25..=32 | 84..=93 => self.run_shell_command(hwnd, id),
            33 => self.start_debug_session(hwnd),
            // Opens the panel and drops the picker from its launch bar.
            34 => self.show_debug_config_menu(hwnd),
            35 => self.install_debugpy(hwnd),
            super::debugger::DOWNLOAD_CODELLDB => {
                self.download_debugger(hwnd, "CodeLLDB", lightline::debug::download_codelldb)
            }
            36 => self.open_markdown_preview(hwnd, false),
            37 => self.open_markdown_preview(hwnd, true),
            38 => self.toggle_word_wrap(hwnd),
            39 => {
                let center = self.command_center_rect(hwnd);
                self.show_color_theme_menu(hwnd, center.left, center.bottom);
            }
            40 => self.ai_run_task(hwnd, AiTask::Explain),
            41 => self.ai_run_task(hwnd, AiTask::Fix),
            42 => self.ai_run_task(hwnd, AiTask::Tests),
            43 => self.ai_run_task(hwnd, AiTask::Comments),
            44 => self.ai_run_task(hwnd, AiTask::ExplainError),
            45 => self.ai_run_task(hwnd, AiTask::FixError),
            46 => {
                if !self.ai_assistant_visible {
                    self.toggle_ai_assistant(hwnd);
                }
                self.ai_new_chat(hwnd);
            }
            72 => {
                if !self.ai_assistant_visible {
                    self.toggle_ai_assistant(hwnd);
                }
                if !self.ai.history_open {
                    self.ai_toggle_history(hwnd);
                }
            }
            73 => self.ai_delete_all_chats(hwnd),
            60 => self.show_ai_provider(hwnd, true),
            64 => self.show_ai_provider(hwnd, false),
            65 => self.show_file_history(hwnd),
            66 => self.next_conflict(hwnd),
            67 => self.accept_all_conflicts(hwnd, merge_conflict::Choice::Current),
            68 => self.accept_all_conflicts(hwnd, merge_conflict::Choice::Incoming),
            69 => self.accept_all_conflicts(hwnd, merge_conflict::Choice::Both),
            61 => self.ai_remove_key(hwnd),
            _ => {}
        }
    }

    pub(super) fn activate_quick_item(&mut self, hwnd: Win, index: usize) {
        if self.language_pick {
            self.pick_language(hwnd, index);
            return;
        }
        if self.history_pick.is_some() {
            self.pick_history(hwnd, index);
            return;
        }
        if self.quick_query.starts_with('>') {
            let action = self.quick_commands().get(index).map(|(_, action)| *action);
            self.quick_open = false;
            self.backbuffer = None;
            if let Some(action) = action {
                self.run_command(hwnd, action);
            }
        } else if self.quick_query.starts_with('@') {
            self.quick_open = false;
            self.backbuffer = None;
            self.jump_to_symbol(hwnd, index);
        } else if self.quick_query.starts_with('#') {
            self.quick_open = false;
            self.backbuffer = None;
            self.jump_to_workspace_symbol(hwnd, index);
        } else if self.quick_query.starts_with(':') {
            self.quick_open = false;
            self.backbuffer = None;
            self.goto_line(hwnd);
        } else {
            let path = self.quick_matches().get(index).cloned();
            self.quick_open = false;
            if let Some(path) = path {
                self.backbuffer = None;
                self.open(hwnd, Some(path));
            }
        }
        hwnd.invalidate();
    }

    pub(super) fn open_settings(&mut self, hwnd: Win) {
        if let Some(path) = lightline::settings::Settings::settings_path() {
            if !path.exists() {
                let _ = lightline::settings::Settings::default().save();
            }
            self.reload_settings();
            self.open(hwnd, Some(path));
        }
    }

    // Re-reads settings.json and applies it, so an edit takes effect as soon
    // as the file is saved rather than on the next launch. A file that can't
    // be used keeps the current settings and says why in the status bar.
    pub(super) fn reload_settings(&mut self) -> bool {
        match lightline::settings::Settings::try_load() {
            Ok(settings) => {
                let font_changed = settings.font_size != self.settings.font_size
                    || settings.font_family != self.settings.font_family;
                lightline::syntax::set_parse_limit_kb(settings.parse_limit_kb);
                lightline::local_history::set_enabled(settings.local_history);
                lightline::ai::set_chat_effort(&settings.ai_effort);
                if settings.language_servers != self.settings.language_servers {
                    lightline::extensions::language_servers::set_overrides(
                        settings.language_servers.clone(),
                    );
                    // A server that wasn't found is looked for again with the
                    // new commands the next time its file is shown.
                    self.lsp_failed_at
                        .retain(|(language, _), _| !matches!(language, LspLanguage::Extension(_)));
                }
                let symbol_font_changed =
                    settings.terminal_symbol_font != self.settings.terminal_symbol_font;
                let auto_save_changed = settings.auto_save != self.settings.auto_save
                    || settings.auto_save_delay != self.settings.auto_save_delay;
                self.settings = settings;
                if auto_save_changed {
                    self.auto_save_mode_changed(self.hwnd);
                }
                if symbol_font_changed {
                    self.reset_terminal_symbol_font();
                }
                if font_changed {
                    self.set_metrics(self.dpi, self.zoom);
                }
                // The chosen theme and the colors overrides, as now saved
                // (a hand edit of "colorTheme" switches theme too).
                let (theme, extension) = Self::build_theme(&self.settings);
                let hwnd = self.hwnd;
                self.apply_theme(hwnd, theme, extension);
                true
            }
            Err(error) => {
                self.status = error;
                false
            }
        }
    }

    pub(super) fn open_project_search(&mut self, hwnd: Win) {
        if self.workspace_root.is_none() {
            self.status = "Open a workspace to search files".into();
            hwnd.invalidate();
            return;
        }
        self.welcome = false;
        self.set_sidebar_visible(hwnd, true);
        self.side_view = SideView::Search;
        self.close_diff();
        self.search_input = true;
        self.replace_focus = false;
        self.panel_focus = true;
        self.terminal_focus = false;
        self.panel_first = 0;
        self.panel_selected = 0;
        self.update_title(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn quick_matches(&self) -> Vec<PathBuf> {
        let query = self.quick_query.to_ascii_lowercase();
        self.quick_files
            .iter()
            .filter(|(_, key)| key.contains(&query))
            .take(50)
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub(super) fn search_project(&mut self) {
        let Some(root) = self.workspace_root.clone() else {
            self.status = "Open a workspace to search files".into();
            return;
        };
        let query = self.project_query.clone();
        if query.is_empty() {
            self.cancel_search();
            self.search_results.clear();
            return;
        }
        let matcher = match Matcher::new(&query, self.search_options) {
            Ok(matcher) => matcher,
            Err(error) => {
                self.cancel_search();
                self.search_results.clear();
                self.status = error;
                return;
            }
        };
        // Submitting the query hands keyboard control to the results list so
        // Up/Down can move the selection and Enter can open the active hit.
        self.search_input = false;
        self.panel_focus = true;
        self.cancel_search();
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        self.status = format!("Searching for {query}...");
        self.panel_selected = 0;
        self.panel_first = 0;
        let tx = self.worker_tx.clone();
        // Find TODOs in Workspace lists only markers in comments.
        let comments_only =
            self.search_options.regex && query == super::todo_highlight::TODO_PATTERN;
        std::thread::spawn(move || {
            let hits = if comments_only {
                workflow::search_workspace_where(
                    &root,
                    &matcher,
                    &cancel,
                    &lightline::text_search::in_comment,
                )
            } else {
                workflow::search_workspace_with_cancel(&root, &matcher, &cancel)
            };
            tx.send(WorkerMessage::Search(root, query, cancel, hits));
        });
    }

    pub(super) fn cancel_search(&mut self) {
        if let Some(cancel) = self.search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the PATH that programs are looked up in is known. On Linux
    /// and macOS the user's shell may have to be asked first (`user_path`);
    /// `again` then runs once it has answered, if the same file is open. Of
    /// several only the latest does.
    pub(super) fn path_known(&mut self, hwnd: Win, again: super::ask::AfterSave) -> bool {
        if lightline::user_path::is_complete() {
            return true;
        }
        self.ask_for_path();
        self.after_path = Some((self.doc().id(), again));
        self.status = ASKING_FOR_PATH.into();
        hwnd.invalidate();
        false
    }

    /// Has a worker ask for the PATH, unless one does already.
    pub(super) fn ask_for_path(&mut self) {
        if std::mem::replace(&mut self.asking_for_path, true) {
            return;
        }
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            lightline::user_path::complete();
            tx.send(WorkerMessage::PathKnown);
        });
    }

    // Single entry point for the Run button/shortcut: dispatches on the
    // active file's language instead of always assuming a Cargo workspace,
    // which previously made Run silently no-op (or run the wrong thing) for
    // Python and C/C++ files.
    pub(super) fn run_active_file(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.run_active_file(hwnd))) {
            return;
        }
        if self.run_selected_configuration(hwnd) {
            return;
        }
        let language = self.run_language();
        if language == Some(RunLanguage::Python) {
            self.run_python_file(hwnd);
        } else if matches!(language, Some(RunLanguage::C | RunLanguage::Cpp)) {
            self.run_c_file(hwnd);
        } else if let Some(runner) = language.and_then(RunLanguage::runner) {
            if !self.save_if_dirty(hwnd, Box::new(|app, hwnd| app.run_active_file(hwnd))) {
                self.status = "Save the file before running it".into();
                self.refresh(hwnd);
                return;
            }
            let Some(file) = self.doc().path.clone() else {
                return;
            };
            match lightline::runner::prepare_as(&file, runner) {
                Ok(plan) => self.run_language_plan(hwnd, plan),
                Err(error) => {
                    self.show_run_error(hwnd, error);
                }
            }
        } else {
            self.status = "Run supports Python, C, C++, JavaScript, TypeScript, Go and Rust: pick this file's language in the status bar".into();
            hwnd.invalidate();
        }
    }

    pub(super) fn run_project(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.run_project(hwnd))) {
            return;
        }
        // Cargo reads the files from disk.
        self.finish_background_save(hwnd);
        let root = self
            .doc()
            .path
            .as_deref()
            .and_then(|file| file.parent())
            .and_then(|folder| {
                folder
                    .ancestors()
                    .find(|folder| folder.join("Cargo.toml").is_file())
            })
            .map(Path::to_path_buf)
            .or_else(|| {
                self.workspace_root
                    .clone()
                    .filter(|root| root.join("Cargo.toml").is_file())
            });
        let Some(root) = root else {
            self.status = "Open a Rust workspace to run tests".into();
            hwnd.invalidate();
            return;
        };
        let Some(cargo) = workflow::resolve_command("cargo") else {
            self.status =
                "Cargo was not found on PATH. Install Rust (rustup.rs) and restart LightLine."
                    .into();
            hwnd.invalidate();
            return;
        };
        self.run_language_plan(
            hwnd,
            lightline::runner::RunPlan {
                cwd: PathBuf::from(display_path(&root)),
                commands: vec![lightline::runner::RunCommand {
                    program: cargo,
                    arguments: vec!["test".into(), "--offline".into()],
                }],
            },
        );
    }

    pub(super) fn run_c_file(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.run_c_file(hwnd))) {
            return;
        }
        let language = self.run_language();
        if !matches!(language, Some(RunLanguage::C | RunLanguage::Cpp)) {
            self.status = "Open a C/C++ file to run it".into();
            hwnd.invalidate();
            return;
        }
        if !self.save_if_dirty(hwnd, Box::new(|app, hwnd| app.run_c_file(hwnd))) {
            self.status = "Save the file before running it".into();
            hwnd.invalidate();
            return;
        }
        let Some(file) = self.doc().path.clone() else {
            self.status = "Save the file before running it".into();
            hwnd.invalidate();
            return;
        };
        let is_cpp = language == Some(RunLanguage::Cpp);
        let Some(compiler) = workflow::detect_c_compiler(is_cpp) else {
            self.show_run_error(hwnd, c_compiler_missing(is_cpp));
            return;
        };
        self.check_c_syntax(file.clone(), compiler, is_cpp);
        let source = PathBuf::from(display_path(&file));
        let output = match lightline::runner::c_program(&source) {
            Ok(output) => output,
            Err(error) => {
                self.show_run_error(hwnd, error.to_string());
                return;
            }
        };
        let mut arguments: Vec<std::ffi::OsString> = vec![
            // The language is said, not left to the extension: the file may
            // have been picked as C or C++.
            "-x".into(),
            if is_cpp { "c++" } else { "c" }.into(),
            source.clone().into(),
            "-o".into(),
            output.clone().into(),
        ];
        arguments.extend(lightline::runner::c_link_options());
        self.run_language_plan(
            hwnd,
            lightline::runner::RunPlan {
                cwd: source.parent().unwrap_or(Path::new(".")).to_path_buf(),
                commands: vec![
                    lightline::runner::RunCommand {
                        program: workflow::resolve_command(compiler)
                            .unwrap_or_else(|| compiler.into()),
                        arguments,
                    },
                    lightline::runner::RunCommand {
                        program: output,
                        arguments: Vec::new(),
                    },
                ],
            },
        );
    }

    pub(super) fn run_python_file(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.run_python_file(hwnd))) {
            return;
        }
        if self.run_language() != Some(RunLanguage::Python) {
            self.status = "Open a Python file to run it".into();
            hwnd.invalidate();
            return;
        }
        if !self.save_if_dirty(hwnd, Box::new(|app, hwnd| app.run_python_file(hwnd))) {
            self.status = "Save the Python file before running it".into();
            hwnd.invalidate();
            return;
        }
        let Some(file) = self.doc().path.clone() else {
            self.status = "Save the Python file before running it".into();
            hwnd.invalidate();
            return;
        };
        let root = workflow::python_project_root(&file, self.workspace_root.as_deref());
        let Some(interpreter) = self.resolve_python_interpreter(&root) else {
            self.show_run_error(hwnd, PYTHON_NOT_FOUND.into());
            return;
        };
        self.run_language_plan(
            hwnd,
            lightline::runner::RunPlan {
                cwd: PathBuf::from(display_path(&root)),
                commands: vec![lightline::runner::RunCommand {
                    program: PathBuf::from(display_path(&interpreter)),
                    arguments: vec!["-u".into(), display_path(&file).into()],
                }],
            },
        );
    }

    // The interpreter Run Python File and Python debugging use: the one the
    // user selected, else a .venv near `root` or python on PATH, remembered
    // once found.
    pub(super) fn resolve_python_interpreter(&mut self, root: &Path) -> Option<PathBuf> {
        if let Some(interpreter) = self.python_interpreter.clone() {
            return Some(interpreter);
        }
        let detected = workflow::detect_python_interpreter(Some(root))?;
        self.python_interpreter = Some(detected.clone());
        self.status = format!("Using Python interpreter {}", detected.to_string_lossy());
        Some(detected)
    }

    // Installs debugpy into the interpreter Python debugging uses, in the
    // Output tab so pip's progress and any error stay visible.
    pub(super) fn install_debugpy(&mut self, hwnd: Win) {
        if lightline::debug::DOWNLOADS_DEBUGPY {
            self.download_debugger(hwnd, "debugpy", lightline::debug::download_debugpy);
            return;
        }
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.install_debugpy(hwnd))) {
            return;
        }
        let root = match self.doc().path.clone() {
            Some(file) => workflow::python_project_root(&file, self.workspace_root.as_deref()),
            None => self
                .workspace_root
                .clone()
                .unwrap_or_else(|| PathBuf::from(".")),
        };
        let Some(interpreter) = self.resolve_python_interpreter(&root) else {
            self.error(hwnd, &PYTHON_NOT_FOUND);
            return;
        };
        let command = format!(
            "{} -m pip install debugpy",
            terminal::program_command(&display_path(&interpreter))
        );
        self.run_in_terminal(hwnd, &command);
    }

    // Runs the same syntax check as run_c_file, but on every save instead of
    // only on Run, so a C/C++ error shows up as soon as VS Code-style LSP
    // diagnostics would for Rust/Python, not only once the user tries to run.
    pub(super) fn check_c_syntax_on_save(&mut self, path: &Path) {
        if !is_c_family_path(path) {
            return;
        }
        let is_cpp = is_cpp_path(path);
        if let Some(compiler) = workflow::detect_c_compiler(is_cpp) {
            self.check_c_syntax(path.to_path_buf(), compiler, is_cpp);
        }
    }

    // C/C++ has no LSP wired up (see Tab::lsp_language), so this is the only
    // source of the same squiggly-underline error/warning feedback Rust and
    // Python get: a quick `-fsyntax-only` compile, off the UI thread, whose
    // diagnostics land in tab.diagnostics exactly like an LSP response would.
    fn check_c_syntax(&mut self, file: PathBuf, compiler: &'static str, is_cpp: bool) {
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let diagnostics = workflow::c_syntax_diagnostics(&file, compiler, is_cpp);
            tx.send(WorkerMessage::CDiagnostics(file, diagnostics));
        });
    }

    pub(super) fn show_review(&mut self, hwnd: Win) {
        if self.workspace_root.is_none() {
            self.status = "Open a Git workspace to review changes".into();
            hwnd.invalidate();
            return;
        }
        self.welcome = false;
        self.cancel_search();
        self.search_input = false;
        self.terminal_focus = false;
        self.update_title(hwnd);
        self.set_sidebar_visible(hwnd, true);
        self.side_view = SideView::Review;
        self.panel_focus = true;
        self.panel_selected = 0;
        self.panel_first = 0;
        self.refresh_git();
        hwnd.invalidate();
    }

    pub(super) fn show_diff(&mut self, hwnd: Win, path: PathBuf, staged: bool) {
        let Some(root) = self
            .git_root
            .clone()
            .or_else(|| self.workspace_root.clone())
        else {
            return;
        };
        self.review_staged = staged;
        self.review_file = Some(path.clone());
        self.review_commit = None;
        self.diff_rows.clear();
        self.diff_first = 0;
        self.status = format!("Reviewing {}", path.display());
        let scope = App::git_diff_scope(staged);
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = workflow::git_diff(&root, &path, scope);
            tx.send(WorkerMessage::Diff(root, path, result));
        });
        hwnd.invalidate();
    }

    pub(super) fn poll_workers(&mut self, hwnd: Win) {
        let mut received = false;
        // Changed-line marks, recomputed after each keystroke in a git file,
        // only show in the code panes' gutters.
        let mut only_gutter = true;
        let mut replace = None;
        while let Ok(message) = self.worker_rx.try_recv() {
            // Snippets read for a language show nothing by themselves; a
            // list they open redraws itself (snippet_packs.rs).
            let quiet = matches!(
                message,
                WorkerMessage::Snippets(..) | WorkerMessage::ToolsListed
            );
            received |= !quiet;
            only_gutter &= quiet || matches!(message, WorkerMessage::GutterComputed(..));
            match message {
                WorkerMessage::Directory(generation, request, path, result) => {
                    if generation == self.workspace_generation
                        && self.directory_requests.get(&path) == Some(&request)
                    {
                        self.directory_requests.remove(&path);
                        match result {
                            Ok(entries) => {
                                self.directory_cache.insert(path.clone(), entries);
                                self.path_listing_arrived(hwnd, &path);
                            }
                            Err(error) => {
                                self.status = format!("Could not read {}: {error}", path.display());
                            }
                        }
                    }
                }
                WorkerMessage::Files(root, files)
                    if self.workspace_root.as_ref() == Some(&root) =>
                {
                    self.quick_loading = false;
                    if files.len() >= workflow::MAX_FILES {
                        self.status = format!(
                            "Quick Open lists the first {} files of this workspace",
                            workflow::MAX_FILES
                        );
                    }
                    self.quick_files = files;
                    // The list can change under a selection made from the last one.
                    self.quick_selected = self
                        .quick_selected
                        .min(self.quick_count().saturating_sub(1));
                }
                WorkerMessage::Search(root, query, cancel, hits)
                    if self.workspace_root.as_ref() == Some(&root)
                        && self.project_query == query
                        && self
                            .search_cancel
                            .as_ref()
                            .is_some_and(|current| Arc::ptr_eq(current, &cancel)) =>
                {
                    self.search_cancel = None;
                    self.status = format!("{} results for {}", hits.len(), query);
                    self.search_results = hits;
                }
                WorkerMessage::Blame(generation, path, blame) => {
                    self.blame_finished(hwnd, generation, path, blame);
                }
                WorkerMessage::AiChanges(result, review) => {
                    self.ai_changes_ready(hwnd, result, review);
                }
                WorkerMessage::AiThumbnail(path, asset) => {
                    self.ai_thumbnail_ready(hwnd, path, asset);
                }
                // Asked after the loop: its dialog runs a message loop.
                WorkerMessage::ReplaceTargets(cancel, targets) => {
                    replace = Some((cancel, targets));
                }
                WorkerMessage::Repo(generation, workspace_generation, result) => {
                    if generation == self.git_generation
                        && workspace_generation == self.workspace_generation
                    {
                        self.review_loading = false;
                        match result {
                            Ok(state) => self.apply_repo_state(hwnd, state),
                            // No repository, or no Git: the panel says so
                            // and what to do, not a passing status message.
                            Err(error) => match git::GitAbsent::from_error(&error) {
                                Some(absent) => {
                                    self.git_absent = Some(absent);
                                    self.workspace_branch = None;
                                    self.changes.clear();
                                    self.history.clear();
                                    self.git_outgoing.clear();
                                    self.git_incoming.clear();
                                    self.git_remotes.clear();
                                    self.git_upstream = None;
                                    self.refresh(hwnd);
                                }
                                None => self.status = error,
                            },
                        }
                    }
                }
                WorkerMessage::GitWrite(action, result) => {
                    self.git_write_finished(hwnd, &action, result);
                }
                WorkerMessage::FileAdded(generation, parent, target, result) => {
                    self.add_file_finished(hwnd, generation, parent, target, result);
                }
                WorkerMessage::GutterDiff(path, _relative, head_text, result) => {
                    self.gutter_diff_finished(&path, head_text, result);
                }
                WorkerMessage::GutterComputed(generation, path, diff) => {
                    self.gutter_diff_computed(generation, path, diff);
                }
                WorkerMessage::Diff(root, path, result)
                    if self.git_root.as_ref() == Some(&root)
                        && self.review_file.as_ref() == Some(&path)
                        && self.review_commit.is_none() =>
                {
                    match result {
                        Ok(rows) => self.diff_rows = rows,
                        Err(error) => self.status = error,
                    }
                }
                WorkerMessage::CommitDiff(root, oid, path, result)
                    if self.git_root.as_ref() == Some(&root)
                        && self.review_file.as_ref() == Some(&path)
                        && self.review_commit.as_ref() == Some(&oid) =>
                {
                    match result {
                        Ok(rows) => self.diff_rows = rows,
                        Err(error) => self.status = error,
                    }
                }
                WorkerMessage::CommitFiles(root, oid, result) => {
                    self.commit_files_arrived(hwnd, root, oid, result);
                }
                WorkerMessage::CommitDetails(root, oid, result) => {
                    self.commit_details_arrived(hwnd, root, oid, result);
                }
                // Prettier's own detect-only flow (see toggle_extension) --
                // unrelated to the Zed registry.
                WorkerMessage::ExtensionInstalled(id, found) => {
                    if let Some(ext) = self.extensions.iter_mut().find(|e| e.id == id) {
                        ext.installing = false;
                        ext.installed = found;
                        self.status = if found {
                            let ready = format!("{} found — ready to format code", ext.name);
                            self.settings.prettier_enabled = true;
                            match self.settings.save() {
                                Ok(()) => ready,
                                Err(error) => format!("{ready} (not saved: {error})"),
                            }
                        } else {
                            format!(
                                "{} isn't available. Install it with \"npm install -g prettier\" \
                                 or add it to this project, then try again.",
                                ext.name
                            )
                        };
                    }
                }
                WorkerMessage::DebuggerDownloaded(name, result) => {
                    self.debugger_downloaded(hwnd, name, result);
                }
                WorkerMessage::PathKnown => {
                    if self.status == ASKING_FOR_PATH {
                        self.status.clear();
                    }
                    self.asking_for_path = false;
                    if let Some((document, again)) = self.after_path.take() {
                        if self.doc().id() == document {
                            again(self, hwnd);
                        } else {
                            self.status =
                                "Nothing was run: another file was opened before it could start"
                                    .into();
                        }
                    }
                    self.ensure_lsp(hwnd);
                    hwnd.invalidate();
                }
                WorkerMessage::PrettierFound(found) => {
                    let enabled = self.settings.prettier_enabled;
                    if let Some(ext) = self.extensions.iter_mut().find(|e| e.id == "prettier")
                        && !ext.installing
                    {
                        ext.installed = found && enabled;
                    }
                    hwnd.invalidate();
                }
                WorkerMessage::ExtensionsScanned(scanned) => {
                    self.apply_extension_scan(hwnd, scanned);
                }
                WorkerMessage::ZedRegistryList(result) => {
                    self.zed_registry_loading = false;
                    self.extension_lists_pending = self.extension_lists_pending.saturating_sub(1);
                    match result {
                        Ok(entries) => {
                            self.zed_registry_loaded = true;
                            for (id, version) in entries {
                                if let Some(ext) =
                                    self.extensions.iter_mut().find(|ext| ext.id == id)
                                {
                                    // One the list pins keeps the list's
                                    // version; the installed one is kept apart.
                                    if ext.repository.is_none() {
                                        ext.version = version;
                                    }
                                    continue;
                                }
                                self.extensions.push(Extension {
                                    id: id.clone(),
                                    name: id,
                                    publisher: "zed-industries/extensions".into(),
                                    version,
                                    description: "Zed extension: install to see whether \
                                                  LightLine supports it yet"
                                        .into(),
                                    ..Extension::default()
                                });
                            }
                        }
                        Err(error) => {
                            self.zed_registry_failed = true;
                            // Said instead of what updates there are.
                            self.extension_updates_report = None;
                            self.status =
                                format!("Could not reach the Zed extension registry: {error}");
                        }
                    }
                    self.report_extension_updates();
                    hwnd.invalidate();
                }
                WorkerMessage::UpdateChecked(result) => self.update_checked(hwnd, result),
                WorkerMessage::ApiKeySaved(generation, saved) => {
                    self.provider_key_saved(hwnd, generation, saved)
                }
                WorkerMessage::UpdateDownloaded(result) => self.update_downloaded(hwnd, result),
                WorkerMessage::ExtensionList(result) => {
                    self.extension_lists_pending = self.extension_lists_pending.saturating_sub(1);
                    self.apply_extension_list(hwnd, result);
                    self.report_extension_updates();
                }
                WorkerMessage::ZedExtensionInstalled(id, result) => {
                    if self.extension_updated(hwnd, &id, &result) {
                        continue;
                    }
                    let registry_id = id.clone();
                    if let Some(ext) = self.extensions.iter_mut().find(|ext| ext.id == id) {
                        ext.installing = false;
                        self.status = match &result {
                            Ok(_) => format!("{} installed", ext.name),
                            Err(error) => format!("Could not install {}: {error}", ext.name),
                        };
                        ext.failed = result.as_ref().err().cloned();
                        ext.installed = result.is_ok();
                    }
                    // Any extension may bring snippets.
                    if result.is_ok() {
                        self.forget_snippets();
                    }
                    match result {
                        // IconSet only ever reads the "material-icon-theme"
                        // folder -- reloading for any other icon-theme id
                        // would be a no-op, since there's no icon-theme
                        // selection either.
                        Ok(ExtensionInstallKind::IconTheme) => {
                            if registry_id == "material-icon-theme" {
                                self.icons = IconSet::new(self.dpi, self.zoom);
                            }
                        }
                        // Applied and remembered, so it is still the theme
                        // after a restart.
                        Ok(ExtensionInstallKind::ColorTheme(name)) => {
                            let _ = registry_id;
                            self.set_color_theme(hwnd, Some(name));
                        }
                        // Open files of these languages are colored now.
                        Ok(ExtensionInstallKind::Languages {
                            names,
                            servers,
                            setup,
                        }) => {
                            self.status = format!(
                                "{} installed: colors, comments, brackets and indentation{}",
                                names.join(", "),
                                language_server_note(&servers, setup.as_ref())
                            );
                            self.reload_extension_languages();
                            self.refresh(hwnd);
                            hwnd.invalidate();
                            // Its server isn't on this PC: asked once, now,
                            // while the user is setting the language up.
                            if let (Some(release), Some(name)) = (setup, names.first()) {
                                self.offer_language_server(hwnd, name, release);
                            }
                        }
                        Ok(ExtensionInstallKind::Snippets { count, languages }) => {
                            let name = self
                                .extensions
                                .iter()
                                .find(|ext| ext.id == id)
                                .map(|ext| ext.name.clone())
                                .unwrap_or_else(|| registry_id.clone());
                            self.status =
                                super::snippet_packs::installed_note(&name, count, &languages);
                        }
                        Ok(ExtensionInstallKind::Tools(tools)) => {
                            let name = self
                                .extensions
                                .iter()
                                .find(|ext| ext.id == id)
                                .map(|ext| ext.name.clone())
                                .unwrap_or_else(|| registry_id.clone());
                            self.status = super::language_tools::installed_note(&name, &tools);
                            // Open files it checks get it now.
                            self.restart_tools();
                        }
                        Err(_) => {}
                    }
                    self.scan_installed_extensions();
                }
                WorkerMessage::DebugBuild(result) => {
                    self.debug_build_finished(hwnd, result);
                }
                WorkerMessage::CDiagnostics(file, diagnostics) => {
                    if let Some(tab) = self
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.document.path.as_deref() == Some(file.as_path()))
                    {
                        let count = diagnostics.len();
                        tab.diagnostics = diagnostics;
                        if count > 0 {
                            self.status = format!(
                                "{count} issue{} found while checking {}",
                                if count == 1 { "" } else { "s" },
                                file.file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            );
                        }
                    }
                    self.clamp_problems();
                }
                WorkerMessage::Formatted {
                    path,
                    formatter,
                    serial,
                    result,
                    then_save,
                } => {
                    // Only apply to the tab the format request was actually
                    // made against, and only if its content hasn't changed
                    // since -- the user may have kept typing (or switched
                    // tabs entirely) while the formatter ran in the
                    // background. A stale result is dropped rather than
                    // clobbering newer text, and the status bar says so:
                    // dropped silently, it left "Formatting with..." up
                    // and looked like formatting that sometimes didn't work.
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let still_current = self.doc().path.as_deref() == Some(path.as_path())
                        && self.doc().change_serial() == serial;
                    if !still_current {
                        self.status = if then_save {
                            format!(
                                "Saved {name}; not formatted, because it changed while \
                                 {formatter} was running"
                            )
                        } else {
                            format!(
                                "{name} wasn't formatted: it changed while {formatter} was \
                                 running. Press Shift+Alt+F again"
                            )
                        };
                        continue;
                    }
                    match result {
                        Ok(formatted) => {
                            let changed = self.apply_formatted(&formatted);
                            if changed && then_save {
                                if self.save_with(hwnd, false, false) {
                                    self.status =
                                        format!("Saved {name}, formatted with {formatter}");
                                }
                            } else {
                                self.status = match (changed, then_save) {
                                    (true, _) => format!("Document formatted with {formatter}"),
                                    (false, true) => format!("Saved {name}"),
                                    (false, false) => {
                                        format!("Already formatted with {formatter}")
                                    }
                                };
                            }
                        }
                        Err(error) if then_save => {
                            self.status = format!(
                                "Saved {name}, but {formatter} couldn't format it: {error}"
                            );
                        }
                        Err(error) => {
                            self.status = format!("{formatter} formatting failed: {error}");
                        }
                    }
                }
                WorkerMessage::GhostSuggestion {
                    tab,
                    pos,
                    serial,
                    text,
                } if self.active == tab
                    && self.doc().change_serial() == serial
                    && self.view().cursor == pos =>
                {
                    match text {
                        Ok(suggestion) if !suggestion.trim().is_empty() => {
                            self.ghost_text = Some(GhostText {
                                tab,
                                pos,
                                text: suggestion,
                            });
                            self.status = "Tab to accept inline completion, Esc to dismiss".into();
                        }
                        Ok(_) => {
                            self.ghost_text = None;
                        }
                        Err(error) => {
                            self.ghost_text = None;
                            self.status = format!("AI completion: {error}");
                        }
                    }
                }
                WorkerMessage::Saved(id) => self.background_save_done(hwnd, id),
                WorkerMessage::Snippets(key, snippets) => self.snippets_read(hwnd, key, snippets),
                WorkerMessage::ToolsListed => self.tools_listed(hwnd),
                WorkerMessage::ToolDownloaded(server, result) => {
                    self.tool_downloaded(hwnd, server, result)
                }
                WorkerMessage::ServerDownloaded {
                    server,
                    command,
                    language,
                    result,
                } => self.language_server_downloaded(hwnd, server, command, language, result),
                _ => {}
            }
        }
        if received && only_gutter {
            let panes = self.editor_area(hwnd, false);
            hwnd.invalidate_rect(&panes);
        } else if received {
            hwnd.invalidate();
        }
        if let Some((cancel, targets)) = replace {
            self.finish_replace_all(hwnd, cancel, targets);
        }
    }
}

// What the status bar adds after a language extension is installed about
// the language servers it declares.
fn language_server_note(
    servers: &[String],
    setup: Option<&lightline::extensions::tool_download::Release>,
) -> String {
    if servers.is_empty() {
        return String::new();
    }
    if let Some(release) = setup {
        return format!(
            ". Its language server, {}, isn't installed: Set up on its row in Extensions",
            release.command
        );
    }
    let commands: Vec<String> = servers
        .iter()
        .filter_map(|server| lightline::extensions::language_servers::known_command(server))
        .map(|command| format!("`{}`", command.command))
        .collect();
    if commands.is_empty() {
        format!(
            ". To use its language server ({}), set its command under \"languageServers\" in settings",
            servers.join(", ")
        )
    } else {
        format!(
            ". Its language server starts when {} is on PATH",
            commands.join(" or ")
        )
    }
}
