use super::app::{CompletionPopup, CompletionRequest, HoverCard, HoverTarget, NavTarget};
use super::*;
use lightline::lsp::{Command as LspCommand, Position as LspPosition, Range as LspRange};

pub(super) const LSP_MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

impl App {
    /// Errors and warnings reported for every open file, for the status bar.
    pub(super) fn problem_counts(&self) -> (usize, usize) {
        problem_counts(self.tabs.iter().flat_map(|tab| &tab.diagnostics))
    }

    pub(super) fn ensure_lsp(&mut self, hwnd: Win) {
        // Tools such as spell checkers, with or without a language server
        // of the file's own (language_tools.rs).
        self.ensure_tools(hwnd);
        let Some(language) = self.tab().lsp_language() else {
            return;
        };
        let Some(path) = self.doc().path.as_deref() else {
            return;
        };
        // Asked once per session; "Not Now" means not again until restart.
        if language == LspLanguage::Python && self.pyright_declined {
            return;
        }
        if self.doc().byte_len() > LSP_MAX_FILE_BYTES {
            self.status = format!(
                "{} language support skipped for files over 2 MiB",
                language.name()
            );
            return;
        }
        let path = path.to_path_buf();
        // Opened files carry canonicalize()'s `\\?\` form and restored ones
        // don't; one spelling keeps them on the same server.
        let root = PathBuf::from(display_path(&self.lsp_root(language, &path)));
        // One server per project, kept while other projects' files are
        // edited: switching tabs between two crates or packages used to
        // restart the server, and rust-analyzer then re-indexed everything.
        let running = |client: &LspClient| client.language() == language && client.root() == root;
        if !self.lsp.iter().any(running) {
            let key = (language, root.clone());
            // Not installed, or crashing over and over: off until the user
            // restarts it (server_health.rs), not tried on every hover.
            if self.lsp_failed_at.contains_key(&key) {
                return;
            }
            if language == LspLanguage::Python && self.python_interpreter.is_none() {
                // Asked again from here once the PATH is known.
                if !lightline::user_path::is_complete() {
                    self.ask_for_path();
                    return;
                }
                self.python_interpreter = workflow::detect_python_interpreter(Some(&root));
            }
            let waker = hwnd.waker();
            let wake = Arc::new(move || waker.wake(Wake::Language));
            let client = LspClient::start(
                language,
                root.clone(),
                (language == LspLanguage::Python)
                    .then(|| self.python_interpreter.clone())
                    .flatten(),
                self.lsp_event_tx.clone(),
                wake,
            );
            self.lsp.push(client);
            self.server_starting(language, root.clone());
        }
        let tab = self.tab();
        if !tab.lsp_opened
            || tab.lsp_language != Some(language)
            || tab.lsp_root.as_deref() != Some(root.as_path())
        {
            self.close_lsp_tab(self.active);
            let uri = lsp::file_uri(&path);
            let text = self.doc().text();
            let version = 1;
            if self
                .lsp
                .iter()
                .find(|client| client.language() == language && client.root() == root)
                .is_some_and(|client| client.send(LspCommand::Open { uri, text, version }))
            {
                let tab = self.tab_mut();
                tab.lsp_opened = true;
                tab.lsp_language = Some(language);
                tab.lsp_root = Some(root);
                tab.lsp_version = version;
                tab.lsp_serial = tab.document.change_serial();
                tab.inlay_version = None;
            }
        }
        self.request_inlay_hints();
    }

    // The language server the file in tab `index` was opened with.
    pub(super) fn tab_lsp(&self, index: usize) -> Option<&LspClient> {
        let tab = &self.tabs[index];
        let (language, root) = (tab.lsp_language?, tab.lsp_root.as_deref()?);
        self.lsp
            .iter()
            .find(|client| client.language() == language && client.root() == root)
    }

    pub(super) fn lsp_root(&self, language: LspLanguage, path: &Path) -> PathBuf {
        match language {
            // The Cargo workspace a crate belongs to, so all its crates share
            // one rust-analyzer, which indexes the whole workspace anyway.
            LspLanguage::Rust => cargo_root(path)
                .or_else(|| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from(".")),
            LspLanguage::Python => path
                .ancestors()
                .skip(1)
                .take(10)
                .find(|folder| {
                    folder.join("pyproject.toml").is_file()
                        || folder.join("setup.py").is_file()
                        || folder.join("setup.cfg").is_file()
                        || folder.join("requirements.txt").is_file()
                        || folder.join(".venv").is_dir()
                        || folder.join(".git").exists()
                })
                .or(self.workspace_root.as_deref())
                .or_else(|| path.parent())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            LspLanguage::C => path
                .ancestors()
                .skip(1)
                .take(10)
                .find(|folder| {
                    folder.join("compile_commands.json").is_file()
                        || folder.join("CMakeLists.txt").is_file()
                        || folder.join("Makefile").is_file()
                        || folder.join(".git").exists()
                })
                .or(self.workspace_root.as_deref())
                .or_else(|| path.parent())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            LspLanguage::TypeScript => path
                .ancestors()
                .skip(1)
                .take(10)
                .find(|folder| {
                    folder.join("tsconfig.json").is_file()
                        || folder.join("jsconfig.json").is_file()
                        || folder.join("package.json").is_file()
                        || folder.join(".git").exists()
                })
                .or(self.workspace_root.as_deref())
                .or_else(|| path.parent())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            LspLanguage::Go => path
                .ancestors()
                .skip(1)
                .take(10)
                .find(|folder| {
                    folder.join("go.mod").is_file()
                        || folder.join("go.work").is_file()
                        || folder.join(".git").exists()
                })
                .or(self.workspace_root.as_deref())
                .or_else(|| path.parent())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            // An extension language's project files aren't known here: the
            // repository, else the workspace.
            LspLanguage::Extension(_) => path
                .ancestors()
                .skip(1)
                .take(10)
                .find(|folder| folder.join(".git").exists())
                .or(self.workspace_root.as_deref())
                .or_else(|| path.parent())
                .unwrap_or(Path::new("."))
                .to_path_buf(),
        }
    }

    // Drops the `language` server for `root`, or every `language` server
    // when `root` is None; its tabs reopen with a new one when next shown.
    pub(super) fn reset_language_client(&mut self, language: LspLanguage, root: Option<&Path>) {
        let matches = |other: Option<LspLanguage>, other_root: Option<&Path>| {
            other == Some(language) && root.is_none_or(|root| other_root == Some(root))
        };
        self.lsp
            .retain(|client| !matches(Some(client.language()), Some(client.root())));
        for tab in &mut self.tabs {
            if matches(tab.lsp_language, tab.lsp_root.as_deref()) {
                tab.lsp_opened = false;
                tab.lsp_language = None;
                tab.lsp_root = None;
                // Its tools' problems stay.
                tab.diagnostics
                    .retain(|problem| problem.origin.is_some_and(|origin| origin != language));
            }
        }
    }

    pub(super) fn sync_lsp_edit(&mut self) {
        self.sync_tool_edits();
        let tab = self.tab();
        if !tab.lsp_opened || tab.lsp_serial == tab.document.change_serial() {
            return;
        }
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let Some(change) = tab.document.last_change().cloned() else {
            return;
        };
        // Changes are incremental, so each must follow the last one sent. If
        // one was skipped, the server's text differs from ours: reopen the
        // file with its full text rather than send an edit that won't apply.
        if change.serial != tab.lsp_serial.wrapping_add(1) {
            self.close_lsp_tab(self.active);
            self.tab_mut().diagnostics.clear();
            self.ensure_lsp(self.hwnd);
            return;
        }
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version.saturating_add(1);
        let range = LspRange {
            start: LspPosition {
                line: change.start.line as u32,
                character: change.start_utf16 as u32,
            },
            end: LspPosition {
                line: change.end.line as u32,
                character: change.end_utf16 as u32,
            },
        };
        let lines_added = change.new_end().line as i64 - change.end.line as i64;
        let active = self.active;
        super::inlay::shift_inlay_hints(&mut self.tabs[active].inlay_hints, &change);
        let sent = self.tab_lsp(self.active).is_some_and(|client| {
            client.send(LspCommand::Change {
                uri,
                version,
                range,
                text: change.text,
            })
        });
        let tab = self.tab_mut();
        // Problems stay shown, those below the edit moving with their text,
        // until the server sends the new list. Clearing them made squiggles
        // flicker off on every keystroke, and the same list coming back then
        // counted as a change to repaint.
        shift_diagnostics(&mut tab.diagnostics, range.end.line, lines_added);
        if sent {
            tab.lsp_version = version;
            tab.lsp_serial = change.serial;
        } else {
            tab.lsp_opened = false;
            tab.lsp_language = None;
        }
        self.schedule_inlay_hints();
    }

    pub(super) fn close_lsp_tab(&mut self, index: usize) {
        if !self.tabs[index].lsp_opened {
            return;
        }
        if let (Some(client), Some(path)) = (
            self.tab_lsp(index),
            self.tabs[index].document.path.as_deref(),
        ) {
            client.send(LspCommand::Close {
                uri: lsp::file_uri(path),
            });
        }
        let tab = &mut self.tabs[index];
        tab.lsp_opened = false;
        tab.lsp_language = None;
        tab.lsp_root = None;
    }

    pub(super) fn lsp_after_save(&mut self, hwnd: Win, old_path: Option<&Path>) {
        let changed_path = old_path != self.doc().path.as_deref();
        if changed_path {
            if self.tab().lsp_opened
                && let (Some(client), Some(path)) = (self.tab_lsp(self.active), old_path)
            {
                client.send(LspCommand::Close {
                    uri: lsp::file_uri(path),
                });
            }
            let tab = self.tab_mut();
            tab.lsp_opened = false;
            tab.lsp_language = None;
            tab.lsp_root = None;
            tab.diagnostics.clear();
            // Its tools had it under the old name.
            let active = self.active;
            let open = std::mem::take(&mut self.tabs[active].tools);
            if let Some(path) = old_path {
                for (language, root) in &open {
                    if let Some(client) = self.client_for(*language, root) {
                        client.send(LspCommand::Close {
                            uri: lsp::file_uri(path),
                        });
                    }
                }
            }
        }
        self.ensure_lsp(hwnd);
        if self.tab().lsp_opened
            && let (Some(client), Some(path)) =
                (self.tab_lsp(self.active), self.doc().path.as_deref())
        {
            client.send(LspCommand::Save {
                uri: lsp::file_uri(path),
            });
        }
        self.tools_saved();
    }

    pub(super) fn poll_lsp(&mut self, hwnd: Win) {
        let events: Vec<LspEvent> = self.lsp_events.try_iter().collect();
        if events.is_empty() {
            return;
        }
        // Diagnostics arrive after nearly every edit, and are often the same
        // as before: they redraw only when they changed, and only what shows
        // them. Parameter hints redraw just their card. Everything else is
        // rarer and redraws the window.
        let mut repaint_all = false;
        let mut diagnostics_changed = false;
        // (tab, lines) whose problems appeared, went or changed.
        let mut diagnostic_lines: Vec<(usize, (usize, usize))> = Vec::new();
        for event in events {
            repaint_all |= !matches!(
                event,
                LspEvent::Diagnostics { .. }
                    | LspEvent::SignatureHelp { .. }
                    | LspEvent::InlayHints { .. }
                    | LspEvent::InlayHintsStale { .. }
                    | LspEvent::Highlights { .. }
            );
            match event {
                LspEvent::Ready { language, root } => {
                    self.server_ready(language, root);
                    if self.tab().lsp_language() == Some(language) {
                        self.status = format!("{} language support ready", language.name());
                    }
                }
                LspEvent::Diagnostics {
                    language,
                    uri,
                    version,
                    items,
                } => {
                    // From the file's own language server or one of its
                    // tools (language_tools.rs): each replaces only its own.
                    let found = self.tabs.iter().position(|tab| {
                        let own = tab.lsp_opened && tab.lsp_language == Some(language);
                        let tool = tab.tools.iter().any(|(tool, _)| *tool == language);
                        (own || tool)
                            && tab
                                .document
                                .path
                                .as_deref()
                                .is_some_and(|p| lsp::same_file_uri(&lsp::file_uri(p), &uri))
                    });
                    if let Some(index) = found {
                        let tab = &self.tabs[index];
                        let own = tab.lsp_language == Some(language);
                        let current = if own {
                            tab.lsp_version
                        } else {
                            tab.tools_version
                        };
                        if version.is_none_or(|number| number == current) {
                            let mut list: Vec<LspDiagnostic> = tab
                                .diagnostics
                                .iter()
                                .filter(|problem| problem.origin != Some(language))
                                .cloned()
                                .collect();
                            list.extend(items.into_iter().map(|mut problem| {
                                problem.origin = Some(language);
                                problem
                            }));
                            if list != tab.diagnostics {
                                let tab = &mut self.tabs[index];
                                if let Some(lines) =
                                    changed_diagnostic_lines(&tab.diagnostics, &list)
                                {
                                    diagnostic_lines.push((index, lines));
                                }
                                tab.diagnostics = list;
                                diagnostics_changed = true;
                            }
                        }
                        if !own {
                            continue;
                        }
                    }
                    // The server has looked at the file: its hints are ready.
                    self.request_inlay_hints();
                    continue;
                }
                LspEvent::InlayHints {
                    id,
                    uri,
                    version,
                    hints,
                    ..
                } => {
                    // It redraws just the editor showing that file.
                    self.finish_inlay_hints(hwnd, id, &uri, version, hints);
                    continue;
                }
                LspEvent::InlayHintsStale { language } => {
                    for tab in &mut self.tabs {
                        if tab.lsp_language == Some(language) {
                            tab.inlay_version = None;
                        }
                    }
                    self.inlay_request = None;
                    self.request_inlay_hints();
                    continue;
                }
                LspEvent::Highlights { id, ranges, .. } => {
                    // It redraws just the rows of the old and new highlights.
                    self.finish_occurrences(hwnd, id, ranges);
                    continue;
                }
                LspEvent::Hover {
                    language,
                    id,
                    uri,
                    version,
                    text,
                } => {
                    if let Some(target) = self.hover_target.take().filter(|target| {
                        target.language == language
                            && target.id == id
                            && target.uri == uri
                            && target.version == version
                    }) && self.tab_for_pane(target.pane) < self.tabs.len()
                        && self.tabs[self.tab_for_pane(target.pane)].lsp_language == Some(language)
                        && self.tabs[self.tab_for_pane(target.pane)].lsp_version == version
                    {
                        self.hover_card = text.map(|text| HoverCard {
                            text,
                            x: target.x,
                            y: target.y,
                        });
                    }
                }
                LspEvent::Stopped {
                    language,
                    root,
                    message,
                    ..
                } if self.is_tool_language(language) => {
                    self.tool_stopped(hwnd, language, root, message);
                }
                LspEvent::Stopped {
                    language,
                    root,
                    message,
                    missing,
                } => {
                    self.reset_language_client(language, Some(&root));
                    self.occurrences.forget_request();
                    self.hover_target = None;
                    self.hover_card = None;
                    self.definition_target = None;
                    self.references_target = None;
                    self.format_target = None;
                    self.rename_target = None;
                    self.code_action_request = None;
                    self.code_actions = None;
                    self.symbols_request = None;
                    self.inlay_request = None;
                    self.signature_request = None;
                    self.signature = None;
                    self.completion_request = None;
                    self.completion = None;
                    // Says why, and starts it again unless it's missing or
                    // keeps crashing.
                    self.server_stopped(hwnd, language, root, message, missing);
                }
                LspEvent::Definition {
                    language,
                    id,
                    uri,
                    version,
                    targets,
                } => {
                    let Some(target) = self.definition_target.take().filter(|target| {
                        target.language == language
                            && target.id == id
                            && target.uri == uri
                            && target.version == version
                    }) else {
                        continue;
                    };
                    let index = self.tab_for_pane(target.pane);
                    // An answer that took long (a server still starting)
                    // doesn't pull the caret back after the user moved on.
                    let moved = self.view_for_pane(target.pane).cursor != target.caret
                        || self.tabs[index]
                            .document
                            .path
                            .as_deref()
                            .is_none_or(|path| !lsp::same_file_uri(&lsp::file_uri(path), &uri));
                    if self.tabs[index].lsp_version != version || moved {
                        continue;
                    }
                    let Some(location) = targets.first() else {
                        self.status = "No definition found".into();
                        continue;
                    };
                    let Some(path) = lsp::uri_to_path(&location.uri) else {
                        continue;
                    };
                    self.open(hwnd, Some(path));
                    let line = location.range.start.line as usize;
                    let byte = {
                        let doc = self.doc();
                        let line = line.min(doc.line_count().saturating_sub(1));
                        (
                            line,
                            lsp::utf16_to_byte(doc.line(line), location.range.start.character),
                        )
                    };
                    self.move_cursor(
                        Pos {
                            line: byte.0,
                            byte: byte.1,
                        },
                        false,
                    );
                    self.keep_cursor_visible(hwnd);
                    self.status = format!("Jumped to definition (line {})", byte.0 + 1);
                }
                LspEvent::References {
                    language,
                    id,
                    uri,
                    version,
                    locations,
                } => {
                    let Some(target) = self.references_target.take().filter(|target| {
                        target.language == language
                            && target.id == id
                            && target.uri == uri
                            && target.version == version
                    }) else {
                        continue;
                    };
                    let index = self.tab_for_pane(target.pane);
                    if self.tabs[index].lsp_version != version {
                        continue;
                    }
                    if locations.is_empty() {
                        self.status = "No references found".into();
                        continue;
                    }
                    let hits: Vec<SearchHit> = locations.iter().filter_map(location_hit).collect();
                    self.status = format!(
                        "{} reference{} found",
                        hits.len(),
                        if hits.len() == 1 { "" } else { "s" }
                    );
                    self.show_location_hits(hwnd, hits);
                }
                LspEvent::Calls {
                    language,
                    id,
                    uri,
                    version,
                    outgoing,
                    name,
                    result,
                } => {
                    let Some(target) = self.references_target.take().filter(|target| {
                        target.language == language
                            && target.id == id
                            && target.uri == uri
                            && target.version == version
                    }) else {
                        continue;
                    };
                    let index = self.tab_for_pane(target.pane);
                    if self.tabs[index].lsp_version != version {
                        continue;
                    }
                    let calls = match result {
                        Ok(calls) => calls,
                        Err(reason) => {
                            self.status = reason;
                            continue;
                        }
                    };
                    let hits: Vec<SearchHit> = calls
                        .into_iter()
                        .filter_map(|(caller, location)| {
                            Some(SearchHit {
                                caller,
                                ..location_hit(&location)?
                            })
                        })
                        .collect();
                    let what = match (outgoing, hits.len()) {
                        (false, 1) => "caller of",
                        (false, _) => "callers of",
                        (true, 1) => "call from",
                        (true, _) => "calls from",
                    };
                    self.status = format!("{} {what} {name}", hits.len());
                    self.calls_header = format!("{} {} {name}", hits.len(), what.to_uppercase());
                    self.show_location_hits(hwnd, hits);
                }
                LspEvent::Format {
                    language,
                    id,
                    uri,
                    version,
                    edits,
                } => {
                    let Some(target) = self.format_target.take().filter(|target| {
                        target.language == language
                            && target.id == id
                            && target.uri == uri
                            && target.version == version
                    }) else {
                        continue;
                    };
                    let index = self.tab_for_pane(target.pane);
                    if self.tabs[index].lsp_version != version || edits.is_empty() {
                        self.status = if edits.is_empty() {
                            "Already formatted".into()
                        } else {
                            String::new()
                        };
                        continue;
                    }
                    if index != self.active {
                        self.activate_tab(hwnd, index);
                    }
                    let cursor = self.view().cursor;
                    // Each replace_range re-syncs the server incrementally.
                    // One Ctrl+Z undoes the whole format, not each edit.
                    self.doc_mut().begin_group();
                    for (start, end, text) in resolve_edits(self.doc(), &edits) {
                        self.replace_range(start, end, &text);
                    }
                    self.doc_mut().end_group();
                    let restored = {
                        let doc = self.doc();
                        Pos {
                            line: cursor.line.min(doc.line_count().saturating_sub(1)),
                            byte: 0,
                        }
                    };
                    let restored = self.doc().clamp(Pos {
                        line: restored.line,
                        byte: cursor.byte,
                    });
                    self.move_cursor(restored, false);
                    self.keep_cursor_visible(hwnd);
                    self.status = "Formatted document".into();
                }
                LspEvent::Status { message, .. } => {
                    self.status = message;
                }
                LspEvent::Rename {
                    language,
                    id,
                    uri,
                    version,
                    result,
                } => self.finish_rename(language, id, &uri, version, result),
                LspEvent::CodeActions {
                    language,
                    id,
                    uri,
                    version,
                    result,
                } => self.finish_code_actions(language, id, &uri, version, result),
                LspEvent::DocumentSymbols {
                    language,
                    id,
                    uri,
                    version,
                    result,
                } => self.finish_symbols(language, id, &uri, version, result),
                LspEvent::WorkspaceSymbols { id, result, .. } => {
                    self.finish_workspace_symbols(id, result)
                }
                LspEvent::SignatureHelp {
                    language,
                    id,
                    uri,
                    version,
                    help,
                } => {
                    self.finish_signature(hwnd, language, id, &uri, version, help);
                    // It redraws just itself; typing goes on underneath.
                    continue;
                }
                LspEvent::ApplyEdit { language, result } => {
                    self.apply_server_edit(language, result)
                }
                LspEvent::InstallNeeded { language, root } => {
                    self.reset_language_client(language, Some(&root));
                    if self.pyright_declined {
                        self.decline_pyright(vec![root]);
                    } else {
                        self.ask_to_install_pyright(hwnd, root);
                    }
                }
                LspEvent::CompletionResolved {
                    language,
                    id,
                    uri,
                    version,
                    edits,
                } => {
                    self.finish_completion_resolve(hwnd, (language, id, uri, version), edits);
                }
                LspEvent::Completion {
                    language,
                    id,
                    uri,
                    version,
                    items,
                } => {
                    let Some(request) = self.completion_request.take().filter(|request| {
                        request.language == language
                            && request.id == id
                            && request.uri == uri
                            && request.version == version
                    }) else {
                        continue;
                    };
                    let index = self.tab_for_pane(request.pane);
                    // The list is made and shown for the file in front.
                    let here = index == self.active
                        && self.focused_pane == request.pane
                        && self
                            .doc()
                            .path
                            .as_deref()
                            .is_some_and(|path| lsp::file_uri(path) == request.uri);
                    if !here
                        || self.tabs[index].lsp_language != Some(language)
                        || self.tabs[index].lsp_version != version
                    {
                        continue;
                    }
                    // Narrow the list to the identifier prefix typed before the
                    // caret, but fall back to the full set when the prefix would
                    // filter everything away (servers that ignore trigger text).
                    let prefix = {
                        let doc = self.doc();
                        let line = doc.line(request.replace_start.line);
                        let end = request.replace_end.byte.min(line.len());
                        line.get(request.replace_start.byte..end)
                            .unwrap_or("")
                            .to_owned()
                    };
                    // Installed snippets that match what's typed join the
                    // list (snippet_packs.rs) when the caret hasn't moved.
                    let here = self.focused_pane == request.pane
                        && self.view().cursor == request.replace_end;
                    let reading = here && self.active_snippets().is_none();
                    let (snippets, typed) = if here {
                        self.snippet_items()
                    } else {
                        (Vec::new(), false)
                    };
                    let mut items = items;
                    if !prefix.is_empty() {
                        let needle = prefix.to_lowercase();
                        let kept: Vec<_> = items
                            .iter()
                            .filter(|item| item.label.to_lowercase().starts_with(&needle))
                            .cloned()
                            .collect();
                        if !kept.is_empty() || !snippets.is_empty() {
                            items = kept;
                        }
                    }
                    super::snippet_packs::merge_snippets(&mut items, snippets, typed);
                    if items.is_empty() {
                        if reading {
                            self.wait_for_snippets(false);
                        } else {
                            self.status = "No completions".into();
                        }
                        continue;
                    }
                    self.completion = Some(CompletionPopup {
                        items,
                        selected: 0,
                        replace_start: request.replace_start,
                        replace_end: request.replace_end,
                        x: request.x,
                        y: request.y,
                        folder: None,
                    });
                    if reading {
                        self.wait_for_snippets(true);
                    }
                }
            }
        }
        if diagnostics_changed {
            self.clamp_problems();
            self.invalidate_problems(hwnd);
        }
        self.track_caret(hwnd);
        if repaint_all {
            hwnd.invalidate();
        } else if diagnostics_changed {
            // Underlines on the lines whose problems changed,
            // and the counts in the status bar.
            let panes = if self.split_visible { 0..2 } else { 0..1 };
            let mut areas = vec![self.status_area(hwnd)];
            for pane in panes {
                for (_, lines) in diagnostic_lines
                    .iter()
                    .filter(|(tab, _)| *tab == self.tab_for_pane(pane))
                {
                    areas.extend(self.rows_showing(hwnd, pane, &[*lines]));
                }
            }
            for area in areas {
                hwnd.invalidate_rect(&area);
            }
        }
    }

    /// Asks once to download Pyright for the workspace at `root`. A second
    /// workspace that needs it before the answer shares the question.
    fn ask_to_install_pyright(&mut self, hwnd: Win, root: PathBuf) {
        let waiting = self
            .asking
            .iter_mut()
            .chain(self.asks.iter_mut().map(ask::Question::then))
            .find_map(|then| match then {
                Then::Pyright(roots) => Some(roots),
                _ => None,
            });
        if let Some(roots) = waiting {
            roots.push(root);
            return;
        }
        let message = format!(
            "Python language support (errors, completion, go to definition) uses \
             Pyright, which isn't installed.\n\nDownload Pyright {} now? It's about \
             19 MB from npm and goes into LightLine's own folder; nothing else on \
             your PC changes.",
            lsp::PYRIGHT_VERSION
        );
        self.ask(
            hwnd,
            Ask {
                title: "Set up Python support".into(),
                message,
                icon: dialog::DialogIcon::Question,
                buttons: &[
                    dialog::DialogButton {
                        label: "Download",
                        id: dialog::DLG_YES,
                        is_default: true,
                        is_cancel: false,
                    },
                    dialog::DialogButton {
                        label: "Not Now",
                        id: dialog::DLG_NO,
                        is_default: false,
                        is_cancel: true,
                    },
                ],
                then: Then::Pyright(vec![root]),
            },
        );
    }

    /// The Pyright question was answered, for the workspaces at `roots`.
    pub(super) fn pyright_answered(&mut self, hwnd: Win, answer: isize, roots: Vec<PathBuf>) {
        if answer == dialog::DLG_YES {
            lsp::allow_pyright_install();
            self.ensure_lsp(hwnd);
        } else {
            self.decline_pyright(roots);
            self.check_status(hwnd);
        }
    }

    /// Pyright isn't downloaded: Python support stays off in `roots`, and
    /// the status says how to get it.
    fn decline_pyright(&mut self, roots: Vec<PathBuf>) {
        self.pyright_declined = true;
        let message = "Python language support is off: Pyright isn't downloaded. Restart it \
                       to be asked again, or install it yourself with `npm install -g pyright`.";
        for root in roots {
            self.server_declined(root, message);
        }
        self.say(message);
    }

    pub(super) fn select_python_interpreter(&mut self, hwnd: Win) {
        let pick = Pick::File {
            filters: &[("Python executable", "python.exe;pythonw.exe"), ALL_FILES],
            selected: 0,
        };
        self.pick_one(hwnd, pick, |app, hwnd, interpreter| {
            app.set_python_interpreter(hwnd, interpreter)
        });
    }

    pub(super) fn select_python_environment(&mut self, hwnd: Win) {
        self.pick_one(hwnd, workspace::PICK_FOLDER, |app, hwnd, root| {
            let candidates = [
                root.join("Scripts").join("python.exe"),
                root.join("Scripts").join("pythonw.exe"),
                root.join("bin").join("python"),
                root.join("bin").join("python3"),
            ];
            if let Some(interpreter) = candidates.into_iter().find(|path| path.is_file()) {
                app.set_python_interpreter(hwnd, interpreter);
            } else {
                app.status = "Selected folder is not a Python virtual environment".into();
                hwnd.invalidate();
            }
        });
    }

    fn set_python_interpreter(&mut self, hwnd: Win, interpreter: PathBuf) {
        self.python_interpreter = Some(interpreter.clone());
        self.reset_language_client(LspLanguage::Python, None);
        self.lsp_failed_at
            .retain(|(language, _), _| *language != LspLanguage::Python);
        self.status = format!("Python interpreter: {}", interpreter.to_string_lossy());
        self.ensure_lsp(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn clear_hover(&mut self, hwnd: Win) {
        self.hover_mouse = None;
        self.hover_target = None;
        self.hover_card = None;
        hwnd.kill_timer(Timer::Hover);
    }

    pub(super) fn mouse_hover_move(&mut self, hwnd: Win, x: i32, y: i32) {
        self.update_hot(hwnd, x, y);
        if self.run_config_panel.is_some() {
            self.run_config_hover(hwnd, x, y);
            return;
        }
        if self.ai_provider.is_some() {
            self.ai_provider_hover(hwnd, x, y);
            return;
        }
        if self.menu_bar_hover(hwnd, x, y)
            || self.editor_context_hover(hwnd, x, y)
            || self.more_menu_hover(hwnd, x, y)
        {
            return;
        }

        if self.terminal_tab == TerminalTab::Problems {
            let over_problem_scrollbar = self.problems_scrollbar_at(hwnd, x, y);
            if over_problem_scrollbar != self.problem_scrollbar_hover {
                self.problem_scrollbar_hover = over_problem_scrollbar;
                if let Some((track, _)) = self.problems_scrollbar(hwnd) {
                    hwnd.invalidate_rect(&track);
                }
            }
            if over_problem_scrollbar {
                self.clear_hover(hwnd);
                return;
            }
        }

        let over_scrollbar = self.scrollbar_at(hwnd, x, y);
        self.set_scrollbar_hover(hwnd, over_scrollbar);
        if over_scrollbar.is_some() {
            // No hover card for the code under the scrollbar.
            if self.hover_mouse.is_some() || self.hover_card.is_some() {
                self.clear_hover(hwnd);
                hwnd.invalidate();
            }
            return;
        }
        let rect = hwnd.client_rect();
        let bottom = rect.bottom
            - self.scale(
                STATUS
                    + if self.terminal_visible {
                        self.terminal_height
                    } else {
                        0
                    },
            );
        // The tab strip's action button says what it does; this used to test
        // a stale spot in the title bar, so the Run hint never appeared.
        let button = self.file_action_rect(hwnd);
        if let Some(action) = self.shown_file_action(hwnd)
            && x >= button.left
            && x < button.right
            && y >= button.top
            && y < button.bottom
        {
            let hint = if action == FileAction::PreviewMarkdown && self.preview_beside().is_some() {
                "Close Preview"
            } else {
                action.hint()
            };
            if self.status != hint {
                self.status = hint.into();
                hwnd.invalidate();
            }
            return;
        }
        if self.welcome
            || self.quick_open
            || self.side_view == SideView::Review
            || x < self.editor_left()
            || x >= self.editor_right(hwnd)
            || y < self.editor_top()
            || y >= bottom
        {
            if self.hover_mouse.is_some() || self.hover_card.is_some() {
                self.clear_hover(hwnd);
                hwnd.invalidate();
            }
            return;
        }
        if self.hover_mouse == Some((x, y)) {
            return;
        }
        self.hover_mouse = Some((x, y));
        self.hover_target = None;
        if self.hover_card.take().is_some() {
            hwnd.invalidate();
        }
        hwnd.kill_timer(Timer::Hover);
        hwnd.set_timer(Timer::Hover, 500);
    }

    pub(super) fn begin_mouse_hover(&mut self, hwnd: Win) {
        hwnd.kill_timer(Timer::Hover);
        let Some((x, y)) = self.hover_mouse.take() else {
            return;
        };
        let pane = if self.split_visible && x >= self.pane_divider(hwnd) {
            1
        } else {
            0
        };
        let pos = self.position_at_pane(hwnd, x, y, pane);
        self.request_hover(hwnd, pane, pos, x + self.scale(14), y + self.scale(18));
    }

    pub(super) fn hover_at_cursor(&mut self, hwnd: Win) {
        let rect = self.caret_rect(hwnd);
        self.request_hover(
            hwnd,
            self.focused_pane,
            self.view().cursor,
            rect.left,
            rect.bottom + self.scale(5),
        );
        // Asked from the keyboard (F1): say why no card will show.
        if !self.tab().lsp_opened {
            self.say(self.no_server_reason());
        } else {
            let waiting = self.asked_server("");
            if !waiting.is_empty() {
                self.status = waiting;
            }
        }
    }

    fn request_hover(&mut self, hwnd: Win, pane: usize, pos: Pos, x: i32, y: i32) {
        let index = self.tab_for_pane(pane);
        if !self.tabs[index].lsp_opened {
            if pane != self.focused_pane {
                return;
            }
            self.ensure_lsp(hwnd);
        }
        let tab = &self.tabs[index];
        if !tab.lsp_opened {
            return;
        }
        let Some(language) = tab.lsp_language else {
            return;
        };
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        let position = LspPosition {
            line: pos.line as u32,
            character: tab.document.utf16_column(pos) as u32,
        };
        self.hover_request_id += 1;
        let id = self.hover_request_id;
        if self.tab_lsp(index).is_some_and(|client| {
            client.send(LspCommand::Hover {
                id,
                uri: uri.clone(),
                version,
                position,
            })
        }) {
            self.hover_target = Some(HoverTarget {
                language,
                id,
                uri,
                version,
                pane,
                x,
                y,
            });
            self.hover_card = None;
        }
    }

    pub(super) fn goto_definition(&mut self, hwnd: Win) {
        let pane = self.focused_pane;
        let pos = self.view().cursor;
        let index = self.tab_for_pane(pane);
        if !self.tabs[index].lsp_opened {
            self.ensure_lsp(hwnd);
        }
        let tab = &self.tabs[index];
        if !tab.lsp_opened {
            self.say(self.no_server_reason());
            return;
        }
        let Some(language) = tab.lsp_language else {
            return;
        };
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        let position = LspPosition {
            line: pos.line as u32,
            character: tab.document.utf16_column(pos) as u32,
        };
        self.request_id += 1;
        let id = self.request_id;
        if self.tab_lsp(index).is_some_and(|client| {
            client.send(LspCommand::Definition {
                id,
                uri: uri.clone(),
                version,
                position,
            })
        }) {
            self.definition_target = Some(NavTarget {
                language,
                id,
                uri,
                version,
                pane,
                caret: self.view().cursor,
            });
            self.status = self.asked_server("Finding definition...");
        }
    }

    fn show_location_hits(&mut self, hwnd: Win, hits: Vec<SearchHit>) {
        self.search_results = hits;
        self.panel_selected = 0;
        self.panel_first = 0;
        self.welcome = false;
        self.side_view = SideView::Search;
        self.set_sidebar_visible(hwnd, true);
        hwnd.invalidate();
    }

    pub(super) fn find_references(&mut self, hwnd: Win) {
        self.ask_about_symbol(hwnd, None);
    }

    pub(super) fn show_calls(&mut self, hwnd: Win, outgoing: bool) {
        self.ask_about_symbol(hwnd, Some(outgoing));
    }

    /// Find All References (`calls` is None) or a call hierarchy list.
    fn ask_about_symbol(&mut self, hwnd: Win, calls: Option<bool>) {
        let pane = self.focused_pane;
        let pos = self.view().cursor;
        let index = self.tab_for_pane(pane);
        if !self.tabs[index].lsp_opened {
            self.ensure_lsp(hwnd);
        }
        let tab = &self.tabs[index];
        if !tab.lsp_opened {
            self.say(self.no_server_reason());
            return;
        }
        let Some(language) = tab.lsp_language else {
            return;
        };
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        let position = LspPosition {
            line: pos.line as u32,
            character: tab.document.utf16_column(pos) as u32,
        };
        self.request_id += 1;
        let id = self.request_id;
        let command = match calls {
            None => LspCommand::References {
                id,
                uri: uri.clone(),
                version,
                position,
            },
            Some(outgoing) => LspCommand::Calls {
                id,
                uri: uri.clone(),
                version,
                position,
                outgoing,
            },
        };
        if self
            .tab_lsp(index)
            .is_some_and(|client| client.send(command))
        {
            self.references_target = Some(NavTarget {
                language,
                id,
                uri,
                version,
                pane,
                caret: self.view().cursor,
            });
            self.status = self.asked_server(if calls.is_some() {
                "Finding calls..."
            } else {
                "Finding references..."
            });
        }
    }

    // formatter::formatter_for(), minus Prettier once it's turned off in the
    // Extensions panel.
    pub(super) fn formatter_for(
        &self,
        path: &Path,
    ) -> Option<Box<dyn lightline::formatter::Formatter>> {
        use lightline::formatter::{Formatter, PrettierFormatter};
        lightline::formatter::formatter_for(path).filter(|formatter| {
            self.settings.prettier_enabled || formatter.name() != PrettierFormatter.name()
        })
    }

    // Runs whichever formatter::formatter_for() picks for the active file
    // (Prettier today; the one place a second formatter -- rustfmt, black,
    // clang-format -- plugs in later) on a background thread, so a slow or
    // stuck process (bounded by formatter::DEFAULT_TIMEOUT either way) never
    // blocks the UI thread the way the old synchronous implementation did.
    // `then_save` is format-on-save: the file was just saved, and is saved
    // again with the result unless it was edited in the meantime.
    pub(super) fn format_with_external_formatter(&mut self, hwnd: Win, then_save: bool) {
        if self.tab().read_only() {
            return;
        }
        let code = self.doc().text();
        if code.trim().is_empty() {
            if !then_save {
                self.status = "Nothing to format".into();
                self.refresh(hwnd);
            }
            return;
        }
        let Some(path) = self.doc().path.clone() else {
            self.status = "Save the file before formatting it".into();
            self.refresh(hwnd);
            return;
        };
        let Some(formatter) = self.formatter_for(&path) else {
            return;
        };
        let serial = self.doc().change_serial();
        self.status = if then_save {
            format!("{}; formatting with {}...", self.status, formatter.name())
        } else {
            format!("Formatting with {}...", formatter.name())
        };
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            lightline::user_path::complete();
            let result = formatter.format(&code, &path).map_err(|error| match error {
                lightline::formatter::FormatError::NotAvailable => format!(
                    "{} was not found. {}",
                    formatter.name(),
                    formatter.install_hint()
                ),
                error => error.to_string(),
            });
            tx.send(WorkerMessage::Formatted {
                path,
                formatter: formatter.name(),
                serial,
                result,
                then_save,
            });
        });
        self.refresh(hwnd);
    }

    // Format-on-save's part before the file is written. Built-in formatters
    // take microseconds and run here; true means an external tool applies,
    // which runs after the write instead (format_with_external_formatter),
    // so a slow or stuck one never holds up the save.
    pub(super) fn format_before_save(&mut self, path: &Path) -> bool {
        if !self.settings.format_on_save {
            return false;
        }
        let Some(formatter) = self.formatter_for(path) else {
            return false;
        };
        if !formatter.is_builtin() {
            return true;
        }
        let code = self.doc().text();
        if !code.trim().is_empty()
            && let Ok(formatted) = formatter.format(&code, path)
        {
            self.apply_formatted(&formatted);
        }
        false
    }

    // Puts a formatter's output into the active document as the one edit
    // spanning everything that changed, so text, folds and breakpoints
    // outside it are untouched. The caret, selection and scroll stay with
    // the code they were on (see `formatted_offset`). Returns false when the
    // output matches the document.
    pub(super) fn apply_formatted(&mut self, formatted: &str) -> bool {
        let formatted = formatted.replace("\r\n", "\n").replace('\r', "\n");
        let current = self.doc().text();
        let Some((from, to, replacement)) = changed_span(&current, &formatted) else {
            return false;
        };
        let start = self.doc().pos_at(from);
        let end = self.doc().pos_at(to);
        let view = self.view().clone();
        let cursor = self.doc().offset_of(view.cursor);
        let anchor = view.selection_anchor.map(|pos| self.doc().offset_of(pos));
        let serial = self.doc().change_serial();
        self.replace_range(start, end, replacement);
        if self.doc().change_serial() == serial {
            return false;
        }
        let doc = self.doc();
        let remap = |offset: usize| {
            doc.grapheme_position(doc.pos_at(formatted_offset(
                &current,
                (from, to, replacement),
                offset,
            )))
        };
        let cursor = remap(cursor);
        let anchor = anchor.map(remap);
        let first_line = view.first_line.min(doc.line_count().saturating_sub(1));
        let restored = self.view_mut();
        restored.cursor = cursor;
        restored.selection_anchor = anchor;
        restored.first_line = first_line;
        true
    }

    pub(super) fn format_document(&mut self, hwnd: Win) {
        let pane = self.focused_pane;
        let index = self.tab_for_pane(pane);
        let path = self.tabs[index].document.path.clone();

        // formatter::formatter_for() is the single source of truth for "is
        // there a formatter for this file" -- asking it here instead of a
        // second, hand-maintained extension list means a future formatter
        // (rustfmt, black, clang-format) is picked up automatically, with
        // nothing to keep in sync in this file.
        if let Some(path) = path.as_deref()
            && self.formatter_for(path).is_some()
        {
            self.format_with_external_formatter(hwnd, false);
            return;
        }

        if !self.tabs[index].lsp_opened {
            self.ensure_lsp(hwnd);
        }
        let tab = &self.tabs[index];
        if !tab.lsp_opened {
            self.say(self.no_server_reason());
            return;
        }
        let Some(language) = tab.lsp_language else {
            return;
        };
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        self.request_id += 1;
        let id = self.request_id;
        if self.tab_lsp(index).is_some_and(|client| {
            client.send(LspCommand::Format {
                id,
                uri: uri.clone(),
                version,
            })
        }) {
            self.format_target = Some(NavTarget {
                language,
                id,
                uri,
                version,
                pane,
                caret: self.view().cursor,
            });
            self.status = "Formatting...".into();
        }
    }

    // Ctrl+Space: ask the language server for completions at the caret and
    // remember the identifier prefix that an accepted item should overwrite.
    pub(super) fn trigger_completion(&mut self, hwnd: Win) {
        self.completion = None;
        self.snippet_wait = None;
        // In a relative path in a string, the files there (path_complete.rs),
        // with or without a language server.
        if self.suggest_paths(hwnd) {
            return;
        }
        // Installed snippets for the file's language join the list; the
        // first time, they're read while the server works on its answer.
        let _ = self.active_snippets();
        let pane = self.focused_pane;
        let pos = self.view().cursor;
        let index = self.tab_for_pane(pane);
        if !self.tabs[index].lsp_opened {
            self.ensure_lsp(hwnd);
        }
        let tab = &self.tabs[index];
        let server = tab.lsp_opened && tab.lsp_language.is_some() && tab.document.path.is_some();
        if !server {
            // Snippets alone, when there are any.
            if !self.show_snippets_only(hwnd) && !self.tabs[index].lsp_opened {
                self.say(self.no_server_reason());
            }
            return;
        }
        let Some(language) = tab.lsp_language else {
            return;
        };
        let Some(path) = tab.document.path.as_deref() else {
            return;
        };
        let replace_start = {
            let doc = self.doc();
            let line = doc.line(pos.line);
            let mut start = pos.byte.min(line.len());
            while start > 0 {
                let Some(prev) = line[..start].chars().next_back() else {
                    break;
                };
                if prev.is_alphanumeric() || prev == '_' {
                    start -= prev.len_utf8();
                } else {
                    break;
                }
            }
            Pos {
                line: pos.line,
                byte: start,
            }
        };
        let uri = lsp::file_uri(path);
        let version = tab.lsp_version;
        let character = tab.document.utf16_column(pos) as u32;
        let position = LspPosition {
            line: pos.line as u32,
            character,
        };
        self.request_id += 1;
        let id = self.request_id;
        if self.tab_lsp(index).is_some_and(|client| {
            client.send(LspCommand::Completion {
                id,
                uri: uri.clone(),
                version,
                position,
            })
        }) {
            let rect = self.caret_rect(hwnd);
            self.completion_request = Some(CompletionRequest {
                language,
                id,
                uri,
                version,
                pane,
                replace_start,
                replace_end: pos,
                x: rect.left,
                y: rect.bottom,
            });
        }
    }

    pub(super) fn completion_active(&self) -> bool {
        self.completion.is_some()
    }

    pub(super) fn completion_move(&mut self, hwnd: Win, delta: i32) {
        let Some(popup) = self.completion.as_mut() else {
            return;
        };
        let count = popup.items.len();
        if count == 0 {
            return;
        }
        popup.selected = if delta < 0 {
            popup.selected.saturating_sub((-delta) as usize)
        } else {
            (popup.selected + delta as usize).min(count - 1)
        };
        hwnd.invalidate();
    }

    pub(super) fn accept_completion(&mut self, hwnd: Win) {
        let Some(item) = self
            .completion
            .as_ref()
            .and_then(|popup| popup.items.get(popup.selected).cloned())
        else {
            return;
        };
        let (fallback_start, fallback_end) = self
            .completion
            .as_ref()
            .map(|popup| (popup.replace_start, popup.replace_end))
            .unwrap_or((Pos::default(), Pos::default()));
        // Honour the server-provided edit range when present (it may span more
        // than the typed prefix, e.g. for member access after a dot).
        let (start, end) = match (item.edit_start, item.edit_end) {
            (Some(s), Some(e)) => {
                let doc = self.doc();
                let start_line = (s.line as usize).min(doc.line_count().saturating_sub(1));
                let end_line = (e.line as usize).min(doc.line_count().saturating_sub(1));
                (
                    Pos {
                        line: start_line,
                        byte: lsp::utf16_to_byte(doc.line(start_line), s.character),
                    },
                    Pos {
                        line: end_line,
                        byte: lsp::utf16_to_byte(doc.line(end_line), e.character),
                    },
                )
            }
            _ => (fallback_start, fallback_end),
        };
        // A folder chosen from path suggestions lists what's inside it next.
        let folder_chosen = self
            .completion
            .as_ref()
            .is_some_and(|popup| popup.folder.is_some())
            && item.kind == super::path_complete::FOLDER_KIND;
        self.completion = None;
        self.completion_request = None;
        self.completion_resolve = None;
        // The item's other edits (the import a name from another module
        // needs), in the file as it is now: those before the item stay where
        // they are once it's in. One Ctrl+Z undoes the item and its import.
        let extra: Vec<(Pos, Pos, String)> = resolve_edits(self.doc(), &item.extra_edits)
            .into_iter()
            .filter(|(_, edit_end, _)| *edit_end <= start)
            .collect();
        self.doc_mut().begin_group();
        if item.snippet {
            self.insert_snippet(hwnd, start, end, &item.insert);
        } else {
            let text = item.insert.replace("\r\n", "\n").replace('\r', "\n");
            self.replace_range(start, end, &text);
        }
        self.make_extra_edits(extra);
        self.doc_mut().end_group();
        // A server that gives those edits only for the chosen item is asked
        // for them now (typescript-language-server's imports).
        if item.extra_edits.is_empty()
            && let Some(raw) = item.resolve
        {
            self.resolve_completion(raw, start);
        }
        if item.snippet {
            return;
        }
        self.keep_cursor_visible(hwnd);
        if folder_chosen {
            self.suggest_paths(hwnd);
        }
        hwnd.invalidate();
    }

    // Makes `edits` (last first, all before the caret's edit) in the active
    // tab, keeping the caret and selection on the text they were on.
    fn make_extra_edits(&mut self, edits: Vec<(Pos, Pos, String)>) {
        if edits.is_empty() {
            return;
        }
        let mut cursor = self.view().cursor;
        let mut anchor = self.view().selection_anchor;
        for (start, end, text) in edits {
            self.replace_range(start, end, &text);
            let inserted = self.view().cursor;
            cursor = super::app::remap_position(cursor, start, end, inserted);
            anchor = anchor.map(|pos| super::app::remap_position(pos, start, end, inserted));
        }
        let doc = self.doc();
        let (cursor, anchor) = (doc.clamp(cursor), anchor.map(|pos| doc.clamp(pos)));
        self.view_mut().cursor = cursor;
        self.view_mut().selection_anchor = anchor;
    }

    // Sends completionItem/resolve for `item`, just inserted at `start` in
    // the active tab.
    fn resolve_completion(&mut self, item: serde_json::Value, start: Pos) {
        let tab = self.tab();
        let (Some(language), Some(path)) = (tab.lsp_language, tab.document.path.as_deref()) else {
            return;
        };
        if !tab.lsp_opened {
            return;
        }
        let uri = lsp::file_uri(path);
        let (version, document) = (tab.lsp_version, tab.document.id());
        self.request_id += 1;
        let id = self.request_id;
        let sent = self.tab_lsp(self.active).is_some_and(|client| {
            client.send(LspCommand::ResolveCompletion {
                id,
                uri: uri.clone(),
                version,
                item,
            })
        });
        if sent {
            self.completion_resolve = Some(super::app::CompletionResolve {
                language,
                id,
                uri,
                version,
                document,
                start,
            });
        }
    }

    // A chosen completion's other edits came back (resolve_completion): made,
    // as their own undo step, when the file is as it was left.
    fn finish_completion_resolve(
        &mut self,
        hwnd: Win,
        (language, id, uri, version): (LspLanguage, u64, String, i32),
        edits: Vec<lsp::TextEdit>,
    ) {
        let Some(pending) = self.completion_resolve.take().filter(|pending| {
            pending.language == language
                && pending.id == id
                && pending.uri == uri
                && pending.version == version
        }) else {
            return;
        };
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.document.id() == pending.document)
        else {
            return;
        };
        let tab = &self.tabs[index];
        if tab.lsp_language != Some(language) || tab.lsp_version != version || edits.is_empty() {
            return;
        }
        let resolved: Vec<(Pos, Pos, String)> = resolve_edits(&tab.document, &edits)
            .into_iter()
            .filter(|(_, edit_end, _)| *edit_end <= pending.start)
            .collect();
        if resolved.is_empty() {
            return;
        }
        self.apply_edits_to_tab(index, resolved);
        hwnd.invalidate();
    }

    pub(super) fn dismiss_completion(&mut self, hwnd: Win) {
        self.snippet_wait = None;
        let requested = self.completion_request.take().is_some();
        let had = self.completion.take().is_some() || requested;
        if had {
            hwnd.invalidate();
        }
    }
}

// A language server's edits to `doc` as document positions, resolved against
// its text before any of them is applied, last first: applying them in this
// order leaves the positions of those still to apply valid. Edits starting
// at the same place go in the server's order (as LSP says), so they are
// applied last one first: two imports inserted at the top keep their order,
// and an insertion before a replacement isn't replaced with it.
pub(super) fn resolve_edits(doc: &Document, edits: &[lsp::TextEdit]) -> Vec<(Pos, Pos, String)> {
    let at = |position: LspPosition| {
        let line = (position.line as usize).min(doc.line_count().saturating_sub(1));
        Pos {
            line,
            byte: lsp::utf16_to_byte(doc.line(line), position.character),
        }
    };
    let mut resolved: Vec<(usize, (Pos, Pos, String))> = edits
        .iter()
        .map(|edit| {
            let text = edit.text.replace("\r\n", "\n").replace('\r', "\n");
            (at(edit.range.start), at(edit.range.end), text)
        })
        .enumerate()
        .collect();
    resolved.sort_by_key(|(order, edit)| std::cmp::Reverse((edit.0, *order)));
    resolved.into_iter().map(|(_, edit)| edit).collect()
}

// (errors, warnings) among `diagnostics`; hints and information aren't counted.
fn problem_counts<'a>(diagnostics: impl Iterator<Item = &'a LspDiagnostic>) -> (usize, usize) {
    diagnostics.fold((0, 0), |(errors, warnings), diagnostic| {
        match diagnostic.severity {
            1 => (errors + 1, warnings),
            2 => (errors, warnings + 1),
            _ => (errors, warnings),
        }
    })
}

// The lines (first, last) covered by problems in only one of the lists: what
// to redraw when `old` is replaced by `new`. None when nothing differs.
fn changed_diagnostic_lines(
    old: &[LspDiagnostic],
    new: &[LspDiagnostic],
) -> Option<(usize, usize)> {
    let only_in = |these: &'_ [LspDiagnostic], those: &'_ [LspDiagnostic]| {
        these
            .iter()
            .filter(|problem| !those.contains(problem))
            .map(|problem| {
                let start = problem.range.start.line as usize;
                (start, (problem.range.end.line as usize).max(start))
            })
            .collect::<Vec<_>>()
    };
    let mut changed = only_in(old, new);
    changed.extend(only_in(new, old));
    let first = changed.iter().map(|(start, _)| *start).min()?;
    let last = changed.iter().map(|(_, end)| *end).max()?;
    Some((first, last))
}

// Moves problems that start after line `edited_end` by `lines_added` (which
// is negative when lines were removed); those on the edited lines stay.
pub(super) fn shift_diagnostics(
    diagnostics: &mut [LspDiagnostic],
    edited_end: u32,
    lines_added: i64,
) {
    if lines_added == 0 {
        return;
    }
    let shift = |line: &mut u32| *line = (i64::from(*line) + lines_added).max(0) as u32;
    for diagnostic in diagnostics {
        if diagnostic.range.start.line > edited_end {
            shift(&mut diagnostic.range.start.line);
            shift(&mut diagnostic.range.end.line);
        }
    }
}

// The folder of the Cargo workspace `file`'s package belongs to, or of the
// package itself when it is in none. rust-analyzer runs the build scripts it
// finds there, so a Cargo.toml that another user put above doesn't count.
fn cargo_root(file: &Path) -> Option<PathBuf> {
    let trusted = |folder: &Path| lightline::paths::may_run_from(folder, "Cargo.toml");
    let package = file
        .ancestors()
        .skip(1)
        .take(10)
        .find(|folder| folder.join("Cargo.toml").is_file() && trusted(folder))?;
    let workspace = package.ancestors().take(10).find(|folder| {
        std::fs::read_to_string(folder.join("Cargo.toml"))
            .ok()
            .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
            .is_some_and(|manifest| manifest.contains_key("workspace"))
            && trusted(folder)
    });
    Some(workspace.unwrap_or(package).to_path_buf())
}

// The single edit turning `old` into `new`: the byte range in `old` past
// their common start and end, and the text of `new` that replaces it. None
// when they are equal.
fn changed_span<'a>(old: &str, new: &'a str) -> Option<(usize, usize, &'a str)> {
    if old == new {
        return None;
    }
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(old.len().min(new.len()) - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    Some((prefix, old.len() - suffix, &new[prefix..new.len() - suffix]))
}

// Where `offset` in `old` ends up once `span` (from `changed_span`) is
// applied. Formatters move whitespace and add or drop punctuation (`;`, `,`)
// but keep names and numbers, so inside the span it lands after as many
// word characters as preceded it there, then past the punctuation that
// stood between the last of them and `offset` (the `(` in `log(|`).
fn formatted_offset(old: &str, span: (usize, usize, &str), offset: usize) -> usize {
    let (from, to, replacement) = span;
    if offset <= from {
        return offset;
    }
    if offset >= to {
        return offset - to + from + replacement.len();
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let before = &old[from..offset];
    let words = before.chars().filter(|c| is_word(*c)).count();
    let tail_start = before
        .char_indices()
        .rev()
        .find(|(_, c)| is_word(*c))
        .map_or(0, |(index, c)| index + c.len_utf8());
    let mut at = match words {
        0 => 0,
        _ => replacement
            .char_indices()
            .filter(|(_, c)| is_word(*c))
            .nth(words - 1)
            .map_or(replacement.len(), |(index, c)| index + c.len_utf8()),
    };
    for expected in before[tail_start..].chars().filter(|c| !c.is_whitespace()) {
        let rest = &replacement[at..];
        let skipped = rest.len() - rest.trim_start().len();
        if !rest[skipped..].starts_with(expected) {
            break;
        }
        at += skipped + expected.len_utf8();
    }
    from + at
}

/// A search row for a place the language server named. The file may not be
/// open in any tab, so its line is read from disk.
fn location_hit(location: &lsp::Location) -> Option<SearchHit> {
    let path = lsp::uri_to_path(&location.uri)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let line_number = location.range.start.line as usize;
    let line_text = text.lines().nth(line_number).unwrap_or("");
    Some(SearchHit {
        byte: lsp::utf16_to_byte(line_text, location.range.start.character),
        path,
        line: line_number,
        preview: line_text.trim().chars().take(110).collect(),
        context: Vec::new(),
        caller: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crates_in_a_cargo_workspace_share_its_root() {
        let root =
            std::env::temp_dir().join(format!("lightline-cargo-root-{}", std::process::id()));
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("ws/Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n");
        write("ws/a/Cargo.toml", "[package]\nname = \"a\"\n");
        write("ws/b/Cargo.toml", "[package]\nname = \"b\"\n");
        write("solo/Cargo.toml", "[package]\nname = \"solo\"\n");
        let ws = root.join("ws");
        assert_eq!(cargo_root(&root.join("ws/a/src/lib.rs")), Some(ws.clone()));
        assert_eq!(cargo_root(&root.join("ws/b/src/lib.rs")), Some(ws));
        assert_eq!(
            cargo_root(&root.join("solo/src/main.rs")),
            Some(root.join("solo"))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    // A server edit as ((line, character), (line, character), new text).
    type ServerEdit<'a> = ((u32, u32), (u32, u32), &'a str);

    // Applies `edits` to a document holding `text`, as Format Document and
    // workspace edits do, and returns the result.
    fn apply_server_edits(text: &str, edits: &[ServerEdit]) -> String {
        let mut doc = Document::new();
        doc.seed(text);
        let position = |(line, character): (u32, u32)| LspPosition { line, character };
        let edits: Vec<lsp::TextEdit> = edits
            .iter()
            .map(|&(start, end, text)| lsp::TextEdit {
                range: LspRange {
                    start: position(start),
                    end: position(end),
                },
                text: text.into(),
            })
            .collect();
        for (start, end, text) in resolve_edits(&doc, &edits) {
            doc.replace(start, end, &text);
        }
        doc.text()
    }

    #[test]
    fn server_edits_at_one_place_keep_their_order() {
        // Two imports inserted at the top of the file.
        assert_eq!(
            apply_server_edits(
                "fn x",
                &[((0, 0), (0, 0), "use a;\n"), ((0, 0), (0, 0), "use b;\n")]
            ),
            "use a;\nuse b;\nfn x"
        );
        // An insertion, then a replacement starting at the same place.
        assert_eq!(
            apply_server_edits("foobaz", &[((0, 3), (0, 3), "("), ((0, 3), (0, 6), "bar")]),
            "foo(bar"
        );
        // Edits in any order, at different places, all land.
        assert_eq!(
            apply_server_edits("a b\nc", &[((1, 0), (1, 1), "C"), ((0, 0), (0, 1), "A")]),
            "A b\nC"
        );
    }

    #[test]
    fn positions_follow_their_code_through_formatting() {
        let old = "let   y=[1,2 ,3]\nend";
        let new = "let y = [1, 2, 3];\nend";
        let span = changed_span(old, new).unwrap();
        let at = |offset| formatted_offset(old, span, offset);
        // Inside the change: after "y", and after "3".
        assert_eq!(&new[..at(7)], "let y");
        assert_eq!(&new[..at(15)], "let y = [1, 2, 3");
        // The end of the changed line, and positions outside the change.
        assert_eq!(&new[..at(16)], "let y = [1, 2, 3];");
        assert_eq!(at(0), 0);
        assert_eq!(&new[at(17)..], "end");
        assert_eq!(at(old.len()), new.len());

        // Punctuation the formatter adds earlier (the `;`) doesn't shift it,
        // and punctuation just before the caret is kept.
        let old = "function f( ){return x}\nconsole.log(f())";
        let new = "function f() {\n  return x;\n}\nconsole.log(f());";
        let span = changed_span(old, new).unwrap();
        let at = |text: &str| {
            let offset = old.find(text).unwrap() + text.len();
            &new[..formatted_offset(old, span, offset)]
        };
        assert!(at("console.lo").ends_with("\nconsole.lo"));
        assert!(at("console.log(").ends_with("\nconsole.log("));
        assert!(at("return x").ends_with("return x"));
    }

    #[test]
    fn changed_span_covers_only_what_differs() {
        assert_eq!(changed_span("same", "same"), None);
        assert_eq!(
            changed_span("fn a(){x}\nfn b(){}", "fn a() { x }\nfn b(){}"),
            Some((6, 8, " { x "))
        );
        // Growing or shrinking at either end.
        assert_eq!(changed_span("ab", "abc"), Some((2, 2, "c")));
        assert_eq!(changed_span("abc", "bc"), Some((0, 1, "")));
        // Repeated text can't be counted as both prefix and suffix.
        assert_eq!(changed_span("aa", "aaa"), Some((2, 2, "a")));
        // Never splits a character: é and è share their first byte.
        assert_eq!(changed_span("xé", "xè"), Some((1, 3, "è")));
        assert_eq!(changed_span("éy", "èy"), Some((0, 2, "è")));
    }

    fn diagnostic(severity: u8) -> LspDiagnostic {
        let at = LspPosition {
            line: 0,
            character: 0,
        };
        LspDiagnostic {
            range: LspRange { start: at, end: at },
            severity,
            message: String::new(),
            raw: serde_json::Value::Null,
            origin: None,
        }
    }

    #[test]
    fn only_lines_whose_problems_changed_are_redrawn() {
        let at = |line, message: &str| {
            let mut problem = diagnostic(1);
            problem.range.start.line = line;
            problem.range.end.line = line;
            problem.message = message.into();
            problem
        };
        let old = vec![at(3, "a"), at(10, "b"), at(20, "c")];
        assert_eq!(changed_diagnostic_lines(&old, &old.clone()), None);
        // One changed message: only its line.
        let new = vec![at(3, "a"), at(10, "b2"), at(20, "c")];
        assert_eq!(changed_diagnostic_lines(&old, &new), Some((10, 10)));
        // One gone and one new: both lines and those between.
        let new = vec![at(10, "b"), at(20, "c"), at(25, "d")];
        assert_eq!(changed_diagnostic_lines(&old, &new), Some((3, 25)));
    }

    #[test]
    fn problems_below_an_edit_move_with_their_lines() {
        let at = |line| {
            let mut problem = diagnostic(1);
            problem.range.start.line = line;
            problem.range.end.line = line;
            problem
        };
        let mut problems = vec![at(2), at(5), at(9)];
        // Two lines added by an edit ending on line 5.
        shift_diagnostics(&mut problems, 5, 2);
        let lines: Vec<u32> = problems.iter().map(|p| p.range.start.line).collect();
        assert_eq!(lines, [2, 5, 11]);
        // Three removed.
        shift_diagnostics(&mut problems, 3, -3);
        let lines: Vec<u32> = problems.iter().map(|p| p.range.start.line).collect();
        assert_eq!(lines, [2, 2, 8]);
    }

    #[test]
    fn problem_counts_count_errors_and_warnings_only() {
        let diagnostics: Vec<_> = [1, 2, 1, 3, 4, 2, 1].into_iter().map(diagnostic).collect();
        assert_eq!(problem_counts(diagnostics.iter()), (3, 2));
        assert_eq!(problem_counts([].iter()), (0, 0));
    }
}
