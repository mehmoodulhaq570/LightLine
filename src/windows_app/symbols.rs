// Go to Symbol: `@` in Quick Open (Ctrl+P) lists the active file's
// functions, types, fields and so on; Enter jumps to one. The language
// server is asked when `@` is typed, once per version of the file.
//
// `#` (or Ctrl+T) searches the whole project instead: every running
// language server is asked for what matches the text typed after it.

use super::*;
use lightline::lsp::{Command as LspCommand, Symbol, WorkspaceSymbol};

/// The project-wide search behind `#`.
#[derive(Default)]
pub(super) struct WorkspaceSearch {
    // The text it's for, and the request's id.
    query: String,
    id: u64,
    // Servers that haven't answered yet.
    waiting: usize,
    found: Vec<WorkspaceSymbol>,
    error: Option<String>,
}

pub(super) struct FileSymbols {
    // The document's `id` and LSP version the list is for.
    document: u64,
    version: i32,
    symbols: Vec<Symbol>,
    // Why there's no list, when the server couldn't give one.
    error: Option<String>,
}

/// The active file's symbols from its language extension's `outline.scm`,
/// for a file whose server has none to give (not installed, not running, or
/// no server for the language at all).
pub(super) struct OutlineSymbols {
    // The document and revision of its text the list is for.
    document: u64,
    revision: u64,
    symbols: Vec<Symbol>,
}

pub(super) struct SymbolsRequest {
    language: LspLanguage,
    id: u64,
    uri: String,
    version: i32,
    document: u64,
}

impl App {
    /// Asks for the active file's symbols when Quick Open is in `@` mode
    /// and the list isn't for this version of the file yet.
    pub(super) fn ensure_symbols(&mut self, hwnd: HWND) {
        if !self.quick_open || self.language_pick || !self.quick_query.starts_with('@') {
            return;
        }
        if self.welcome || self.tab().read_only() {
            return;
        }
        self.ensure_outline();
        if self.tab().lsp_language().is_none() {
            return;
        }
        if !self.tab().lsp_opened {
            self.ensure_lsp(hwnd);
        }
        let tab = self.tab();
        let document = tab.document.id();
        let version = tab.lsp_version;
        let current =
            |symbols: &FileSymbols| symbols.document == document && symbols.version == version;
        if self.file_symbols.as_ref().is_some_and(current)
            || self
                .symbols_request
                .as_ref()
                .is_some_and(|request| request.document == document && request.version == version)
        {
            return;
        }
        let (Some(language), Some(path), true) = (
            tab.lsp_language,
            tab.document.path.as_deref(),
            tab.lsp_opened,
        ) else {
            return;
        };
        let uri = lsp::file_uri(path);
        self.request_id += 1;
        let id = self.request_id;
        if self.tab_lsp(self.active).is_some_and(|client| {
            client.send(LspCommand::DocumentSymbols {
                id,
                uri: uri.clone(),
                version,
            })
        }) {
            self.symbols_request = Some(SymbolsRequest {
                language,
                id,
                uri,
                version,
                document,
            });
        }
    }

    pub(super) fn finish_symbols(
        &mut self,
        language: LspLanguage,
        id: u64,
        uri: &str,
        version: i32,
        result: Result<Vec<Symbol>, String>,
    ) {
        let Some(request) = self.symbols_request.take_if(|request| {
            request.language == language
                && request.id == id
                && request.uri == uri
                && request.version == version
        }) else {
            return;
        };
        let (symbols, error) = match result {
            Ok(symbols) => (symbols, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        self.file_symbols = Some(FileSymbols {
            document: request.document,
            version,
            symbols,
            error,
        });
        self.quick_select(self.quick_selected);
    }

    // Lists the active file's symbols from its outline query, when its
    // language extension has one and the list isn't for this text yet. The
    // syntax worker answers from the tree it keeps; no process starts.
    fn ensure_outline(&mut self) {
        let tab = self.tab();
        let (document, revision) = (tab.document.id(), tab.document.revision());
        if self
            .outline_symbols
            .as_ref()
            .is_some_and(|outline| outline.document == document && outline.revision == revision)
        {
            return;
        }
        let Some(syntax) = tab.syntax.as_ref().filter(|syntax| {
            syntax
                .extension()
                .is_some_and(|language| language.has_outline())
        }) else {
            return;
        };
        let Some(items) = syntax.outline() else {
            return;
        };
        let symbols = items
            .into_iter()
            .map(|item| {
                let line = tab.document.line(item.line);
                let column = line.get(..item.byte).unwrap_or(line);
                Symbol {
                    name: item.text,
                    kind: 0,
                    container: item.container,
                    position: lsp::Position {
                        line: item.line as u32,
                        character: column.encode_utf16().count() as u32,
                    },
                }
            })
            .collect();
        self.outline_symbols = Some(OutlineSymbols {
            document,
            revision,
            symbols,
        });
    }

    // The active file's symbols, whichever version they're for: an older
    // list shows while a new one loads.
    fn active_symbols(&self) -> Option<&FileSymbols> {
        self.file_symbols
            .as_ref()
            .filter(|symbols| symbols.document == self.doc().id())
    }

    // The active file's outline list, whichever revision it's for.
    fn active_outline(&self) -> Option<&OutlineSymbols> {
        self.outline_symbols
            .as_ref()
            .filter(|outline| outline.document == self.doc().id())
    }

    // The list `@` shows: the server's, unless it has nothing to give and
    // the outline does.
    fn symbol_list(&self) -> Option<&[Symbol]> {
        let server = self
            .active_symbols()
            .filter(|file| file.error.is_none() && !file.symbols.is_empty());
        match (server, self.active_outline()) {
            (Some(file), _) => Some(&file.symbols),
            (None, Some(outline)) => Some(&outline.symbols),
            (None, None) => self.active_symbols().map(|file| &file.symbols[..]),
        }
    }

    /// The symbols matching what's typed after `@`, in file order.
    pub(super) fn quick_symbols(&self) -> Vec<&Symbol> {
        let query = self
            .quick_query
            .trim_start_matches('@')
            .trim()
            .to_lowercase();
        self.symbol_list()
            .map(|symbols| {
                symbols
                    .iter()
                    .filter(|symbol| symbol.name.to_lowercase().contains(&query))
                    .take(500)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What the `@` list shows when it's empty.
    pub(super) fn symbols_empty_message(&self) -> String {
        if self.active_outline().is_some() {
            return "No matching symbols".into();
        }
        if self.tab().lsp_language().is_none() {
            return "Symbols need a language server, and this file type has none".into();
        }
        match self.active_symbols() {
            _ if self.symbols_request.is_some() => "Loading symbols...".into(),
            Some(FileSymbols {
                error: Some(reason),
                ..
            }) => format!("No symbols: {reason}"),
            Some(_) => "No matching symbols".into(),
            None => self.no_server_reason(),
        }
    }

    pub(super) fn jump_to_symbol(&mut self, hwnd: HWND, index: usize) {
        let Some(position) = self
            .quick_symbols()
            .get(index)
            .map(|symbol| symbol.position)
        else {
            return;
        };
        let doc = self.doc();
        let line = (position.line as usize).min(doc.line_count().saturating_sub(1));
        let byte = lsp::utf16_to_byte(doc.line(line), position.character);
        self.move_cursor(Pos { line, byte }, false);
        self.keep_cursor_visible(hwnd);
    }
}

impl App {
    /// Ctrl+T: Quick Open on the project-wide search.
    pub(super) fn show_workspace_symbols(&mut self, hwnd: HWND) {
        self.show_quick_open(hwnd);
        self.quick_query = "#".into();
        self.ensure_workspace_symbols();
    }

    /// Asks every running language server for the symbols matching what's
    /// typed after `#`, when that changed.
    pub(super) fn ensure_workspace_symbols(&mut self) {
        if !self.quick_open || self.language_pick || !self.quick_query.starts_with('#') {
            return;
        }
        let query = self.quick_query[1..].trim().to_owned();
        if query == self.workspace_search.query && self.workspace_search.id != 0 {
            return;
        }
        self.request_id += 1;
        let id = self.request_id;
        let mut waiting = 0;
        if !query.is_empty() {
            for client in &self.lsp {
                if client.send(LspCommand::WorkspaceSymbols {
                    id,
                    query: query.clone(),
                }) {
                    waiting += 1;
                }
            }
        }
        self.workspace_search = WorkspaceSearch {
            query,
            id,
            waiting,
            found: Vec::new(),
            error: None,
        };
    }

    pub(super) fn finish_workspace_symbols(
        &mut self,
        id: u64,
        result: Result<Vec<WorkspaceSymbol>, String>,
    ) {
        let search = &mut self.workspace_search;
        if id != search.id {
            return;
        }
        search.waiting = search.waiting.saturating_sub(1);
        match result {
            Ok(found) => search.found.extend(found),
            Err(reason) => search.error = Some(reason),
        }
        search.found.truncate(500);
        self.quick_select(self.quick_selected);
    }

    pub(super) fn quick_workspace_symbols(&self) -> &[WorkspaceSymbol] {
        &self.workspace_search.found
    }

    /// What the `#` list shows when it's empty.
    pub(super) fn workspace_symbols_message(&self) -> String {
        let search = &self.workspace_search;
        if self.lsp.is_empty() {
            "No language server is running yet: open one of the project's source files".into()
        } else if search.query.is_empty() {
            "Type a name to search the whole project".into()
        } else if search.waiting > 0 {
            "Searching...".into()
        } else if let Some(reason) = &search.error {
            format!("No symbols: {reason}")
        } else {
            "No matching symbols".into()
        }
    }

    pub(super) fn jump_to_workspace_symbol(&mut self, hwnd: HWND, index: usize) {
        let Some(found) = self.workspace_search.found.get(index).cloned() else {
            return;
        };
        let Some(path) = lsp::uri_to_path(&found.uri) else {
            return;
        };
        self.open(hwnd, Some(path));
        let position = found.symbol.position;
        let doc = self.doc();
        let line = (position.line as usize).min(doc.line_count().saturating_sub(1));
        let byte = lsp::utf16_to_byte(doc.line(line), position.character);
        self.move_cursor(Pos { line, byte }, false);
        self.keep_cursor_visible(hwnd);
    }

    /// "Point  ·  struct  —  src/geometry.rs:12".
    pub(super) fn workspace_symbol_label(&self, found: &WorkspaceSymbol) -> String {
        let place = lsp::uri_to_path(&found.uri)
            .map(|path| {
                let path = path.display().to_string();
                // Within the workspace, relative to it. Windows paths differ
                // in case (servers send the drive letter in lowercase).
                let root = self
                    .workspace_root
                    .as_deref()
                    .map(|root| display_path(root).trim_end_matches('\\').to_owned());
                match root {
                    Some(root)
                        if path.len() > root.len()
                            && path.is_char_boundary(root.len())
                            && path[..root.len()].eq_ignore_ascii_case(&root) =>
                    {
                        path[root.len()..].trim_start_matches('\\').to_owned()
                    }
                    _ => path,
                }
            })
            .unwrap_or_default();
        format!(
            "{}  —  {place}:{}",
            symbol_label(&found.symbol),
            found.symbol.position.line + 1
        )
    }
}

/// "new  ·  method in impl Point".
pub(super) fn symbol_label(symbol: &Symbol) -> String {
    let kind = kind_name(symbol.kind);
    match (kind, symbol.container.as_str()) {
        ("", "") => symbol.name.clone(),
        ("", container) => format!("{}  ·  in {container}", symbol.name),
        (kind, "") => format!("{}  ·  {kind}", symbol.name),
        (kind, container) => format!("{}  ·  {kind} in {container}", symbol.name),
    }
}

// LSP SymbolKind, as a word.
fn kind_name(kind: u8) -> &'static str {
    match kind {
        1 => "file",
        2 => "module",
        3 => "namespace",
        4 => "package",
        5 => "class",
        6 => "method",
        7 => "property",
        8 => "field",
        9 => "constructor",
        10 => "enum",
        11 => "interface",
        12 => "function",
        13 => "variable",
        14 => "constant",
        22 => "enum member",
        23 => "struct",
        24 => "event",
        25 => "operator",
        26 => "type parameter",
        // Object, and kinds for values: rust-analyzer marks `impl` blocks
        // as objects, whose name says what they are.
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightline::lsp::Position;

    #[test]
    fn labels_say_what_and_where() {
        let symbol = |name: &str, kind, container: &str| Symbol {
            name: name.into(),
            kind,
            container: container.into(),
            position: Position {
                line: 0,
                character: 0,
            },
        };
        assert_eq!(symbol_label(&symbol("main", 12, "")), "main  ·  function");
        assert_eq!(
            symbol_label(&symbol("new", 6, "impl Point")),
            "new  ·  method in impl Point"
        );
        assert_eq!(symbol_label(&symbol("impl Point", 19, "")), "impl Point");
        assert_eq!(symbol_label(&symbol("x", 99, "Point")), "x  ·  in Point");
    }
}
