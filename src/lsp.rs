//! Small, on-demand LSP clients for language-support slices.

use serde_json::{Map, Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command as ProcessCommand, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Rust,
    Python,
    C,
    TypeScript,
    Go,
    /// A language from an installed extension (see `extension_language`).
    Extension(ExtensionLanguageId),
}

/// An extension language registered with `extension_language`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExtensionLanguageId(u16);

// Extension languages that have been given a server, by id. Their names live
// for the rest of the process: there is one per installed language at most.
struct ExtensionEntry {
    name: &'static str,
    language_id: &'static str,
    servers: Vec<String>,
}

static EXTENSION_LANGUAGES: Mutex<Vec<ExtensionEntry>> = Mutex::new(Vec::new());

/// The LSP language for the extension language `name`, whose server expects
/// documents as `language_id` and which its extension serves with
/// `servers`, in the order to try them. Registering it again keeps its id.
pub fn extension_language(name: &str, language_id: &str, servers: &[String]) -> Language {
    let mut entries = EXTENSION_LANGUAGES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let index = match entries.iter().position(|entry| entry.name == name) {
        Some(index) => {
            let entry = &mut entries[index];
            if entry.language_id != language_id {
                entry.language_id = Box::leak(language_id.to_string().into_boxed_str());
            }
            if entry.servers != servers {
                entry.servers = servers.to_vec();
            }
            index
        }
        None => {
            entries.push(ExtensionEntry {
                name: Box::leak(name.to_string().into_boxed_str()),
                language_id: Box::leak(language_id.to_string().into_boxed_str()),
                servers: servers.to_vec(),
            });
            entries.len() - 1
        }
    };
    Language::Extension(ExtensionLanguageId(index as u16))
}

fn extension_entry<T>(id: ExtensionLanguageId, read: impl FnOnce(&ExtensionEntry) -> T) -> T {
    let entries = EXTENSION_LANGUAGES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Ids are only made by `extension_language`, and entries never go.
    read(&entries[id.0 as usize])
}

impl Language {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Python => "Python",
            Self::C => "C/C++",
            Self::TypeScript => "TypeScript/JavaScript",
            Self::Go => "Go",
            Self::Extension(id) => extension_entry(id, |entry| entry.name),
        }
    }

    pub fn language_id(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::C => "c",
            Self::TypeScript => "typescript",
            Self::Go => "go",
            Self::Extension(id) => extension_entry(id, |entry| entry.language_id),
        }
    }

    fn document_language_id(self, uri: &str) -> &'static str {
        let path = uri_to_path(uri);
        let extension = path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match (self, extension.as_str()) {
            (Self::C, "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino") => "cpp",
            (Self::TypeScript, "js" | "mjs" | "cjs") => "javascript",
            (Self::TypeScript, "jsx") => "javascriptreact",
            (Self::TypeScript, "tsx") => "typescriptreact",
            // A tool that checks many languages, such as a spell checker,
            // is told each file's own language.
            (Self::Extension(_), _) if self.language_id().is_empty() => {
                standard_language_id(&extension)
            }
            _ => self.language_id(),
        }
    }
}

/// The LSP language id editors send for a file with `extension` (lower
/// case), as VS Code names them; `plaintext` when it isn't known.
pub fn standard_language_id(extension: &str) -> &'static str {
    match extension {
        "rs" => "rust",
        "py" | "pyi" | "pyw" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" => "ruby",
        "php" => "php",
        "lua" => "lua",
        "dart" => "dart",
        "md" | "markdown" => "markdown",
        "json" => "json",
        "jsonc" => "jsonc",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "vue" => "vue",
        "svelte" => "svelte",
        "sh" | "bash" | "zsh" => "shellscript",
        "ps1" => "powershell",
        "sql" => "sql",
        "tex" => "latex",
        "ex" | "exs" => "elixir",
        "hs" => "haskell",
        "zig" => "zig",
        _ => "plaintext",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: u8,
    pub message: String,
    /// As the server sent it (code, source, data), to hand back when asking
    /// for its fixes; Null when it came from elsewhere.
    pub raw: Value,
    /// The server that reported it, set when it reaches a file: a file's
    /// list holds its language server's problems and those of tools such
    /// as a spell checker, each replaced when that server sends new ones.
    pub origin: Option<Language>,
}

/// A function, type, field... in a file (textDocument/documentSymbol).
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub name: String,
    /// LSP SymbolKind: 5 class, 6 method, 12 function, 23 struct...
    pub kind: u8,
    /// What it's inside, such as its `impl` or class; empty at the top.
    pub container: String,
    /// Where its name is.
    pub position: Position,
}

/// Text the server shows inside a line without it being in the file, such
/// as a variable's type (textDocument/inlayHint).
#[derive(Clone, Debug, PartialEq)]
pub struct InlayHint {
    pub position: Position,
    /// The text, with its padding spaces included.
    pub label: String,
}

/// A symbol found in the whole project (workspace/symbol).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSymbol {
    pub symbol: Symbol,
    pub uri: String,
}

/// The signature of the call the caret is in (textDocument/signatureHelp).
#[derive(Clone, Debug, PartialEq)]
pub struct SignatureHelp {
    /// Such as `fn add(left: i32, right: i32) -> i32`.
    pub label: String,
    /// The byte range in `label` of the parameter being typed.
    pub active: Option<(usize, usize)>,
}

/// A fix or refactoring the server offers at a place (textDocument/codeAction).
#[derive(Clone, Debug)]
pub struct CodeAction {
    pub title: String,
    /// "quickfix", "refactor.extract", "source.organizeImports"..., or "".
    pub kind: String,
    pub preferred: bool,
    pub edit: Vec<FileEdit>,
    /// A server command to run after the edit: its name and arguments.
    pub command: Option<(String, Value)>,
}

#[derive(Clone, Debug)]
pub struct Location {
    pub uri: String,
    pub range: Range,
}

#[derive(Clone, Debug)]
pub struct TextEdit {
    pub range: Range,
    pub text: String,
}

/// The edits a rename makes in one file.
#[derive(Clone, Debug)]
pub struct FileEdit {
    pub uri: String,
    /// Which version of the open file the edits are for, if the server says.
    pub version: Option<i32>,
    pub edits: Vec<TextEdit>,
}

#[derive(Clone, Debug)]
pub struct CompletionItem {
    pub label: String,
    pub kind: u8,
    pub detail: Option<String>,
    // Text to insert: the server's textEdit.newText, else insertText, else
    // label. A snippet (see `snippet`) is kept as sent, for expand_snippet;
    // other text has any stray placeholders stripped.
    pub insert: String,
    // Whether `insert` is snippet syntax, with tab stops ($1, ${2:name}, $0).
    pub snippet: bool,
    // The server's own replacement range, when it sent a textEdit. The GUI
    // applies this range if present, otherwise it replaces the identifier
    // prefix it tracked when the request was made.
    pub edit_start: Option<Position>,
    pub edit_end: Option<Position>,
    // Other edits to make with it, such as the import a name from another
    // module needs (additionalTextEdits), in the document as it was asked.
    pub extra_edits: Vec<TextEdit>,
    // The item as the server sent it, when it may still have such edits to
    // give: sent back with completionItem/resolve once it's chosen.
    pub resolve: Option<Value>,
}

pub enum Command {
    Open {
        uri: String,
        text: String,
        version: i32,
    },
    Change {
        uri: String,
        version: i32,
        range: Range,
        text: String,
    },
    Save {
        uri: String,
    },
    Close {
        uri: String,
    },
    Hover {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    Definition {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    References {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    /// The callers of the function at `position`, or with `outgoing` the
    /// functions it calls.
    Calls {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
        outgoing: bool,
    },
    Format {
        id: u64,
        uri: String,
        version: i32,
    },
    Completion {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    /// completionItem/resolve for a chosen item (`CompletionItem::resolve`),
    /// for the edits it comes with; `version` is the file's after it was
    /// inserted.
    ResolveCompletion {
        id: u64,
        uri: String,
        version: i32,
        item: Value,
    },
    Rename {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
        new_name: String,
    },
    /// Files LightLine changed on disk without having them open.
    FilesChanged {
        uris: Vec<String>,
    },
    /// Fixes and refactorings for `range`, given the problems in it; with
    /// `only`, just those kinds (such as "source").
    CodeActions {
        id: u64,
        uri: String,
        version: i32,
        range: Range,
        diagnostics: Vec<Diagnostic>,
        only: Vec<String>,
    },
    /// The signature of the call at `position`.
    SignatureHelp {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    /// Inlay hints for `range` of the file.
    InlayHints {
        id: u64,
        uri: String,
        version: i32,
        range: Range,
    },
    /// The other places the name at `position` is used in the file.
    Highlights {
        id: u64,
        uri: String,
        version: i32,
        position: Position,
    },
    /// Symbols matching `query` anywhere in the project.
    WorkspaceSymbols {
        id: u64,
        query: String,
    },
    /// The file's functions, types and so on, for Go to Symbol.
    DocumentSymbols {
        id: u64,
        uri: String,
        version: i32,
    },
    /// Runs a command from a code action, if the server offers it.
    ExecuteCommand {
        command: String,
        arguments: Value,
    },
    Shutdown,
}

pub enum Event {
    /// The server for `root` answered `initialize` and takes requests.
    Ready {
        language: Language,
        root: PathBuf,
    },
    Diagnostics {
        language: Language,
        uri: String,
        version: Option<i32>,
        items: Vec<Diagnostic>,
    },
    Hover {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        text: Option<String>,
    },
    Definition {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        targets: Vec<Location>,
    },
    References {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        locations: Vec<Location>,
    },
    Calls {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        outgoing: bool,
        /// The function asked about.
        name: String,
        /// Each caller or callee and where to jump, or why there is no list.
        result: Result<Vec<(String, Location)>, String>,
    },
    Format {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        edits: Vec<TextEdit>,
    },
    Completion {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        items: Vec<CompletionItem>,
    },
    /// A chosen completion's other edits (its import), from
    /// completionItem/resolve; empty when it has none.
    CompletionResolved {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        edits: Vec<TextEdit>,
    },
    /// The edits per file, or why the server won't rename.
    Rename {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        result: Result<Vec<FileEdit>, String>,
    },
    CodeActions {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        result: Result<Vec<CodeAction>, String>,
    },
    DocumentSymbols {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        result: Result<Vec<Symbol>, String>,
    },
    WorkspaceSymbols {
        language: Language,
        id: u64,
        result: Result<Vec<WorkspaceSymbol>, String>,
    },
    InlayHints {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        /// None when the server answered with an error.
        hints: Option<Vec<InlayHint>>,
    },
    /// The server's hints changed (rust-analyzer says so once it has
    /// loaded the project): ask again for the files that are open.
    InlayHintsStale {
        language: Language,
    },
    /// Where the name asked about is used in the file; None when the server
    /// answered with an error.
    Highlights {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        ranges: Option<Vec<Range>>,
    },
    /// None when the caret isn't in a call.
    SignatureHelp {
        language: Language,
        id: u64,
        uri: String,
        version: i32,
        help: Option<SignatureHelp>,
    },
    /// Edits the server asked for itself (workspace/applyEdit), usually
    /// while running a code action's command, or why they can't be made.
    ApplyEdit {
        language: Language,
        result: Result<Vec<FileEdit>, String>,
    },
    // `root` tells apart servers of one language started for different projects.
    Stopped {
        language: Language,
        root: PathBuf,
        message: String,
        /// The server (or what it needs) isn't installed, so starting it
        /// again won't help until the user installs it.
        missing: bool,
    },
    Status {
        language: Language,
        message: String,
    },
    /// The server isn't installed and can be downloaded, which needs the
    /// user's consent (see `allow_pyright_install`). The client for `root`
    /// has stopped.
    InstallNeeded {
        language: Language,
        root: PathBuf,
    },
}

pub struct Client {
    language: Language,
    root: PathBuf,
    sender: Sender<Input>,
}

// What a server's worker thread waits for: a command from the editor, or
// word from the reader thread that the server sent a message. One queue for
// both lets the worker sleep until there is work; it used to wake every
// 30 ms to check two queues, all the time a language server was running.
enum Input {
    Command(Command),
    ServerMessage,
}

#[derive(Clone, Debug)]
pub struct ServerConfig {
    pub language: Language,
    pub display_name: String,
    pub command: String,
    pub args: Vec<String>,
    pub settings: Value,
    /// Sent as `initializationOptions` (an extension server's recipe).
    pub initialization_options: Value,
}

struct PendingHover {
    uri: String,
    version: i32,
    position: Position,
    retries: u8,
}

// Tracks in-flight requests by id so the reader loop can route each response
// back to the right kind of event. Hover keeps a retry budget because
// rust-analyzer answers with a "server busy" code while it is still indexing.
#[derive(Default)]
struct Pending {
    hovers: HashMap<u64, PendingHover>,
    definitions: HashMap<u64, PendingHover>,
    references: HashMap<u64, PendingHover>,
    formats: HashMap<u64, (String, i32)>,
    // Call hierarchy takes two requests under one id: `calls_prepare` waits
    // for the function, `calls` for its callers or callees.
    calls_prepare: HashMap<u64, (PendingHover, bool)>,
    calls: HashMap<u64, (PendingHover, bool, String)>,
    completions: HashMap<u64, PendingHover>,
    // completionItem/resolve requests: the file's uri and version.
    resolves: HashMap<u64, (String, i32)>,
    renames: HashMap<u64, PendingHover>,
    code_actions: HashMap<u64, PendingHover>,
    symbols: HashMap<u64, PendingHover>,
    signatures: HashMap<u64, PendingHover>,
    workspace_symbols: std::collections::HashSet<u64>,
    inlay_hints: HashMap<u64, PendingHover>,
    highlights: HashMap<u64, PendingHover>,
    // The commands the server runs (executeCommandProvider), and the next
    // id for running one; nothing waits for their answers.
    server_commands: Vec<String>,
    next_command_id: u64,
    // Set for a server that takes only whole documents (harper-ls, taplo):
    // the text of each open one, by uri, kept here so the editor still sends
    // only what changed.
    whole_texts: Option<HashMap<String, String>>,
    // The one of them that changed since the server last got it, and its
    // version. It's sent once no more changes wait: an edit at a hundred
    // carets is a hundred changes.
    unsent: Option<(String, i32)>,
}

// Whether the server's initialize answer asks for the whole text at every
// change: textDocumentSync is 1, by itself or as `change`.
fn wants_whole_text(message: &Value) -> bool {
    let sync = message.pointer("/result/capabilities/textDocumentSync");
    sync.and_then(|sync| sync.as_u64().or_else(|| sync.get("change")?.as_u64())) == Some(1)
}

// Sends the whole text that changed, if one did.
fn send_whole_text(stdin: &mut impl io::Write, pending: &mut Pending) -> io::Result<()> {
    let Some((uri, version)) = pending.unsent.take() else {
        return Ok(());
    };
    let Some(text) = pending.whole_texts.as_ref().and_then(|t| t.get(&uri)) else {
        return Ok(());
    };
    let message = json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
        "textDocument":{"uri":uri,"version":version},
        "contentChanges":[{"text":text}]
    }});
    write_packet(stdin, &message)
}

// Makes one change in `text`, whose lines end with \n.
fn change_text(text: &mut String, range: Range, new: &str) {
    let offset = |position: Position| {
        let start = match position.line as usize {
            0 => 0,
            line => match text.match_indices('\n').nth(line - 1) {
                Some((at, _)) => at + 1,
                None => return text.len(),
            },
        };
        let line = text[start..].split('\n').next().unwrap_or_default();
        start + utf16_to_byte(line, position.character)
    };
    let start = offset(range.start);
    let end = offset(range.end).max(start);
    text.replace_range(start..end, new);
}

fn hover_request(id: u64, hover: &PendingHover) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover","params":{
        "textDocument":{"uri":hover.uri},
        "position":{"line":hover.position.line,"character":hover.position.character}
    }})
}

fn definition_request(id: u64, request: &PendingHover) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/definition","params":{
        "textDocument":{"uri":request.uri},
        "position":{"line":request.position.line,"character":request.position.character}
    }})
}

fn references_request(id: u64, request: &PendingHover) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/references","params":{
        "textDocument":{"uri":request.uri},
        "position":{"line":request.position.line,"character":request.position.character},
        "context":{"includeDeclaration":true}
    }})
}

fn prepare_calls_request(id: u64, request: &PendingHover) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/prepareCallHierarchy","params":{
        "textDocument":{"uri":request.uri},
        "position":{"line":request.position.line,"character":request.position.character}
    }})
}

fn calls_request(id: u64, item: &Value, outgoing: bool) -> Value {
    let method = if outgoing {
        "callHierarchy/outgoingCalls"
    } else {
        "callHierarchy/incomingCalls"
    };
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"item":item}})
}

/// An incoming call jumps to where the caller makes it; an outgoing call to
/// the called function's name.
fn parse_calls(message: &Value, outgoing: bool) -> Vec<(String, Location)> {
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|call| {
            let item = call.get(if outgoing { "to" } else { "from" })?;
            let name = item.get("name")?.as_str()?.to_owned();
            let range = if outgoing {
                item.get("selectionRange")
            } else {
                call.pointer("/fromRanges/0")
                    .or_else(|| item.get("selectionRange"))
            };
            let location = Location {
                uri: item.get("uri")?.as_str()?.to_owned(),
                range: parse_range(range?)?,
            };
            Some((name, location))
        })
        .take(64)
        .collect()
}

fn format_request(id: u64, uri: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/formatting","params":{
        "textDocument":{"uri":uri},
        "options":{"tabSize":4,"insertSpaces":true}
    }})
}

fn rename_request(id: u64, request: &PendingHover, new_name: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/rename","params":{
        "textDocument":{"uri":request.uri},
        "position":{"line":request.position.line,"character":request.position.character},
        "newName":new_name
    }})
}

fn code_action_request(
    id: u64,
    request: &PendingHover,
    range: Range,
    diagnostics: &[Diagnostic],
    only: &[String],
) -> Value {
    let position = |at: Position| json!({"line":at.line,"character":at.character});
    let range_json =
        |range: Range| json!({"start":position(range.start),"end":position(range.end)});
    // As the server sent them, at where they are now: problems below an
    // edit move with their lines until the server sends new ones.
    let diagnostics: Vec<Value> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.raw.is_object())
        .map(|diagnostic| {
            let mut raw = diagnostic.raw.clone();
            raw["range"] = range_json(diagnostic.range);
            raw
        })
        .collect();
    let mut context = json!({"diagnostics":diagnostics,"triggerKind":1});
    if !only.is_empty() {
        context["only"] = json!(only);
    }
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/codeAction","params":{
        "textDocument":{"uri":request.uri},
        "range":range_json(range),
        "context":context
    }})
}

fn completion_request(id: u64, request: &PendingHover) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"textDocument/completion","params":{
        "textDocument":{"uri":request.uri},
        "position":{"line":request.position.line,"character":request.position.character},
        "context":{"triggerKind":1}
    }})
}

impl Client {
    pub fn start(
        language: Language,
        root: PathBuf,
        python_interpreter: Option<PathBuf>,
        events: Sender<Event>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (sender, commands) = mpsc::channel();
        let server_root = root.clone();
        let config = server_config(language, python_interpreter.as_deref());
        let arrivals = sender.clone();
        thread::spawn(move || run_server(server_root, config, commands, arrivals, events, wake));
        Self {
            language,
            root,
            sender,
        }
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn send(&self, command: Command) -> bool {
        self.sender.send(Input::Command(command)).is_ok()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.sender.send(Input::Command(Command::Shutdown));
    }
}

pub fn server_config(language: Language, python_interpreter: Option<&Path>) -> ServerConfig {
    match language {
        Language::Rust => ServerConfig {
            language,
            display_name: "rust-analyzer".into(),
            command: "rust-analyzer".into(),
            args: Vec::new(),
            // Go to Symbol in Workspace finds functions and the rest too, not
            // only types (its default).
            settings: json!({"rust-analyzer": {"workspace": {"symbol": {"search": {
                "kind": "all_symbols"
            }}}}}),
            initialization_options: Value::Null,
        },
        Language::Python => ServerConfig {
            language,
            display_name: "Pyright".into(),
            command: "pyright-langserver".into(),
            args: vec!["--stdio".into()],
            settings: python_settings(python_interpreter),
            initialization_options: Value::Null,
        },
        Language::C => ServerConfig {
            language,
            display_name: "clangd".into(),
            command: "clangd".into(),
            args: Vec::new(),
            settings: Value::Null,
            initialization_options: Value::Null,
        },
        Language::TypeScript => ServerConfig {
            language,
            display_name: "typescript-language-server".into(),
            command: "typescript-language-server".into(),
            args: vec!["--stdio".into()],
            settings: Value::Null,
            initialization_options: Value::Null,
        },
        Language::Go => ServerConfig {
            language,
            display_name: "gopls".into(),
            command: "gopls".into(),
            args: Vec::new(),
            settings: Value::Null,
            initialization_options: Value::Null,
        },
        // The command is chosen when the server starts (`extension_server`).
        Language::Extension(_) => ServerConfig {
            language,
            display_name: format!("the {} language server", language.name()),
            command: String::new(),
            args: Vec::new(),
            settings: Value::Null,
            initialization_options: Value::Null,
        },
    }
}

// The command for an extension language's server: the first of its
// extension's servers (or the one settings name) found on PATH. Err is the
// status bar's message saying what was looked for.
fn extension_server(config: &mut ServerConfig) -> Result<PathBuf, String> {
    let Language::Extension(id) = config.language else {
        return Err("not an extension language".into());
    };
    let (name, servers) = extension_entry(id, |entry| (entry.name, entry.servers.clone()));
    let (candidate, program) = crate::extensions::language_servers::resolve(
        name,
        &servers,
        crate::extensions::language_servers::find_command,
    )?;
    config.display_name = candidate.server;
    config.command = candidate.command.command;
    config.args = candidate.command.args;
    config.initialization_options = candidate.initialization_options.unwrap_or(Value::Null);
    Ok(program)
}

fn python_settings(interpreter: Option<&Path>) -> Value {
    let mut python = Map::new();
    if let Some(path) = interpreter {
        python.insert(
            "pythonPath".into(),
            Value::String(path.to_string_lossy().into_owned()),
        );
        if let Some((venv_path, venv)) = venv_from_interpreter(path) {
            python.insert(
                "venvPath".into(),
                Value::String(venv_path.to_string_lossy().into_owned()),
            );
            python.insert("venv".into(), Value::String(venv));
        }
    }
    json!({
        "python": Value::Object(python),
        "python.analysis": {
            "diagnosticMode": "openFilesOnly",
            "autoSearchPaths": true,
            "useLibraryCodeForTypes": true
        }
    })
}

fn venv_from_interpreter(path: &Path) -> Option<(PathBuf, String)> {
    let file = path.file_name()?.to_string_lossy();
    if !file.eq_ignore_ascii_case("python.exe")
        && !file.eq_ignore_ascii_case("python")
        // python3, python3.13
        && (cfg!(windows) || !file.starts_with("python3"))
    {
        return None;
    }
    let scripts_or_bin = path.parent()?;
    let folder_name = scripts_or_bin.file_name()?.to_string_lossy();
    if !folder_name.eq_ignore_ascii_case("Scripts") && !folder_name.eq_ignore_ascii_case("bin") {
        return None;
    }
    let venv = scripts_or_bin.parent()?;
    let parent = venv.parent()?.to_path_buf();
    let name = venv.file_name()?.to_string_lossy().into_owned();
    Some((parent, name))
}

fn emit(event: Event, events: &Sender<Event>, wake: &Arc<dyn Fn() + Send + Sync>) {
    if events.send(event).is_ok() {
        wake();
    }
}

fn stopped(language: Language, root: &Path, message: impl Into<String>, missing: bool) -> Event {
    Event::Stopped {
        language,
        root: root.to_path_buf(),
        message: message.into(),
        missing,
    }
}

/// What to say when the server's program can't be found.
fn not_installed(config: &ServerConfig) -> String {
    let install = match config.language {
        Language::Python => return NODE_MISSING.to_string(),
        Language::Rust => "Install it with `rustup component add rust-analyzer`",
        Language::C if cfg!(windows) => {
            "Install LLVM, which includes it (`winget install LLVM.LLVM`)"
        }
        Language::C if cfg!(target_os = "macos") => {
            "Install Apple's command line tools, which include it (`xcode-select --install`)"
        }
        Language::C => "Install it with your package manager (`sudo apt install clangd`)",
        Language::TypeScript => {
            // The server uses TypeScript's own `tsserver`, which 7 dropped.
            "Install it with `npm install -g typescript-language-server typescript@6`"
        }
        Language::Go => "Install it with `go install golang.org/x/tools/gopls@latest`",
        Language::Extension(_) => "Install it",
    };
    format!(
        "{} isn't installed, or isn't on PATH. {install}, then restart it.",
        config.display_name
    )
}

/// Why the server stopped, in plain words, and whether it is missing (so
/// installing it is the fix) rather than broken.
fn stop_message(config: &ServerConfig, error: &str, stderr: &str) -> (String, bool) {
    let stderr = stderr.trim();
    // rustup's proxy runs, but the toolchain has no rust-analyzer.
    if stderr.contains("Unknown binary 'rust-analyzer") {
        return (
            "rust-analyzer isn't installed for this toolchain. Run \
             `rustup component add rust-analyzer`, then restart it."
                .into(),
            true,
        );
    }
    if stderr.contains("is not recognized as an internal or external command") {
        return (not_installed(config), true);
    }
    // It has no TypeScript, or only 7 (see `not_installed`).
    if config.language == Language::TypeScript && error.contains("valid TypeScript installation") {
        return (
            "The language server needs TypeScript 6 or older. Run \
             `npm install -g typescript@6`, then restart it."
                .into(),
            true,
        );
    }
    // The first lines say what went wrong (a panic, an error); the rest is
    // usually a backtrace.
    let mut detail = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    if detail.chars().count() > 200 {
        detail = detail.chars().take(200).collect::<String>() + "…";
    }
    if detail.is_empty() {
        (error.to_string(), false)
    } else {
        (format!("{error}: {detail}"), false)
    }
}

const NODE_MISSING: &str = if cfg!(windows) {
    "Python support needs Node.js. Install it \
     (`winget install OpenJS.NodeJS.LTS`), then restart Pyright."
} else {
    "Python support needs Node.js. Install it (nodejs.org), then restart Pyright."
};

/// Supply installed MSVC/SDK headers only for files without a compilation
/// database. Project-specific compiler commands remain authoritative.
#[cfg(windows)]
fn clangd_fallback_flags() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    fn latest_directory(root: &Path) -> Option<PathBuf> {
        std::fs::read_dir(root)
            .ok()?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .max_by_key(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .split('.')
                    .map(|part| part.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            })
    }
    let mut includes = Vec::new();
    if let Some(value) = std::env::var_os("INCLUDE") {
        includes.extend(std::env::split_paths(&value).filter(|path| path.is_dir()));
    } else if let Some(program_files) = std::env::var_os("ProgramFiles(x86)") {
        let program_files = PathBuf::from(program_files);
        let vswhere = program_files.join("Microsoft Visual Studio/Installer/vswhere.exe");
        if let Ok(output) = ProcessCommand::new(vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .creation_flags(0x0800_0000)
            .output()
            && output.status.success()
        {
            let installation = String::from_utf8_lossy(&output.stdout);
            if !installation.trim().is_empty()
                && let Some(version) =
                    latest_directory(&Path::new(installation.trim()).join("VC/Tools/MSVC"))
            {
                includes.push(version.join("include"));
            }
        }
        if let Some(sdk) = latest_directory(&program_files.join("Windows Kits/10/Include")) {
            includes.extend(["ucrt", "shared", "um", "winrt"].map(|name| sdk.join(name)));
        }
    }
    includes
        .into_iter()
        .filter(|path| path.is_dir())
        .flat_map(|path| ["-isystem".to_string(), path.to_string_lossy().into_owned()])
        .collect()
}

/// Resolve a program by looking for any of `file_names` in each PATH folder.
fn find_in_path(file_names: &[&str]) -> Option<PathBuf> {
    find_in_path_with(&crate::user_path::path()?, file_names)
}

fn find_in_path_with(path_var: &std::ffi::OsStr, file_names: &[&str]) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .flat_map(|dir| file_names.iter().map(move |name| dir.join(name)))
        .find(|candidate| crate::workflow::is_program(candidate))
}

/// LightLine's own Pyright location, like IDEs that provision language servers
/// for you: `%APPDATA%\LightLine\pyright`.
fn pyright_home() -> Option<PathBuf> {
    Some(crate::settings::Settings::settings_dir()?.join("pyright"))
}

fn managed_pyright_script() -> Option<PathBuf> {
    let script = pyright_home()?
        .join("node_modules")
        .join("pyright")
        .join("langserver.index.js");
    script.is_file().then_some(script)
}

enum PyrightLaunch {
    /// A user-installed `pyright-langserver` on PATH.
    OnPath(PathBuf),
    /// The managed copy under `%APPDATA%\LightLine\pyright`, run with Node.
    Node { script: PathBuf },
    /// Nothing installed yet, but npm and Node exist: install the managed copy.
    Install,
    /// Node.js itself is missing, so no automatic setup is possible.
    Missing(String),
}

fn resolve_pyright() -> PyrightLaunch {
    if let Some(program) = find_in_path(&[
        "pyright-langserver.cmd",
        "pyright-langserver.exe",
        "pyright-langserver.bat",
        "pyright-langserver",
    ]) {
        return PyrightLaunch::OnPath(program);
    }
    let node = find_in_path(&["node.exe", "node"]).is_some();
    if let Some(script) = managed_pyright_script() {
        return if node {
            PyrightLaunch::Node { script }
        } else {
            PyrightLaunch::Missing(NODE_MISSING.into())
        };
    }
    if node && find_in_path(&["npm.cmd", "npm"]).is_some() {
        return PyrightLaunch::Install;
    }
    PyrightLaunch::Missing(NODE_MISSING.into())
}

/// The Pyright LightLine installs for itself; a known version, not whatever
/// npm has newest that day.
pub const PYRIGHT_VERSION: &str = "1.1.414";

static PYRIGHT_INSTALL_ALLOWED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Lets the next Python server start download Pyright, once the user has
/// agreed to it. Until then a start that would need to reports
/// `Event::InstallNeeded` instead.
pub fn allow_pyright_install() {
    PYRIGHT_INSTALL_ALLOWED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// One-time install of Pyright into LightLine's own data folder.
fn install_pyright() -> Result<PathBuf, String> {
    let home = pyright_home().ok_or_else(|| "could not resolve %APPDATA%".to_string())?;
    std::fs::create_dir_all(&home).map_err(|error| error.to_string())?;
    let npm = find_in_path(&["npm.cmd", "npm"]).ok_or("npm not found on PATH")?;
    let mut command = ProcessCommand::new(npm);
    command
        .args([
            "install",
            "--prefix",
            home.to_str().unwrap_or_default(),
            &format!("pyright@{PYRIGHT_VERSION}"),
            "--no-audit",
            "--no-fund",
            "--loglevel=error",
        ])
        .current_dir(&home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    crate::jobs::background(&mut command);
    let output = crate::jobs::output(&mut command).map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("`npm install pyright` failed: {stderr}"));
    }
    managed_pyright_script().ok_or_else(|| "npm install finished without Pyright".to_string())
}

fn run_server(
    root: PathBuf,
    mut config: ServerConfig,
    commands: Receiver<Input>,
    // Tells the worker, waiting on `commands`, that a server message arrived.
    arrivals: Sender<Input>,
    events: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    crate::user_path::complete();
    let mut process = if config.language == Language::Python {
        match resolve_pyright() {
            PyrightLaunch::OnPath(program) if cfg!(not(windows)) => ProcessCommand::new(program),
            PyrightLaunch::OnPath(_) => {
                let mut command = ProcessCommand::new("cmd.exe");
                command.args(["/D", "/C", "pyright-langserver"]);
                command
            }
            PyrightLaunch::Node { script } => {
                let mut command = ProcessCommand::new("node");
                command.arg(script);
                command
            }
            PyrightLaunch::Install
                if !PYRIGHT_INSTALL_ALLOWED.load(std::sync::atomic::Ordering::Relaxed) =>
            {
                emit(
                    Event::InstallNeeded {
                        language: config.language,
                        root: root.clone(),
                    },
                    &events,
                    &wake,
                );
                return;
            }
            PyrightLaunch::Install => {
                emit(
                    Event::Status {
                        language: config.language,
                        message: format!("Downloading Pyright {PYRIGHT_VERSION}…"),
                    },
                    &events,
                    &wake,
                );
                match install_pyright() {
                    Ok(script) => {
                        let mut command = ProcessCommand::new("node");
                        command.arg(script);
                        command
                    }
                    Err(error) => {
                        emit(
                            stopped(
                                config.language,
                                &root,
                                format!(
                                    "Could not set up Pyright automatically: {error}. You can still install it manually with `{} install -g pyright`.",
                                    if cfg!(windows) { "npm.cmd" } else { "npm" }
                                ),
                                false,
                            ),
                            &events,
                            &wake,
                        );
                        return;
                    }
                }
            }
            PyrightLaunch::Missing(message) => {
                emit(
                    stopped(config.language, &root, message, true),
                    &events,
                    &wake,
                );
                return;
            }
        }
    } else if matches!(config.language, Language::Extension(_)) {
        match extension_server(&mut config) {
            Ok(program) => ProcessCommand::new(program),
            Err(message) => {
                emit(
                    stopped(config.language, &root, message, true),
                    &events,
                    &wake,
                );
                return;
            }
        }
    } else {
        ProcessCommand::new(crate::workflow::tool(&config.command))
    };
    process
        .args(&config.args)
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::jobs::background(&mut process);
    let (mut child, _adopted) = match process.spawn() {
        Ok(child) => {
            let adopted = crate::jobs::adopt(&child);
            (child, adopted)
        }
        Err(error) => {
            let missing = error.kind() == io::ErrorKind::NotFound;
            let message = if missing {
                not_installed(&config)
            } else {
                format!("Could not start {}: {error}", config.display_name)
            };
            emit(
                stopped(config.language, &root, message, missing),
                &events,
                &wake,
            );
            return;
        }
    };
    let stderr = Arc::new(Mutex::new(String::new()));
    let stderr_copy = stderr.clone();
    let stderr_reader = child.stderr.take().map(|mut output| {
        thread::spawn(move || {
            let mut message = String::new();
            let _ = output.by_ref().take(4096).read_to_string(&mut message);
            let _ = io::copy(&mut output, &mut io::sink());
            if let Ok(mut saved) = stderr_copy.lock() {
                *saved = message;
            }
        })
    });
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        return;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return;
    };
    let (incoming_tx, incoming_rx) = mpsc::channel();
    let reader_name = config.display_name.clone();
    let reader = thread::spawn(move || {
        let mut stdout = BufReader::new(stdout);
        loop {
            let incoming = match read_packet(&mut stdout) {
                Ok(Some(message)) => Ok(message),
                Ok(None) => Err(format!("{reader_name} stopped unexpectedly")),
                Err(error) => Err(format!("LSP read failed: {error}")),
            };
            let last = incoming.is_err();
            if incoming_tx.send(incoming).is_err() || arrivals.send(Input::ServerMessage).is_err() {
                break;
            }
            if last {
                break;
            }
        }
    });

    let root_uri = file_uri(&root);
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let mut params = json!({
        "processId": std::process::id(),
        "rootUri": root_uri,
        "workspaceFolders": [{"uri":root_uri,"name":name}],
        "capabilities": {
            "general": {"positionEncodings":["utf-16"]},
            "workspace": {
                "configuration":true,
                "workspaceFolders":true,
                "workspaceEdit": {"documentChanges":true},
                "applyEdit":true,
                "executeCommand": {},
                "inlayHint": {"refreshSupport":true}
            },
            "textDocument": {
                "synchronization": {"didSave":true},
                "hover": {"contentFormat":["plaintext","markdown"]},
                "definition": {"linkSupport":false},
                "formatting": {},
                "rename": {"prepareSupport":false},
                "callHierarchy": {},
                "documentSymbol": {"hierarchicalDocumentSymbolSupport":true},
                "inlayHint": {},
                "documentHighlight": {},
                "signatureHelp": {
                    "signatureInformation": {
                        "parameterInformation": {"labelOffsetSupport":true},
                        "activeParameterSupport":true
                    }
                },
                "codeAction": {
                    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": [
                        "", "quickfix", "refactor", "refactor.extract", "refactor.inline",
                        "refactor.rewrite", "source", "source.organizeImports"
                    ]}},
                    "isPreferredSupport":true,
                    "disabledSupport":true
                },
                "completion": {
                    "contextSupport":true,
                    "completionItem": {
                        "snippetSupport":true,
                        "documentationFormat":["plaintext"],
                        "resolveSupport":{"properties":[]}
                    }
                },
                "publishDiagnostics": {"versionSupport":true}
            }
        },
        "clientInfo": {"name":"LightLine","version":"0.1.0"}
    });
    if !config.settings.is_null() {
        params["initializationOptions"] = json!({"settings": config.settings.clone()});
    }
    // rust-analyzer takes its own section as the options themselves.
    if config.language == Language::Rust {
        params["initializationOptions"] = config.settings["rust-analyzer"].clone();
    }
    #[cfg(windows)]
    if config.language == Language::C {
        params["initializationOptions"] = json!({"fallbackFlags": clangd_fallback_flags()});
    }
    if !config.initialization_options.is_null() {
        params["initializationOptions"] = config.initialization_options.clone();
    }
    let initialize = json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":params});
    if write_packet(&mut stdin, &initialize).is_err() {
        emit(
            stopped(
                config.language,
                &root,
                format!("Could not initialize {}", config.display_name),
                false,
            ),
            &events,
            &wake,
        );
        let _ = child.kill();
        let _ = child.wait();
        let _ = reader.join();
        return;
    }

    let mut ready = false;
    let mut waiting = VecDeque::new();
    let mut pending = Pending::default();
    let mut hover_retries: Vec<(Instant, u64, PendingHover)> = Vec::new();
    let mut failure = None;
    'running: loop {
        while let Ok(incoming) = incoming_rx.try_recv() {
            let message = match incoming {
                Ok(message) => message,
                Err(error) => {
                    failure = Some(error);
                    break 'running;
                }
            };
            if is_initialize_response(&message) {
                pending.server_commands = message
                    .pointer("/result/capabilities/executeCommandProvider/commands")
                    .and_then(Value::as_array)
                    .map(|commands| {
                        commands
                            .iter()
                            .filter_map(|command| command.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                pending.whole_texts = wants_whole_text(&message).then(HashMap::new);
                if let Some(error) = message.get("error") {
                    failure = Some(format!(
                        "{} initialization failed: {error}",
                        config.display_name
                    ));
                    break 'running;
                }
                if write_packet(
                    &mut stdin,
                    &json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
                )
                .is_err()
                {
                    failure = Some(format!(
                        "Could not finish {} initialization",
                        config.display_name
                    ));
                    break 'running;
                }
                if !config.settings.is_null()
                    && write_packet(
                        &mut stdin,
                        &json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":config.settings.clone()}}),
                    )
                    .is_err()
                {
                    failure = Some(format!("Could not configure {}", config.display_name));
                    break 'running;
                }
                ready = true;
                emit(
                    Event::Ready {
                        language: config.language,
                        root: root.clone(),
                    },
                    &events,
                    &wake,
                );
                while let Some(command) = waiting.pop_front() {
                    if send_command(&mut stdin, &config, command, &mut pending).is_err() {
                        failure = Some(format!("Could not write to {}", config.display_name));
                        break 'running;
                    }
                }
            } else if let Some(method) = message.get("method").and_then(Value::as_str) {
                if let Some(id) = message.get("id") {
                    let result = match method {
                        "workspace/configuration" => configuration_response(&message, &config),
                        "workspace/workspaceFolders" => json!([{"uri":root_uri,"name":name}]),
                        // Answered before the edit is made: the editor
                        // applies it on its own thread, and an edit only
                        // fails there for a file it can't read or write.
                        "workspace/applyEdit" => {
                            let result = message
                                .pointer("/params/edit")
                                .map_or(Err("it sent no edit".into()), parse_workspace_edit);
                            let answer = match &result {
                                Ok(_) => json!({"applied":true}),
                                Err(reason) => json!({"applied":false,"failureReason":reason}),
                            };
                            emit(
                                Event::ApplyEdit {
                                    language: config.language,
                                    result,
                                },
                                &events,
                                &wake,
                            );
                            answer
                        }
                        "workspace/inlayHint/refresh" => {
                            emit(
                                Event::InlayHintsStale {
                                    language: config.language,
                                },
                                &events,
                                &wake,
                            );
                            Value::Null
                        }
                        _ => Value::Null,
                    };
                    if write_packet(
                        &mut stdin,
                        &json!({"jsonrpc":"2.0","id":id,"result":result}),
                    )
                    .is_err()
                    {
                        failure = Some(format!("Could not answer {}", config.display_name));
                        break 'running;
                    }
                } else if method == "textDocument/publishDiagnostics"
                    && let Some((uri, version, items)) = parse_diagnostics(&message)
                {
                    emit(
                        Event::Diagnostics {
                            language: config.language,
                            uri,
                            version,
                            items,
                        },
                        &events,
                        &wake,
                    );
                }
            } else if let Some(id) = message.get("id").and_then(Value::as_u64) {
                if let Some(mut hover) = pending.hovers.remove(&id) {
                    if message.pointer("/error/code").and_then(Value::as_i64) == Some(-32801)
                        && hover.retries < 2
                    {
                        hover.retries += 1;
                        hover_retries.push((
                            Instant::now() + Duration::from_millis(250 * u64::from(hover.retries)),
                            id,
                            hover,
                        ));
                        continue;
                    }
                    let text = message.get("result").and_then(hover_text);
                    emit(
                        Event::Hover {
                            language: config.language,
                            id,
                            uri: hover.uri,
                            version: hover.version,
                            text,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.definitions.remove(&id) {
                    let targets = parse_locations(&message);
                    emit(
                        Event::Definition {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            targets,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.references.remove(&id) {
                    let locations = parse_locations(&message);
                    emit(
                        Event::References {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            locations,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some((request, outgoing)) = pending.calls_prepare.remove(&id) {
                    let item = message.pointer("/result/0");
                    let name = item
                        .and_then(|item| item.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if let Some(item) = item {
                        let next = calls_request(id, item, outgoing);
                        pending.calls.insert(id, (request, outgoing, name));
                        if write_packet(&mut stdin, &next).is_err() {
                            failure = Some(format!("Could not write to {}", config.display_name));
                            break 'running;
                        }
                    } else {
                        let result = Err(if message.get("error").is_some() {
                            "This language server has no call hierarchy"
                        } else {
                            "Put the cursor on a function name"
                        }
                        .to_owned());
                        emit(
                            Event::Calls {
                                language: config.language,
                                id,
                                uri: request.uri,
                                version: request.version,
                                outgoing,
                                name,
                                result,
                            },
                            &events,
                            &wake,
                        );
                    }
                } else if let Some((request, outgoing, name)) = pending.calls.remove(&id) {
                    let result = match message.pointer("/error/message").and_then(Value::as_str) {
                        Some(error) => Err(error.to_owned()),
                        None => Ok(parse_calls(&message, outgoing)),
                    };
                    emit(
                        Event::Calls {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            outgoing,
                            name,
                            result,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some((uri, version)) = pending.formats.remove(&id) {
                    let edits = parse_text_edits(&message);
                    emit(
                        Event::Format {
                            language: config.language,
                            id,
                            uri,
                            version,
                            edits,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some((uri, version)) = pending.resolves.remove(&id) {
                    emit(
                        Event::CompletionResolved {
                            language: config.language,
                            id,
                            uri,
                            version,
                            edits: message
                                .get("result")
                                .map_or_else(Vec::new, additional_edits),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.completions.remove(&id) {
                    let items = parse_completion(&message);
                    emit(
                        Event::Completion {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            items,
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.inlay_hints.remove(&id) {
                    emit(
                        Event::InlayHints {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            hints: parse_inlay_hints(&message),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.highlights.remove(&id) {
                    emit(
                        Event::Highlights {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            ranges: parse_highlights(&message),
                        },
                        &events,
                        &wake,
                    );
                } else if pending.workspace_symbols.remove(&id) {
                    emit(
                        Event::WorkspaceSymbols {
                            language: config.language,
                            id,
                            result: parse_workspace_symbols(&message),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.signatures.remove(&id) {
                    emit(
                        Event::SignatureHelp {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            help: message.get("result").and_then(parse_signature),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.symbols.remove(&id) {
                    emit(
                        Event::DocumentSymbols {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            result: parse_symbols(&message),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.code_actions.remove(&id) {
                    emit(
                        Event::CodeActions {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            result: parse_code_actions(&message),
                        },
                        &events,
                        &wake,
                    );
                } else if let Some(request) = pending.renames.remove(&id) {
                    emit(
                        Event::Rename {
                            language: config.language,
                            id,
                            uri: request.uri,
                            version: request.version,
                            result: parse_rename(&message),
                        },
                        &events,
                        &wake,
                    );
                }
            }
        }
        let mut index = 0;
        while index < hover_retries.len() {
            if hover_retries[index].0 <= Instant::now() {
                let (_, id, hover) = hover_retries.swap_remove(index);
                let request = hover_request(id, &hover);
                if write_packet(&mut stdin, &request).is_err() {
                    failure = Some(format!(
                        "Could not retry hover with {}",
                        config.display_name
                    ));
                    break 'running;
                }
                pending.hovers.insert(id, hover);
            } else {
                index += 1;
            }
        }
        // Sleep until a command or a server message arrives, or the next
        // hover retry is due.
        let queued = match pending.unsent {
            Some(_) => match commands.try_recv() {
                Ok(input) => Some(input),
                Err(_) => {
                    if send_whole_text(&mut stdin, &mut pending).is_err() {
                        failure = Some(format!("Could not write to {}", config.display_name));
                        break;
                    }
                    None
                }
            },
            None => None,
        };
        let retry = hover_retries.iter().map(|(due, _, _)| *due).min();
        let next = match (queued, retry) {
            (Some(input), _) => Ok(input),
            (None, Some(due)) => {
                commands.recv_timeout(due.saturating_duration_since(Instant::now()))
            }
            (None, None) => commands
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(Input::Command(Command::Shutdown)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                break;
            }
            Ok(Input::Command(command)) if ready => {
                if send_command(&mut stdin, &config, command, &mut pending).is_err() {
                    failure = Some(format!("Could not write to {}", config.display_name));
                    break;
                }
            }
            Ok(Input::Command(command)) => waiting.push_back(command),
            Ok(Input::ServerMessage) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    if ready {
        let _ = write_packet(
            &mut stdin,
            &json!({"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}),
        );
        let _ = write_packet(
            &mut stdin,
            &json!({"jsonrpc":"2.0","method":"exit","params":null}),
        );
    }
    drop(stdin);
    for _ in 0..10 {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let _ = reader.join();
    if let Some(thread) = stderr_reader {
        let _ = thread.join();
    }
    if let Some(error) = failure {
        let stderr_text = stderr.lock().map(|saved| saved.clone()).unwrap_or_default();
        let (message, missing) = stop_message(&config, &error, &stderr_text);
        emit(
            stopped(config.language, &root, message, missing),
            &events,
            &wake,
        );
    }
}

fn configuration_response(message: &Value, config: &ServerConfig) -> Value {
    let Some(items) = message.pointer("/params/items").and_then(Value::as_array) else {
        return Value::Array(Vec::new());
    };
    let responses = items
        .iter()
        .map(|item| {
            item.get("section")
                .and_then(Value::as_str)
                .and_then(|section| config.settings.get(section).cloned())
                .unwrap_or(Value::Null)
        })
        .collect();
    Value::Array(responses)
}

fn send_command(
    stdin: &mut ChildStdin,
    config: &ServerConfig,
    command: Command,
    pending: &mut Pending,
) -> io::Result<()> {
    // What else is asked is about the text as it is now.
    let more = matches!((&command, &pending.unsent),
        (Command::Change { uri, .. }, Some((unsent, _))) if uri == unsent);
    if !more {
        send_whole_text(stdin, pending)?;
    }
    let message = match command {
        Command::Open { uri, text, version } => {
            if let Some(texts) = &mut pending.whole_texts {
                texts.insert(uri.clone(), text.clone());
            }
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":config.language.document_language_id(&uri),"version":version,"text":text}}})
        }
        Command::Change {
            uri,
            version,
            range,
            text,
        } => {
            let whole = pending
                .whole_texts
                .as_mut()
                .and_then(|texts| texts.get_mut(&uri));
            if let Some(whole) = whole {
                change_text(whole, range, &text);
                pending.unsent = Some((uri, version));
                return Ok(());
            }
            json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"range":{"start":{"line":range.start.line,"character":range.start.character},"end":{"line":range.end.line,"character":range.end.character}},"text":text}]}})
        }
        Command::Save { uri } => {
            json!({"jsonrpc":"2.0","method":"textDocument/didSave","params":{"textDocument":{"uri":uri}}})
        }
        Command::Close { uri } => {
            if let Some(texts) = &mut pending.whole_texts {
                texts.remove(&uri);
            }
            json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}})
        }
        Command::Hover {
            id,
            uri,
            version,
            position,
        } => {
            let hover = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = hover_request(id, &hover);
            pending.hovers.insert(id, hover);
            request
        }
        Command::Definition {
            id,
            uri,
            version,
            position,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = definition_request(id, &request_state);
            pending.definitions.insert(id, request_state);
            request
        }
        Command::References {
            id,
            uri,
            version,
            position,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = references_request(id, &request_state);
            pending.references.insert(id, request_state);
            request
        }
        Command::Calls {
            id,
            uri,
            version,
            position,
            outgoing,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = prepare_calls_request(id, &request_state);
            pending.calls_prepare.insert(id, (request_state, outgoing));
            request
        }
        Command::Format { id, uri, version } => {
            let request = format_request(id, &uri);
            pending.formats.insert(id, (uri, version));
            request
        }
        Command::Completion {
            id,
            uri,
            version,
            position,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = completion_request(id, &request_state);
            pending.completions.insert(id, request_state);
            request
        }
        Command::ResolveCompletion {
            id,
            uri,
            version,
            item,
        } => {
            pending.resolves.insert(id, (uri, version));
            json!({"jsonrpc":"2.0","id":id,"method":"completionItem/resolve","params":item})
        }
        Command::Rename {
            id,
            uri,
            version,
            position,
            new_name,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position,
                retries: 0,
            };
            let request = rename_request(id, &request_state, &new_name);
            pending.renames.insert(id, request_state);
            request
        }
        Command::CodeActions {
            id,
            uri,
            version,
            range,
            diagnostics,
            only,
        } => {
            let request_state = PendingHover {
                uri,
                version,
                position: range.start,
                retries: 0,
            };
            let request = code_action_request(id, &request_state, range, &diagnostics, &only);
            pending.code_actions.insert(id, request_state);
            request
        }
        Command::SignatureHelp {
            id,
            uri,
            version,
            position,
        } => {
            let request = json!({"jsonrpc":"2.0","id":id,"method":"textDocument/signatureHelp",
            "params":{
                "textDocument":{"uri":uri},
                "position":{"line":position.line,"character":position.character},
                "context":{"triggerKind":1,"isRetrigger":false}
            }});
            pending.signatures.insert(
                id,
                PendingHover {
                    uri,
                    version,
                    position,
                    retries: 0,
                },
            );
            request
        }
        Command::Highlights {
            id,
            uri,
            version,
            position,
        } => {
            let request = json!({"jsonrpc":"2.0","id":id,"method":"textDocument/documentHighlight",
            "params":{
                "textDocument":{"uri":uri},
                "position":{"line":position.line,"character":position.character}
            }});
            pending.highlights.insert(
                id,
                PendingHover {
                    uri,
                    version,
                    position,
                    retries: 0,
                },
            );
            request
        }
        Command::InlayHints {
            id,
            uri,
            version,
            range,
        } => {
            let at =
                |position: Position| json!({"line":position.line,"character":position.character});
            let request = json!({"jsonrpc":"2.0","id":id,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":at(range.start),"end":at(range.end)}
            }});
            pending.inlay_hints.insert(
                id,
                PendingHover {
                    uri,
                    version,
                    position: range.start,
                    retries: 0,
                },
            );
            request
        }
        Command::WorkspaceSymbols { id, query } => {
            pending.workspace_symbols.insert(id);
            json!({"jsonrpc":"2.0","id":id,"method":"workspace/symbol","params":{"query":query}})
        }
        Command::DocumentSymbols { id, uri, version } => {
            let request = json!({"jsonrpc":"2.0","id":id,"method":"textDocument/documentSymbol",
                "params":{"textDocument":{"uri":uri}}});
            pending.symbols.insert(
                id,
                PendingHover {
                    uri,
                    version,
                    position: Position {
                        line: 0,
                        character: 0,
                    },
                    retries: 0,
                },
            );
            request
        }
        Command::ExecuteCommand { command, arguments } => {
            // Others are the client's own (VS Code's), which only VS Code runs.
            if !pending.server_commands.contains(&command) {
                return Ok(());
            }
            // Far above the editor's request ids.
            let id = (1u64 << 40) + pending.next_command_id;
            pending.next_command_id += 1;
            json!({"jsonrpc":"2.0","id":id,"method":"workspace/executeCommand","params":{
                "command":command,"arguments":arguments
            }})
        }
        Command::FilesChanged { uris } => {
            let changes: Vec<Value> = uris.iter().map(|uri| json!({"uri":uri,"type":2})).collect();
            json!({"jsonrpc":"2.0","method":"workspace/didChangeWatchedFiles","params":{"changes":changes}})
        }
        Command::Shutdown => return Ok(()),
    };
    if std::env::var_os("LIGHTLINE_LSP_TRACE").is_some() {
        eprintln!(
            "{} sending {}",
            config.display_name,
            message
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("response")
        );
    }
    write_packet(stdin, &message)
}

fn is_initialize_response(message: &Value) -> bool {
    message.get("method").is_none() && message.get("id").and_then(Value::as_u64) == Some(1)
}

pub fn file_uri(path: &Path) -> String {
    #[cfg(windows)]
    {
        windows_file_uri(&path.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut uri = "file://".to_owned();
        push_escaped(&mut uri, path.as_os_str().as_bytes());
        uri
    }
}

fn push_escaped(uri: &mut String, path: &[u8]) {
    for &byte in path {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~') {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
}

#[cfg(any(windows, test))]
fn windows_file_uri(raw: &str) -> String {
    let normalized = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(local) = raw.strip_prefix(r"\\?\") {
        local.to_owned()
    } else {
        raw.to_owned()
    };
    let mut slashes = normalized.replace('\\', "/");
    if slashes.as_bytes().get(1) == Some(&b':') {
        let drive = slashes[..1].to_ascii_lowercase();
        slashes.replace_range(..1, &drive);
    }
    let prefix = if slashes.starts_with("//") {
        "file:"
    } else {
        "file:///"
    };
    let mut uri = prefix.to_owned();
    push_escaped(&mut uri, slashes.as_bytes());
    uri
}

/// Compare file URIs even when a server chooses different percent escaping.
pub fn same_file_uri(left: &str, right: &str) -> bool {
    fn decoded(uri: &str) -> Vec<u8> {
        let bytes = uri.as_bytes();
        let mut result = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && let (Some(high), Some(low)) = (bytes.get(index + 1), bytes.get(index + 2))
                && let (Some(high), Some(low)) =
                    ((*high as char).to_digit(16), (*low as char).to_digit(16))
            {
                result.push((high * 16 + low) as u8);
                index += 3;
            } else {
                result.push(bytes[index]);
                index += 1;
            }
        }
        result
    }
    let left = decoded(left);
    let right = decoded(right);
    #[cfg(windows)]
    {
        left.eq_ignore_ascii_case(&right)
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

pub fn utf16_to_byte(line: &str, column: u32) -> usize {
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        if units >= column {
            return byte;
        }
        let next = units + ch.len_utf16() as u32;
        if next > column {
            return byte;
        }
        units = next;
    }
    line.len()
}

fn parse_position(value: &Value) -> Option<Position> {
    Some(Position {
        line: value.get("line")?.as_u64()?.try_into().ok()?,
        character: value.get("character")?.as_u64()?.try_into().ok()?,
    })
}

fn parse_diagnostics(message: &Value) -> Option<(String, Option<i32>, Vec<Diagnostic>)> {
    let params = message.get("params")?;
    let uri = params.get("uri")?.as_str()?.to_owned();
    let version = params
        .get("version")
        .and_then(Value::as_i64)
        .and_then(|v| v.try_into().ok());
    let items = params
        .get("diagnostics")?
        .as_array()?
        .iter()
        .take(300)
        .filter_map(|item| {
            let range = item.get("range")?;
            Some(Diagnostic {
                range: Range {
                    start: parse_position(range.get("start")?)?,
                    end: parse_position(range.get("end")?)?,
                },
                severity: item
                    .get("severity")
                    .and_then(Value::as_u64)
                    .unwrap_or(3)
                    .min(4) as u8,
                message: item.get("message")?.as_str()?.to_owned(),
                raw: item.clone(),
                origin: None,
            })
        })
        .collect();
    Some((uri, version, items))
}

fn hover_text(result: &Value) -> Option<String> {
    let contents = result.get("contents")?;
    let raw = if let Some(text) = contents.as_str() {
        text.to_owned()
    } else if let Some(value) = contents.get("value").and_then(Value::as_str) {
        value.to_owned()
    } else {
        let parts = contents.as_array()?;
        parts
            .iter()
            .filter_map(|part| {
                part.as_str()
                    .or_else(|| part.get("value").and_then(Value::as_str))
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let clean = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("```"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace('`', "");
    let clean: String = clean.chars().take(800).collect();
    (!clean.trim().is_empty()).then_some(clean)
}

fn parse_range(value: &Value) -> Option<Range> {
    Some(Range {
        start: parse_position(value.get("start")?)?,
        end: parse_position(value.get("end")?)?,
    })
}

fn parse_location(value: &Value) -> Option<Location> {
    // A LocationLink carries targetUri/targetSelectionRange instead of uri/range.
    if let Some(uri) = value.get("targetUri").and_then(Value::as_str) {
        let range = value
            .get("targetSelectionRange")
            .and_then(parse_range)
            .or_else(|| value.get("targetRange").and_then(parse_range))?;
        return Some(Location {
            uri: uri.to_owned(),
            range,
        });
    }
    let uri = value.get("uri")?.as_str()?;
    let range = parse_range(value.get("range")?)?;
    Some(Location {
        uri: uri.to_owned(),
        range,
    })
}

// textDocument/definition answers with a single Location, an array of
// Locations, an array of LocationLinks, or null when there is no definition.
fn parse_locations(message: &Value) -> Vec<Location> {
    let result = match message.get("result") {
        Some(Value::Null) | None => return Vec::new(),
        Some(value) => value,
    };
    if let Some(items) = result.as_array() {
        return items.iter().filter_map(parse_location).take(64).collect();
    }
    if result.is_object() {
        return parse_location(result).into_iter().collect();
    }
    Vec::new()
}

// textDocument/formatting answers with an array of TextEdits or null.
fn parse_text_edits(message: &Value) -> Vec<TextEdit> {
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(parse_text_edit)
        .take(20_000)
        .collect()
}

fn parse_text_edit(item: &Value) -> Option<TextEdit> {
    let range = parse_range(item.get("range")?)?;
    let text = item.get("newText")?.as_str()?.to_owned();
    Some(TextEdit { range, text })
}

// textDocument/rename answers with a WorkspaceEdit; null means nothing needs
// to change.
fn parse_rename(message: &Value) -> Result<Vec<FileEdit>, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the language server refused");
        return Err(text.to_owned());
    }
    match message.get("result").filter(|result| !result.is_null()) {
        Some(result) => parse_workspace_edit(result),
        None => Ok(Vec::new()),
    }
}

// A WorkspaceEdit: edits per file under `changes`, or under
// `documentChanges`, which may also create, rename or delete files.
fn parse_workspace_edit(result: &Value) -> Result<Vec<FileEdit>, String> {
    let mut files: Vec<FileEdit> = Vec::new();
    let mut add = |uri: &str, version: Option<i32>, edits: &[Value]| {
        let edits = edits.iter().filter_map(parse_text_edit);
        match files.iter_mut().find(|file| file.uri == uri) {
            Some(file) => file.edits.extend(edits),
            None => files.push(FileEdit {
                uri: uri.to_owned(),
                version,
                edits: edits.collect(),
            }),
        }
    };
    if let Some(changes) = result.get("documentChanges").and_then(Value::as_array) {
        for change in changes {
            if change.get("kind").is_some() {
                return Err(
                    "it would also rename or move files, which LightLine can't do yet".into(),
                );
            }
            if let (Some(uri), Some(edits)) = (
                change.pointer("/textDocument/uri").and_then(Value::as_str),
                change.get("edits").and_then(Value::as_array),
            ) {
                let version = change.pointer("/textDocument/version");
                let version = version
                    .and_then(Value::as_i64)
                    .map(|version| version as i32);
                add(uri, version, edits);
            }
        }
    } else if let Some(changes) = result.get("changes").and_then(Value::as_object) {
        for (uri, edits) in changes {
            if let Some(edits) = edits.as_array() {
                add(uri, None, edits);
            }
        }
    }
    files.retain(|file| !file.edits.is_empty());
    Ok(files)
}

// textDocument/inlayHint answers with hints whose label is a string or a list
// of parts; padding asks for a space on that side. Null gives none; an error
// (rust-analyzer's "content modified" while it loads) gives None, so the
// hints already shown stay.
fn parse_inlay_hints(message: &Value) -> Option<Vec<InlayHint>> {
    if message.get("error").is_some() {
        return None;
    }
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Some(Vec::new());
    };
    let mut hints: Vec<InlayHint> = items
        .iter()
        .filter_map(|item| {
            let position = parse_position(item.get("position")?)?;
            let label = match item.get("label")? {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|part| part.get("value").and_then(Value::as_str))
                    .collect(),
                _ => return None,
            };
            let label = label.replace(['\n', '\r'], " ");
            if label.trim().is_empty() {
                return None;
            }
            let pad = |side: &str| item.get(side).and_then(Value::as_bool).unwrap_or(false);
            let label = format!(
                "{}{label}{}",
                if pad("paddingLeft") { " " } else { "" },
                if pad("paddingRight") { " " } else { "" }
            );
            Some(InlayHint { position, label })
        })
        .take(20_000)
        .collect();
    hints.sort_by_key(|hint| (hint.position.line, hint.position.character));
    Some(hints)
}

// textDocument/documentHighlight answers with ranges (and kinds, unused);
// null means none, an error None.
fn parse_highlights(message: &Value) -> Option<Vec<Range>> {
    if message.get("error").is_some() {
        return None;
    }
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Some(Vec::new());
    };
    let mut ranges: Vec<Range> = items
        .iter()
        .filter_map(|item| parse_range(item.get("range")?))
        .take(5_000)
        .collect();
    ranges.sort_by_key(|range| (range.start.line, range.start.character));
    Some(ranges)
}

// workspace/symbol answers with SymbolInformation or WorkspaceSymbol items;
// a WorkspaceSymbol's location may be just a file.
fn parse_workspace_symbols(message: &Value) -> Result<Vec<WorkspaceSymbol>, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the language server refused");
        return Err(text.to_owned());
    }
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    Ok(items
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_owned();
            let uri = item.pointer("/location/uri")?.as_str()?.to_owned();
            let position = item
                .pointer("/location/range/start")
                .and_then(parse_position)
                .unwrap_or(Position {
                    line: 0,
                    character: 0,
                });
            Some(WorkspaceSymbol {
                symbol: Symbol {
                    name,
                    kind: item
                        .get("kind")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(26) as u8,
                    container: item
                        .get("containerName")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    position,
                },
                uri,
            })
        })
        .take(500)
        .collect())
}

// A SignatureHelp result: the active signature, and where in its label the
// active parameter is (given as text to find, or UTF-16 offsets).
fn parse_signature(result: &Value) -> Option<SignatureHelp> {
    let signatures = result.get("signatures")?.as_array()?;
    let index = result
        .get("activeSignature")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let signature = signatures.get(index).or_else(|| signatures.first())?;
    let label = signature.get("label")?.as_str()?.to_owned();
    let parameter = signature
        .get("activeParameter")
        .or_else(|| result.get("activeParameter"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let active = signature
        .get("parameters")
        .and_then(Value::as_array)
        .and_then(|parameters| parameters.get(parameter))
        .and_then(|parameter| {
            let name = parameter.get("label")?;
            if let Some(text) = name.as_str() {
                // After the opening parenthesis: the function's name may
                // contain the parameter's.
                let from = label.find('(').map_or(0, |open| open + 1);
                let start = from + label.get(from..)?.find(text)?;
                Some((start, start + text.len()))
            } else {
                let offsets = name.as_array()?;
                let start = offsets.first()?.as_u64()? as u32;
                let end = offsets.get(1)?.as_u64()? as u32;
                Some((utf16_to_byte(&label, start), utf16_to_byte(&label, end)))
            }
        })
        .filter(|(start, end)| start < end && *end <= label.len());
    Some(SignatureHelp { label, active })
}

// textDocument/documentSymbol answers with a tree of DocumentSymbols, or a
// flat list of SymbolInformation; either way, a list in file order.
fn parse_symbols(message: &Value) -> Result<Vec<Symbol>, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the language server refused");
        return Err(text.to_owned());
    }
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    fn walk(items: &[Value], container: &str, out: &mut Vec<Symbol>) {
        for item in items {
            if out.len() >= 5000 {
                return;
            }
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let kind = item
                .get("kind")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(26) as u8;
            // DocumentSymbol: selectionRange is the name. SymbolInformation:
            // location.range, and its containerName.
            let position = item
                .pointer("/selectionRange/start")
                .or_else(|| item.pointer("/range/start"))
                .or_else(|| item.pointer("/location/range/start"))
                .and_then(parse_position);
            let Some(position) = position else {
                continue;
            };
            let container = item
                .get("containerName")
                .and_then(Value::as_str)
                .unwrap_or(container);
            out.push(Symbol {
                name: name.to_owned(),
                kind,
                container: container.to_owned(),
                position,
            });
            if let Some(children) = item.get("children").and_then(Value::as_array) {
                walk(children, name, out);
            }
        }
    }
    let mut symbols = Vec::new();
    walk(items, "", &mut symbols);
    symbols.sort_by_key(|symbol| (symbol.position.line, symbol.position.character));
    Ok(symbols)
}

// textDocument/codeAction answers with Commands and CodeActions. Those that
// are disabled, or whose edit LightLine can't make (one that creates or
// moves files), are left out.
fn parse_code_actions(message: &Value) -> Result<Vec<CodeAction>, String> {
    if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the language server refused");
        return Err(text.to_owned());
    }
    let Some(items) = message.get("result").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let command_of = |value: &Value| {
        let name = value.get("command")?.as_str()?.to_owned();
        let arguments = value.get("arguments").cloned().unwrap_or(json!([]));
        Some((name, arguments))
    };
    let actions = items
        .iter()
        .filter_map(|item| {
            let title = item.get("title")?.as_str()?.to_owned();
            // A bare Command: `command` is its name.
            if item.get("command").is_some_and(Value::is_string) {
                return Some(CodeAction {
                    title,
                    kind: String::new(),
                    preferred: false,
                    edit: Vec::new(),
                    command: command_of(item),
                });
            }
            if item.get("disabled").is_some() {
                return None;
            }
            let edit = match item.get("edit") {
                Some(edit) => parse_workspace_edit(edit).ok()?,
                None => Vec::new(),
            };
            let command = item.get("command").and_then(command_of);
            if edit.is_empty() && command.is_none() {
                return None;
            }
            Some(CodeAction {
                title,
                kind: item
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                preferred: item
                    .get("isPreferred")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                edit,
                command,
            })
        })
        .take(100)
        .collect();
    Ok(actions)
}

// textDocument/completion answers with either a bare array of items or a
// { isIncomplete, items } object; each item carries a label plus optional
// kind/detail and an insertText or textEdit.
fn parse_completion(message: &Value) -> Vec<CompletionItem> {
    let result = match message.get("result") {
        Some(Value::Null) | None => return Vec::new(),
        Some(value) => value,
    };
    let Some(items) = result
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| result.as_array())
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let label = item.get("label")?.as_str()?;
            let text_edit = item.get("textEdit").filter(|edit| edit.is_object());
            let insert = text_edit
                .and_then(|edit| edit.get("newText").and_then(Value::as_str))
                .or_else(|| item.get("insertText").and_then(Value::as_str))
                .unwrap_or(label);
            let snippet = item.get("insertTextFormat").and_then(Value::as_u64) == Some(2);
            let insert = if snippet {
                insert.to_owned()
            } else {
                strip_snippet(insert)
            };
            // A textEdit may be a plain {range,newText} or an
            // InsertReplaceEdit with separate insert/replace ranges.
            let edit_range = text_edit.and_then(|edit| {
                edit.get("range")
                    .or_else(|| edit.get("replace"))
                    .or_else(|| edit.get("insert"))
            });
            let (edit_start, edit_end) = edit_range.map_or((None, None), |range| {
                (
                    range.get("start").and_then(parse_position),
                    range.get("end").and_then(parse_position),
                )
            });
            Some(CompletionItem {
                label: label.to_owned(),
                kind: item
                    .get("kind")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(25) as u8,
                detail: item
                    .get("detail")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                insert,
                snippet,
                edit_start,
                edit_end,
                extra_edits: additional_edits(item),
                // Only an item the server marked for resolving (`data`) and
                // that came without other edits can gain some there.
                resolve: (item.get("data").is_some() && item.get("additionalTextEdits").is_none())
                    .then(|| item.clone()),
            })
        })
        .take(300)
        .collect()
}

// A completion item's additionalTextEdits: the import a name from another
// module needs, a qualifying path, and the like.
fn additional_edits(item: &Value) -> Vec<TextEdit> {
    item.get("additionalTextEdits")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |edits| {
            edits.iter().filter_map(parse_text_edit).take(100).collect()
        })
}

/// A snippet expanded to the text to insert, with its tab stops: (number,
/// start, end) as byte offsets into the text, in the order Tab visits them,
/// the final $0 last (at the end when the snippet has none). Each line after
/// the first starts with `indent`, and a tab becomes `tab`. A number used
/// twice keeps its first place; choices give their first option, and
/// variables their default.
pub fn expand_snippet(text: &str, indent: &str, tab: &str) -> (String, Vec<(u32, usize, usize)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut stops: Vec<(u32, usize, usize)> = Vec::new();
    let mut index = 0;
    let mut expander = Expander {
        chars: &chars,
        indent,
        tab,
    };
    expander.expand(&mut index, None, &mut out, &mut stops);
    let mut ordered: Vec<(u32, usize, usize)> = Vec::new();
    for stop in stops {
        if !ordered.iter().any(|kept| kept.0 == stop.0) {
            ordered.push(stop);
        }
    }
    ordered.sort_by_key(|stop| if stop.0 == 0 { u32::MAX } else { stop.0 });
    if ordered.last().is_none_or(|stop| stop.0 != 0) {
        ordered.push((0, out.len(), out.len()));
    }
    (out, ordered)
}

struct Expander<'a> {
    chars: &'a [char],
    indent: &'a str,
    tab: &'a str,
}

impl Expander<'_> {
    fn number(&self, index: &mut usize) -> Option<u32> {
        let start = *index;
        while *index < self.chars.len() && self.chars[*index].is_ascii_digit() {
            *index += 1;
        }
        self.chars[start..*index]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn name(&self, index: &mut usize) -> bool {
        let start = *index;
        while *index < self.chars.len()
            && (self.chars[*index].is_alphanumeric() || self.chars[*index] == '_')
        {
            *index += 1;
        }
        *index > start
    }

    // Expands from `index` up to the `until` character (the `}` closing a
    // placeholder) or the end.
    fn expand(
        &mut self,
        index: &mut usize,
        until: Option<char>,
        out: &mut String,
        stops: &mut Vec<(u32, usize, usize)>,
    ) {
        let chars = self.chars;
        while *index < chars.len() {
            let ch = chars[*index];
            if Some(ch) == until {
                return;
            }
            let next = chars.get(*index + 1).copied();
            match ch {
                '\\' if matches!(next, Some('$' | '}' | '\\')) => {
                    out.extend(next);
                    *index += 2;
                }
                '$' if next.is_some_and(|next| next.is_ascii_digit()) => {
                    *index += 1;
                    if let Some(stop) = self.number(index) {
                        stops.push((stop, out.len(), out.len()));
                    }
                }
                '$' if next == Some('{') => {
                    *index += 2;
                    let start = out.len();
                    if let Some(stop) = self.number(index) {
                        match chars.get(*index) {
                            Some(':') => {
                                *index += 1;
                                self.expand(index, Some('}'), out, stops);
                            }
                            Some('|') => {
                                // A choice: its first option.
                                *index += 1;
                                while *index < chars.len() && !matches!(chars[*index], ',' | '|') {
                                    out.push(chars[*index]);
                                    *index += 1;
                                }
                            }
                            _ => {}
                        }
                        stops.push((stop, start, out.len()));
                    } else if self.name(index) && chars.get(*index) == Some(&':') {
                        // A variable: its default.
                        *index += 1;
                        self.expand(index, Some('}'), out, stops);
                    }
                    // Past the closing brace (and anything unexpected before it).
                    while *index < chars.len() && chars[*index] != '}' {
                        *index += 1;
                    }
                    *index += 1;
                }
                '$' if next.is_some_and(|next| next.is_alphabetic() || next == '_') => {
                    // A variable such as $TM_FILENAME: nothing.
                    *index += 1;
                    self.name(index);
                }
                '\n' => {
                    out.push('\n');
                    out.push_str(self.indent);
                    *index += 1;
                }
                '\t' => {
                    out.push_str(self.tab);
                    *index += 1;
                }
                '\r' => *index += 1,
                _ => {
                    out.push(ch);
                    *index += 1;
                }
            }
        }
    }
}

// Drops snippet placeholders so a plain-text insert never leaves `${...}` or
// `$1` tab stops in the document: keeps the text after a `${n:placeholder}`
// colon, drops a bare `${n}`/`$n` tab stop.
fn strip_snippet(text: &str) -> String {
    if !text.contains('$') {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '$' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        if chars.get(index + 1) == Some(&'{') {
            let mut depth = 1;
            let mut cursor = index + 2;
            let start = cursor;
            while cursor < chars.len() && depth > 0 {
                match chars[cursor] {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth > 0 {
                    cursor += 1;
                }
            }
            let inner: String = chars[start..cursor.min(chars.len())].iter().collect();
            let body = inner.split_once(':').map_or("", |(_, value)| value);
            out.push_str(&strip_snippet(body));
            index = (cursor + 1).min(chars.len());
        } else {
            let mut cursor = index + 1;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            // A lone `$` with no digits is a literal dollar sign.
            if cursor == index + 1 {
                out.push('$');
            }
            index = cursor;
        }
    }
    out
}

/// Reverse of [`file_uri`]: turn a file:// URI back into a native path.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut text = percent_decode(rest.as_bytes());
    // Drop the leading slash on /C:/... Windows paths.
    #[cfg(windows)]
    if text.first() == Some(&b'/') && text.get(2) == Some(&b':') && text[1].is_ascii_alphabetic() {
        text.remove(0);
    }
    #[cfg(windows)]
    {
        let path = String::from_utf8(text).ok()?;
        Some(PathBuf::from(path.replace('/', "\\")))
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt;
        // `file://localhost/...` names this computer.
        let path = text.strip_prefix(b"localhost").unwrap_or(&text);
        path.starts_with(b"/")
            .then(|| std::ffi::OsString::from_vec(path.to_vec()).into())
    }
}

fn percent_decode(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && let (Some(high), Some(low)) = (bytes.get(index + 1), bytes.get(index + 2))
            && let (Some(high), Some(low)) =
                ((*high as char).to_digit(16), (*low as char).to_digit(16))
        {
            result.push((high * 16 + low) as u8);
            index += 3;
        } else {
            result.push(bytes[index]);
            index += 1;
        }
    }
    result
}

fn write_packet(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

fn read_packet(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().ok();
        }
        if line.len() > 8192 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "LSP header too large",
            ));
        }
    }
    let length = length
        .filter(|n| *n <= 16 * 1024 * 1024)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid LSP content length"))?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_server_stderr_becomes_an_install_hint() {
        let config = server_config(Language::Python, None);
        let (message, missing) = stop_message(
            &config,
            "Pyright stopped unexpectedly",
            "'pyright-langserver' is not recognized as an internal or external command,\r\noperable program or batch file.\r\n",
        );
        assert!(missing);
        assert!(message.contains("Node.js"));
        assert!(!message.contains("not recognized"));
        let plain = stop_message(&config, "Pyright stopped unexpectedly", "  ");
        assert_eq!(plain, ("Pyright stopped unexpectedly".into(), false));
        let detailed = stop_message(&config, "Pyright stopped unexpectedly", "boom");
        assert_eq!(detailed.0, "Pyright stopped unexpectedly: boom");
        let rust = server_config(Language::Rust, None);
        let (rust_message, missing) = stop_message(
            &rust,
            "rust-analyzer stopped unexpectedly",
            "'rust-analyzer' is not recognized as an internal or external command",
        );
        assert!(missing);
        assert!(rust_message.contains("rustup component add"));
        let typescript = server_config(Language::TypeScript, None);
        assert!(not_installed(&typescript).contains("typescript@6"));
        for error in [
            "Could not find a valid TypeScript installation. Please ensure that",
            "No other valid TypeScript installation was found. Exiting.",
        ] {
            let error = format!("TypeScript initialization failed: {error}");
            let (message, missing) = stop_message(&typescript, &error, "");
            assert!(missing);
            assert!(message.contains("npm install -g typescript@6"), "{message}");
        }
    }

    #[test]
    fn a_crash_keeps_its_first_lines_and_rustup_without_the_component_is_missing() {
        let go = server_config(Language::Go, None);
        let (message, missing) = stop_message(
            &go,
            "gopls stopped unexpectedly",
            "\nthread 'main' panicked at src/main.rs:1:1:\nboom\nstack backtrace:\n  0: frame\n",
        );
        assert!(!missing);
        assert_eq!(
            message,
            "gopls stopped unexpectedly: thread 'main' panicked at src/main.rs:1:1: boom"
        );
        let long = "x".repeat(500);
        let (message, _) = stop_message(&go, "gopls stopped unexpectedly", &long);
        assert!(message.ends_with('…') && message.chars().count() < 260);
        let rust = server_config(Language::Rust, None);
        let (message, missing) = stop_message(
            &rust,
            "rust-analyzer stopped unexpectedly",
            "error: Unknown binary 'rust-analyzer.exe' in official toolchain 'stable-x86_64-pc-windows-msvc'.",
        );
        assert!(missing);
        assert!(message.contains("this toolchain"));
    }

    #[test]
    fn find_in_path_with_locates_the_first_existing_candidate() {
        let dir = std::env::temp_dir().join(format!("lightline-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("pyright-langserver.cmd");
        std::fs::write(&script, "").unwrap();
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path_var = std::env::join_paths([&dir, &std::env::temp_dir()]).unwrap();
        assert_eq!(
            find_in_path_with(&path_var, &["pyright-langserver.cmd", "pyright-langserver"]),
            Some(script)
        );
        assert_eq!(
            find_in_path_with(&path_var, &["definitely-missing.cmd"]),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn packets_and_unicode_positions_round_trip() {
        let payload = json!({"method":"textDocument/didChange","text":"a🦀é"});
        let mut bytes = Vec::new();
        write_packet(&mut bytes, &payload).unwrap();
        assert_eq!(
            read_packet(&mut BufReader::new(bytes.as_slice())).unwrap(),
            Some(payload)
        );
        assert_eq!(utf16_to_byte("a🦀é", 1), 1);
        assert_eq!(utf16_to_byte("a🦀é", 3), 5);
        assert_eq!(utf16_to_byte("a🦀é", 4), 7);
    }

    #[test]
    fn windows_paths_become_file_uris() {
        assert_eq!(
            windows_file_uri(r"\\?\D:\Code Work\src\main.rs"),
            "file:///d:/Code%20Work/src/main.rs"
        );
        assert_eq!(
            windows_file_uri(r"\\server\share\main.rs"),
            "file://server/share/main.rs"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_become_file_uris_and_come_back() {
        use std::os::unix::ffi::OsStrExt;
        let odd = std::ffi::OsStr::from_bytes(b"/home/me/a \\ b%\xe9.rs");
        for (path, uri) in [
            (Path::new("/home/me/main.rs"), "file:///home/me/main.rs"),
            (Path::new(odd), "file:///home/me/a%20%5C%20b%25%E9.rs"),
        ] {
            assert_eq!(file_uri(path), uri);
            assert_eq!(uri_to_path(uri).as_deref(), Some(path));
        }
        assert_eq!(
            uri_to_path("file://localhost/a%3A.rs").as_deref(),
            Some(Path::new("/a:.rs"))
        );
        assert_eq!(uri_to_path("file://elsewhere/a.rs"), None);
    }

    #[test]
    fn file_uri_comparison_accepts_server_percent_escaping() {
        assert!(same_file_uri(
            "file:///d:/Code%20Work/main.py",
            "file:///d%3A/Code%20Work/main.py"
        ));
    }

    #[test]
    fn diagnostics_keep_range_and_version() {
        let message = json!({"params":{"uri":"file:///D:/x.rs","version":3,"diagnostics":[{"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"severity":1,"message":"problem"}]}});
        let (_, version, diagnostics) = parse_diagnostics(&message).unwrap();
        assert_eq!(version, Some(3));
        assert_eq!(diagnostics[0].range.start.character, 2);
        assert_eq!(diagnostics[0].message, "problem");
    }

    #[test]
    fn server_request_id_one_is_not_an_initialize_response() {
        assert!(!is_initialize_response(
            &json!({"jsonrpc":"2.0","id":1,"method":"workspace/configuration","params":{"items":[]}})
        ));
        assert!(is_initialize_response(
            &json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}})
        ));
    }

    #[test]
    fn a_server_that_takes_whole_texts_gets_them() {
        let answer =
            |sync: Value| json!({"id":1,"result":{"capabilities":{"textDocumentSync":sync}}});
        assert!(wants_whole_text(&answer(json!(1))));
        assert!(wants_whole_text(&answer(
            json!({"openClose":true,"change":1})
        )));
        assert!(!wants_whole_text(&answer(json!(2))));
        assert!(!wants_whole_text(&answer(json!({"change":2}))));
        assert!(!wants_whole_text(
            &json!({"id":1,"result":{"capabilities":{}}})
        ));

        let at = |line, character| Position { line, character };
        let mut text = String::from("a\u{1f980}b\nsecond\n");
        let mut change = |start, end, new: &str| {
            change_text(&mut text, Range { start, end }, new);
            text.clone()
        };
        // The crab is two UTF-16 units.
        assert_eq!(change(at(0, 3), at(0, 4), "c"), "a\u{1f980}c\nsecond\n");
        assert_eq!(change(at(0, 3), at(1, 3), "x\ny"), "a\u{1f980}x\nyond\n");
        assert_eq!(change(at(2, 0), at(2, 0), "end"), "a\u{1f980}x\nyond\nend");
        assert_eq!(change(at(9, 0), at(9, 0), "!"), "a\u{1f980}x\nyond\nend!");
    }

    #[test]
    fn python_interpreter_settings_include_venv_details() {
        let python = if cfg!(windows) {
            r"D:\Projects\demo\.venv\Scripts\python.exe"
        } else {
            "/projects/demo/.venv/bin/python"
        };
        let settings = python_settings(Some(Path::new(python)));
        assert_eq!(
            settings
                .pointer("/python/pythonPath")
                .and_then(Value::as_str),
            Some(python)
        );
        assert_eq!(
            settings.pointer("/python/venv").and_then(Value::as_str),
            Some(".venv")
        );
        assert_eq!(
            settings
                .pointer("/python.analysis/diagnosticMode")
                .and_then(Value::as_str),
            Some("openFilesOnly")
        );
    }

    #[test]
    fn configuration_requests_get_section_values() {
        let config = server_config(Language::Python, None);
        let request =
            json!({"params":{"items":[{"section":"python.analysis"},{"section":"missing"}]}});
        let response = configuration_response(&request, &config);
        assert!(response[0].is_object());
        assert!(response[1].is_null());
    }

    #[test]
    fn definition_results_accept_locations_and_links() {
        let single = json!({"result":{"uri":"file:///a.rs","range":{
            "start":{"line":3,"character":5},"end":{"line":3,"character":8}}}});
        let parsed = parse_locations(&single);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].uri, "file:///a.rs");
        assert_eq!(parsed[0].range.start.line, 3);

        let links = json!({"result":[{
            "targetUri":"file:///b.rs",
            "targetRange":{"start":{"line":1,"character":0},"end":{"line":1,"character":4}},
            "targetSelectionRange":{"start":{"line":1,"character":2},"end":{"line":1,"character":4}}
        }]});
        let parsed = parse_locations(&links);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].uri, "file:///b.rs");
        assert_eq!(parsed[0].range.start.character, 2);

        assert!(parse_locations(&json!({"result":null})).is_empty());
    }

    #[test]
    fn formatting_parses_text_edits() {
        let message = json!({"result":[
            {"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":2}},"newText":"  "},
            {"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":1}},"newText":""}
        ]});
        let edits = parse_text_edits(&message);
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].text, "  ");
        assert_eq!(edits[1].range.end.line, 1);
        assert!(parse_text_edits(&json!({"result":null})).is_empty());
    }

    #[test]
    fn rename_parses_both_workspace_edit_forms() {
        let edit = |line, from, to| json!({"range":{"start":{"line":line,"character":from},"end":{"line":line,"character":to}},"newText":"total"});
        // documentChanges, with one file in two entries.
        let message = json!({"result":{"documentChanges":[
            {"textDocument":{"uri":"file:///a.rs","version":3},"edits":[edit(0, 4, 7)]},
            {"textDocument":{"uri":"file:///b.rs","version":null},"edits":[edit(2, 0, 3), edit(5, 8, 11)]},
            {"textDocument":{"uri":"file:///a.rs","version":3},"edits":[edit(9, 1, 4)]}
        ]}});
        let files = parse_rename(&message).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].uri, "file:///a.rs");
        assert_eq!(files[0].edits.len(), 2);
        assert_eq!(files[1].edits[1].range.start.character, 8);
        assert_eq!(files[1].edits[0].text, "total");

        // changes.
        let message = json!({"result":{"changes":{"file:///c.py":[edit(1, 0, 3)]}}});
        let files = parse_rename(&message).unwrap();
        assert_eq!((files.len(), files[0].uri.as_str()), (1, "file:///c.py"));

        // Nothing to change, a refusal, and a rename that would move files.
        assert!(parse_rename(&json!({"result":null})).unwrap().is_empty());
        let refused = json!({"error":{"code":-32602,"message":"No references found at position"}});
        assert_eq!(
            parse_rename(&refused).unwrap_err(),
            "No references found at position"
        );
        let moves = json!({"result":{"documentChanges":[
            {"textDocument":{"uri":"file:///a.rs","version":1},"edits":[edit(0, 4, 7)]},
            {"kind":"rename","oldUri":"file:///foo.rs","newUri":"file:///bar.rs"}
        ]}});
        assert!(parse_rename(&moves).is_err());
    }

    #[test]
    fn code_actions_parse_edits_commands_and_skip_what_cannot_apply() {
        let edit = json!({"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},
                          "newText":"use std::collections::HashMap;\n"});
        let message = json!({"result":[
            {"title":"Import `HashMap`","kind":"quickfix","isPreferred":true,
             "edit":{"changes":{"file:///a.rs":[edit]}}},
            {"title":"Organize imports","command":"_typescript.organizeImports","arguments":["file:///a.ts"]},
            {"title":"Extract into function","kind":"refactor.extract","disabled":{"reason":"select an expression"},
             "edit":{"changes":{"file:///a.rs":[edit]}}},
            {"title":"Move to new file","kind":"refactor.move",
             "edit":{"documentChanges":[{"kind":"create","uri":"file:///b.rs"}]}},
            {"title":"Nothing to do","kind":"quickfix"},
            {"title":"Fix and run","kind":"quickfix","edit":{"changes":{"file:///a.rs":[edit]}},
             "command":{"title":"run","command":"server.run","arguments":[1]}}
        ]});
        let actions = parse_code_actions(&message).unwrap();
        let titles: Vec<&str> = actions.iter().map(|action| action.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Import `HashMap`", "Organize imports", "Fix and run"]
        );
        assert!(actions[0].preferred);
        assert_eq!(actions[0].kind, "quickfix");
        assert_eq!(
            actions[0].edit[0].edits[0].text,
            "use std::collections::HashMap;\n"
        );
        assert_eq!(
            actions[1].command,
            Some((
                "_typescript.organizeImports".into(),
                json!(["file:///a.ts"])
            ))
        );
        assert!(actions[1].edit.is_empty());
        assert_eq!(actions[2].command.as_ref().unwrap().0, "server.run");
        assert!(
            parse_code_actions(&json!({"result":null}))
                .unwrap()
                .is_empty()
        );
        assert!(parse_code_actions(&json!({"error":{"message":"busy"}})).is_err());
    }

    #[test]
    fn highlights_parse_in_file_order() {
        let range = |line, from, to| json!({"start":{"line":line,"character":from},"end":{"line":line,"character":to}});
        let message = json!({"result":[
            {"range":range(4, 8, 13),"kind":2},
            {"range":range(1, 4, 9),"kind":3},
            {"kind":1}
        ]});
        let found: Vec<(u32, u32)> = parse_highlights(&message)
            .unwrap()
            .iter()
            .map(|range| (range.start.line, range.start.character))
            .collect();
        assert_eq!(found, [(1, 4), (4, 8)]);
        assert_eq!(parse_highlights(&json!({"result":null})), Some(Vec::new()));
        assert_eq!(
            parse_highlights(&json!({"error":{"code":-32801,"message":"content modified"}})),
            None
        );
    }

    #[test]
    fn inlay_hints_parse_labels_padding_and_order() {
        let at = |line, character| json!({"line":line,"character":character});
        let message = json!({"result":[
            {"position":at(3, 9),"label":": i32","kind":1},
            {"position":at(1, 4),"label":[{"value":"left"},{"value":":"}],"kind":2,"paddingRight":true},
            {"position":at(5, 0),"label":"  "},
            {"position":at(6, 1),"label":"// fn main","paddingLeft":true}
        ]});
        let hints = parse_inlay_hints(&message).unwrap();
        let found: Vec<(u32, &str)> = hints
            .iter()
            .map(|hint| (hint.position.line, hint.label.as_str()))
            .collect();
        assert_eq!(found, [(1, "left: "), (3, ": i32"), (6, " // fn main")]);
        assert_eq!(parse_inlay_hints(&json!({"result":null})), Some(Vec::new()));
        assert_eq!(
            parse_inlay_hints(&json!({"error":{"code":-32801,"message":"content modified"}})),
            None
        );
    }

    #[test]
    fn workspace_symbols_parse_with_and_without_ranges() {
        let message = json!({"result":[
            {"name":"Point","kind":23,"containerName":"geometry",
             "location":{"uri":"file:///a.rs","range":{"start":{"line":4,"character":11},"end":{"line":4,"character":16}}}},
            {"name":"helper","kind":12,"location":{"uri":"file:///b.py"}},
            {"kind":12,"location":{"uri":"file:///no-name.rs"}}
        ]});
        let found = parse_workspace_symbols(&message).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].symbol.container, "geometry");
        assert_eq!(found[0].symbol.position.line, 4);
        assert_eq!(found[1].uri, "file:///b.py");
        assert_eq!(found[1].symbol.position.character, 0);
        assert!(
            parse_workspace_symbols(&json!({"result":null}))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rust_analyzer_gets_its_settings_as_its_options() {
        let config = server_config(Language::Rust, None);
        assert_eq!(
            config.settings["rust-analyzer"]["workspace"]["symbol"]["search"]["kind"],
            "all_symbols"
        );
    }

    #[test]
    fn signatures_find_the_active_parameter() {
        let label = "fn add(left: i32, right: i32) -> i32";
        // Offsets, as rust-analyzer sends them.
        let offsets = json!({"signatures":[{"label":label,
            "parameters":[{"label":[7, 16]},{"label":[18, 28]}],"activeParameter":1}]});
        let help = parse_signature(&offsets).unwrap();
        let (start, end) = help.active.unwrap();
        assert_eq!(&help.label[start..end], "right: i32");
        // Text, with the active parameter given for the whole result.
        let text = json!({"activeParameter":0,"signatures":[{"label":"add(add_to, n)",
            "parameters":[{"label":"add_to"},{"label":"n"}]}]});
        let help = parse_signature(&text).unwrap();
        let (start, end) = help.active.unwrap();
        assert_eq!((start, &help.label[start..end]), (4, "add_to"));
        // UTF-16 offsets past non-ASCII text.
        let wide =
            json!({"signatures":[{"label":"größe(a: u8)","parameters":[{"label":[6, 11]}]}]});
        let help = parse_signature(&wide).unwrap();
        let (start, end) = help.active.unwrap();
        assert_eq!(&help.label[start..end], "a: u8");
        // No parameters, and no signatures.
        let none = json!({"signatures":[{"label":"now()","parameters":[]}]});
        assert_eq!(parse_signature(&none).unwrap().active, None);
        assert!(parse_signature(&json!({"signatures":[]})).is_none());
    }

    #[test]
    fn symbols_parse_trees_and_flat_lists_in_file_order() {
        let at = |line, character| json!({"line":line,"character":character});
        let range = |line| json!({"start":at(line, 0),"end":at(line + 3, 1)});
        let tree = json!({"result":[
            {"name":"Point","kind":23,"range":range(0),"selectionRange":{"start":at(0, 11),"end":at(0, 16)},
             "children":[{"name":"x","kind":8,"range":range(1),"selectionRange":{"start":at(1, 4),"end":at(1, 5)}}]},
            {"name":"main","kind":12,"range":range(9),"selectionRange":{"start":at(9, 3),"end":at(9, 7)}},
            {"name":"impl Point","kind":19,"range":range(5),"selectionRange":{"start":at(5, 5),"end":at(5, 10)},
             "children":[{"name":"new","kind":6,"range":range(6),"selectionRange":{"start":at(6, 11),"end":at(6, 14)}}]}
        ]});
        let symbols = parse_symbols(&tree).unwrap();
        let names: Vec<(&str, &str, u32)> = symbols
            .iter()
            .map(|s| (s.name.as_str(), s.container.as_str(), s.position.line))
            .collect();
        assert_eq!(
            names,
            [
                ("Point", "", 0),
                ("x", "Point", 1),
                ("impl Point", "", 5),
                ("new", "impl Point", 6),
                ("main", "", 9)
            ]
        );
        assert_eq!(symbols[0].position.character, 11);
        assert_eq!(symbols[4].kind, 12);

        let flat = json!({"result":[
            {"name":"helper","kind":12,"containerName":"utils",
             "location":{"uri":"file:///a.py","range":{"start":at(4, 4),"end":at(6, 0)}}}
        ]});
        let symbols = parse_symbols(&flat).unwrap();
        assert_eq!(
            (symbols[0].container.as_str(), symbols[0].position.line),
            ("utils", 4)
        );
        assert!(parse_symbols(&json!({"result":null})).unwrap().is_empty());
    }

    #[test]
    fn code_action_requests_send_problems_where_they_are_now() {
        let request = PendingHover {
            uri: "file:///a.rs".into(),
            version: 3,
            position: Position {
                line: 4,
                character: 0,
            },
            retries: 0,
        };
        let at = |line| Range {
            start: Position { line, character: 2 },
            end: Position { line, character: 5 },
        };
        let from_server = Diagnostic {
            range: at(9),
            severity: 1,
            message: "unresolved".into(),
            raw: json!({"range":{"start":{"line":7,"character":2},"end":{"line":7,"character":5}},
                        "message":"unresolved","code":"E0425","data":{"fix":1}}),
            origin: None,
        };
        let from_compiler = Diagnostic {
            raw: Value::Null,
            ..from_server.clone()
        };
        let sent = code_action_request(8, &request, at(9), &[from_server, from_compiler], &[]);
        assert!(sent.pointer("/params/context/only").is_none());
        let only = code_action_request(9, &request, at(9), &[], &["source".into()]);
        assert_eq!(
            only.pointer("/params/context/only").unwrap(),
            &json!(["source"])
        );
        let diagnostics = sent.pointer("/params/context/diagnostics").unwrap();
        assert_eq!(diagnostics.as_array().unwrap().len(), 1);
        assert_eq!(diagnostics[0]["range"]["start"]["line"], 9);
        assert_eq!(diagnostics[0]["code"], "E0425");
        assert_eq!(diagnostics[0]["data"]["fix"], 1);
        assert_eq!(sent.pointer("/params/range/end/character").unwrap(), 5);
    }

    #[test]
    fn snippets_expand_with_their_tab_stops() {
        let (text, stops) = expand_snippet("add(${1:left}, ${2:right})$0", "", "    ");
        assert_eq!(text, "add(left, right)");
        assert_eq!(stops, [(1, 4, 8), (2, 10, 15), (0, 16, 16)]);
        // $0 inside, an empty stop, and no $0: one is added at the end.
        assert_eq!(expand_snippet("push($0)", "", "\t").1, [(0, 5, 5)]);
        assert_eq!(expand_snippet("f($1)", "", "\t").1, [(1, 2, 2), (0, 3, 3)]);
        // Nested placeholders, choices, variables and escapes.
        let (text, stops) = expand_snippet("${1:Vec<${2:T}>} ${3|a,b|} ${TM_X:d} \\$1 \\}", "", "");
        assert_eq!(text, "Vec<T> a d $1 }");
        assert_eq!(stops, [(1, 0, 6), (2, 4, 5), (3, 7, 8), (0, 15, 15)]);
        // New lines take the line's indentation; tabs follow the settings.
        let (text, stops) = expand_snippet("if ${1:x} {\n\t$0\n}", "    ", "    ");
        assert_eq!(text, "if x {\n        \n    }");
        assert_eq!(stops, [(1, 3, 4), (0, 15, 15)]);
        // A number used twice keeps its first place (the other isn't filled).
        assert_eq!(
            expand_snippet("${1:a} $1", "", "").1,
            [(1, 0, 1), (0, 2, 2)]
        );
    }

    #[test]
    fn completion_items_bring_their_imports() {
        // rust-analyzer, Pyright, gopls and clangd send the import with the
        // item; typescript-language-server marks the item for resolving.
        let items = parse_completion(&json!({"result":[
            {"label":"HashMap","insertText":"HashMap","additionalTextEdits":[
                {"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},
                 "newText":"use std::collections::HashMap;\n"}
            ],"data":{"id":1}},
            {"label":"readFile","insertText":"readFile","data":{"entryNames":["readFile"]}},
            {"label":"len","insertText":"len"}
        ]}));
        assert_eq!(items[0].extra_edits.len(), 1);
        assert_eq!(
            items[0].extra_edits[0].text,
            "use std::collections::HashMap;\n"
        );
        // Already has its edits: nothing to ask for.
        assert!(items[0].resolve.is_none());
        assert!(items[1].extra_edits.is_empty());
        assert_eq!(
            items[1].resolve.as_ref().and_then(|item| item.get("label")),
            Some(&json!("readFile"))
        );
        assert!(items[2].extra_edits.is_empty() && items[2].resolve.is_none());
        // completionItem/resolve's answer is the item, with the edits.
        let resolved = json!({
            "label":"readFile",
            "additionalTextEdits":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},
             "newText":"import { readFile } from \"fs\";\n"}]
        });
        assert_eq!(additional_edits(&resolved).len(), 1);
        assert!(additional_edits(&json!(null)).is_empty());
    }

    #[test]
    fn completion_parses_lists_and_snippets() {
        // Bare array form, a snippet insertText, and an object form with a
        // textEdit range are all accepted.
        let array = parse_completion(&json!({"result":[
            {"label":"println","kind":3,"insertText":"println!($1)"},
            {"label":"Vec","kind":7,"detail":"struct Vec","insertText":"Vec"}
        ]}));
        assert_eq!(array.len(), 2);
        assert_eq!(array[0].kind, 3);
        assert_eq!(array[0].insert, "println!()");
        assert_eq!(array[1].detail.as_deref(), Some("struct Vec"));
        assert!(array[1].edit_start.is_none());

        let object = parse_completion(&json!({"result":{"items":[
            {"label":"push","textEdit":{
                "newText":"push($0)",
                "range":{"start":{"line":2,"character":4},"end":{"line":2,"character":7}}
            }}
        ]}}));
        assert_eq!(object.len(), 1);
        assert_eq!(object[0].insert, "push()");
        assert_eq!(object[0].edit_start.unwrap().line, 2);
        assert_eq!(object[0].edit_end.unwrap().character, 7);

        let marked = parse_completion(&json!({"result":[
            {"label":"add","insertText":"add(${1:left}, ${2:right})$0","insertTextFormat":2}
        ]}));
        assert!(marked[0].snippet);
        assert_eq!(marked[0].insert, "add(${1:left}, ${2:right})$0");
        assert!(!array[0].snippet);

        assert!(parse_completion(&json!({"result":null})).is_empty());
        assert_eq!(strip_snippet("${1:foo}bar"), "foobar");
        assert_eq!(strip_snippet("a$1b"), "ab");
        assert_eq!(strip_snippet("cost $x"), "cost $x");
    }

    #[cfg(windows)]
    #[test]
    fn file_uri_round_trips_back_to_a_path() {
        let path = Path::new(r"D:\Projects\demo\src\main.rs");
        let uri = file_uri(path);
        let back = uri_to_path(&uri).unwrap();
        assert_eq!(back, PathBuf::from(r"d:\Projects\demo\src\main.rs"));
    }

    #[test]
    fn server_configs_have_valid_language_ids() {
        let cases = [
            (Language::Rust, "rust-analyzer", "rust", "Rust"),
            (Language::Python, "Pyright", "python", "Python"),
            (Language::C, "clangd", "c", "C/C++"),
            (
                Language::TypeScript,
                "typescript-language-server",
                "typescript",
                "TypeScript/JavaScript",
            ),
            (Language::Go, "gopls", "go", "Go"),
        ];
        for (lang, expected_server, expected_id, expected_name) in cases {
            let config = server_config(lang, None);
            assert_eq!(config.language, lang);
            assert_eq!(config.display_name, expected_server);
            assert_eq!(lang.language_id(), expected_id);
            assert_eq!(lang.name(), expected_name);
        }
    }

    #[test]
    fn extension_languages_keep_their_id_name_and_language_id() {
        let servers = vec!["test-lua-ls".to_string()];
        let language = extension_language("Test Lua", "lua", &servers);
        assert_eq!(language.name(), "Test Lua");
        assert_eq!(language.language_id(), "lua");
        // Registering again (a new listing) gives the same language.
        assert_eq!(extension_language("Test Lua", "lua", &[]), language);
        assert_ne!(extension_language("Test Zig", "zig", &servers), language);
        assert_eq!(
            language.document_language_id(&file_uri(Path::new("init.lua"))),
            "lua"
        );
        let config = server_config(language, None);
        assert!(config.command.is_empty());
        assert!(config.display_name.contains("Test Lua"));
    }

    #[test]
    fn document_language_ids_match_file_extensions() {
        for (language, file, expected) in [
            (Language::C, "main.c", "c"),
            (Language::C, "main.cpp", "cpp"),
            (Language::C, "types.hpp", "cpp"),
            (Language::TypeScript, "main.js", "javascript"),
            (Language::TypeScript, "main.jsx", "javascriptreact"),
            (Language::TypeScript, "main.ts", "typescript"),
            (Language::TypeScript, "main.tsx", "typescriptreact"),
        ] {
            assert_eq!(
                language.document_language_id(&file_uri(&std::env::temp_dir().join(file))),
                expected
            );
        }
    }

    #[test]
    fn calls_jump_to_the_call_or_the_callee() {
        let at =
            |line| json!({"start":{"line":line,"character":0},"end":{"line":line,"character":1}});
        let item = json!({"name":"f","uri":"file:///a.rs","selectionRange":at(3)});
        let incoming = json!({"result":[{"from":item,"fromRanges":[at(9)]}]});
        assert_eq!(parse_calls(&incoming, false)[0].1.range.start.line, 9);
        let outgoing = json!({"result":[{"to":item,"fromRanges":[at(9)]}]});
        assert_eq!(parse_calls(&outgoing, true)[0].1.range.start.line, 3);
    }
}
