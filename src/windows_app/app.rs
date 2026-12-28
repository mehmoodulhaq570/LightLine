use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SideView {
    Files,
    Search,
    Review,
    Debug,
    Extensions,
    Settings,
}

// Output holds run/build results (cargo test, Run Python) in a dedicated
// ManagedRun session; Terminal is the persistent interactive user shell.
// Never conflate the two: run output must not be typed into the user's shell.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TerminalTab {
    Output,
    Terminal,
    Problems,
    DebugConsole,
}

// One interactive shell instance in the bottom Terminal area. Each pane owns
// its own TerminalService, which hosts a single Shell session, so many
// terminals coexist (VS Code style) without reworking the core service's
// fixed Shell + ManagedRun mailbox that the Output session still uses.
pub(super) struct TerminalPane {
    pub(super) title: String,
    pub(super) custom_title: bool,
    pub(super) service: TerminalService,
    pub(super) id: SessionId,
    pub(super) snapshot: Option<Arc<Snapshot>>,
    pub(super) applied_size: Option<TerminalSize>,
    pub(super) shell_kind: ShellKind,
}

// What a generic Zed-registry install turned out to be, resolved on the
// worker thread so poll_workers only has to apply the result.
pub(super) enum ExtensionInstallKind {
    IconTheme,
    // The installed variant to switch to, by name.
    ColorTheme(String),
    // Languages now colored, and the language servers the extension
    // declares.
    Languages {
        names: Vec<String>,
        servers: Vec<String>,
        // Its server isn't on this PC, and LightLine can download it.
        setup: Option<lightline::extensions::tool_download::Release>,
    },
    // A snippet pack: how many snippets, and the languages its files are
    // for (None: every language).
    Snippets {
        count: usize,
        languages: Vec<Option<String>>,
    },
    // A tool such as a spell checker: each server's command, whether it's
    // on PATH, and how many languages it checks.
    Tools(Vec<super::language_tools::InstalledTool>),
}

pub(super) enum WorkerMessage {
    Directory(u64, u64, PathBuf, Result<Vec<ExplorerEntry>, String>),
    // Workspace root, then each file with its lowercase relative path.
    Files(PathBuf, Vec<(PathBuf, String)>),
    Search(PathBuf, String, Arc<AtomicBool>, Vec<SearchHit>),
    // Replace All's files: its request's cancel flag, each file with how
    // many matches it has on disk.
    ReplaceTargets(Arc<AtomicBool>, Vec<(PathBuf, usize)>),
    // A file's blame (blame.rs), for the blame generation it was asked in.
    Blame(u64, PathBuf, Arc<workflow::Blame>),
    // Generation guards the status request: only the newest answer may paint,
    // because refreshes fire on activation, save and every completed action.
    Repo(u64, u64, Result<RepoState, String>),
    Diff(PathBuf, PathBuf, Result<Vec<DiffRow>, String>),
    // History (git_history.rs): root, commit, and what Git said.
    CommitFiles(
        PathBuf,
        String,
        Result<(Vec<workflow::CommitFile>, usize), String>,
    ),
    CommitDetails(PathBuf, String, Result<workflow::CommitDetails, String>),
    CommitDiff(PathBuf, String, PathBuf, Result<Vec<DiffRow>, String>),
    GutterDiff(
        PathBuf,
        PathBuf,
        Option<String>,
        Result<Vec<DiffRow>, String>,
    ),
    // A live gutter recompute: (request generation, file, marks).
    GutterComputed(u64, PathBuf, GutterDiff),
    GitWrite(GitAction, Result<(), String>),
    // The uncommitted changes written to a file for the AI Assistant, and
    // whether to ask for a review of them (claude_code_input.rs).
    AiChanges(Result<PathBuf, String>, bool),
    // A picture chip's thumbnail (ai_attach.rs), or None when it couldn't
    // be read.
    AiThumbnail(PathBuf, Option<super::image_view::SentAsset>),
    // Explorer "Add File...": the workspace generation at request time, the
    // folder, the new file and the copy's outcome.
    FileAdded(u64, PathBuf, PathBuf, Result<(), String>),
    ExtensionInstalled(String, bool),
    // Whether Prettier can be found (the project's, else PATH's), looked up
    // when the Extensions panel first opens.
    PrettierFound(bool),
    // The full Zed registry id/version list, for the Extensions panel search.
    ZedRegistryList(Result<Vec<(String, String)>, String>),
    // LightLine's own extension list, as fetched from the repository.
    ExtensionList(Result<Vec<lightline::extensions::lightline_list::Entry>, String>),
    // The installed extensions found on disk, with their icons.
    ExtensionsScanned(Vec<ScannedExtension>),
    // id, and the outcome. An extension that's neither an icon theme nor a
    // color theme (needs WASM execution LightLine doesn't have) is
    // uninstalled again before this fires and reported as Err(reason)
    // instead of a silent partial success.
    ZedExtensionInstalled(String, Result<ExtensionInstallKind, String>),
    DebugBuild(Result<PathBuf, String>),
    CDiagnostics(PathBuf, Vec<LspDiagnostic>),
    // `serial` is the document's change_serial() at request time, so a stale
    // result from a buffer the user kept editing is discarded instead of
    // clobbering newer text. `then_save` marks format-on-save.
    Formatted {
        path: PathBuf,
        formatter: &'static str,
        serial: u64,
        result: Result<String, String>,
        then_save: bool,
    },
    GhostSuggestion {
        tab: usize,
        pos: Pos,
        serial: u64,
        text: Result<String, String>,
    },
    // A background save (background_save.rs) has finished, by its id; the
    // result is collected from its thread.
    Saved(u64),
    // The installed snippets for a language (snippet_packs.rs), by its key.
    Snippets(String, Vec<lightline::extensions::snippets::Snippet>),
    // The installed tool extensions have been listed (language_tools.rs).
    ToolsListed,
    // A checker's program was downloaded, by server name (language_tools.rs).
    ToolDownloaded(String, Result<PathBuf, String>),
    // Help → Check for Updates: GitHub's latest release (updates.rs).
    UpdateChecked(Result<lightline::updates::Release, String>),
    /// The new setup, downloaded and checked: its path, and the version.
    UpdateDownloaded(Result<(std::path::PathBuf, String), String>),
    // A language's server was downloaded (server_setup.rs).
    ServerDownloaded {
        server: String,
        command: String,
        language: String,
        result: Result<PathBuf, String>,
    },
}

// A document's text as of its (id, change_serial); see Tab::recovery_text.
pub(super) type RecoveryCache = ((u64, u64), workflow::RecoveryText);

// Posted when a background job has sent its result (see `WorkerSender`).
pub(super) const WORKER_EVENT_MESSAGE: u32 = WM_APP + 11;
// Posted when the file watcher has events waiting (see poll_watcher).
pub(super) const WATCHER_EVENT_MESSAGE: u32 = WM_APP + 12;

// The background jobs' side of the worker channel: sending a result also
// wakes the window to apply it, so nothing has to check on a timer.
#[derive(Clone)]
pub(super) struct WorkerSender {
    tx: Sender<WorkerMessage>,
    waker: Waker,
}

impl WorkerSender {
    // Fails only once the window is gone, when the result has nowhere to go.
    pub(super) fn send(&self, message: WorkerMessage) {
        if self.tx.send(message).is_ok() {
            self.waker.wake(WORKER_EVENT_MESSAGE);
        }
    }
}

// A pending source-control write. Each one runs on the shared worker channel
// and re-reads the repository when it finishes, so the panel never drifts
// ahead of what Git actually did.
#[derive(Clone, Debug)]
pub(super) struct GhostText {
    pub(super) tab: usize,
    pub(super) pos: Pos,
    pub(super) text: String,
}

/// The servers an installed extension declares, read from its files.
fn extension_servers_of(registry_id: &str) -> Vec<String> {
    lightline::workflow::extensions_dir()
        .map(|dir| dir.join(registry_id))
        .as_deref()
        .and_then(super::server_setup::extension_servers)
        .map(|(_, servers, _)| servers)
        .unwrap_or_default()
}

/// File changed on disk: Overwrite (or Save Again for a deleted file) and
/// Reload.
const OVERWRITE: isize = dialog::DLG_YES;
const RELOAD: isize = dialog::DLG_NO;

/// What closes once every unsaved tab is answered (`can_close_window`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    Window,
    Workspace,
}

#[derive(Clone, Debug)]
pub(super) enum GitAction {
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    Discard {
        paths: Vec<PathBuf>,
        untracked: Vec<PathBuf>,
    },
    Commit,
    Stash,
    /// The stash's commit.
    StashPop(String),
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct EditorView {
    pub(super) cursor: Pos,
    pub(super) selection_anchor: Option<Pos>,
    pub(super) first_line: usize,
    // With word wrap, which of first_line's screen rows is at the top.
    pub(super) first_row: usize,
    // Without word wrap, how many pixels the text is scrolled to the left
    // (hscroll.rs). Ignored while the tab wraps.
    pub(super) scroll_x: i32,
    // Multiple cursors: the carets besides `cursor`, in no order. Empty
    // almost always; see multi_cursor.rs.
    pub(super) extra: Vec<Caret>,
}

/// A caret of several (multiple cursors), and where its selection began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) cursor: Pos,
    pub(super) anchor: Option<Pos>,
}

pub(super) fn remap_position(pos: Pos, start: Pos, end: Pos, inserted_end: Pos) -> Pos {
    if pos < start {
        pos
    } else if pos <= end {
        inserted_end
    } else if pos.line == end.line {
        Pos {
            line: inserted_end.line,
            byte: inserted_end.byte + pos.byte - end.byte,
        }
    } else {
        Pos {
            line: pos
                .line
                .saturating_add(inserted_end.line.saturating_sub(end.line))
                .saturating_sub(end.line.saturating_sub(inserted_end.line)),
            byte: pos.byte,
        }
    }
}

fn tab_index_after_close(current: usize, closed: usize, remaining: usize) -> usize {
    if remaining == 0 || current == closed {
        closed.min(remaining.saturating_sub(1))
    } else if current > closed {
        current - 1
    } else {
        current
    }
}

// The single edit Replace All makes: the span from the first match to the end
// of the last, rebuilt with every match replaced, plus the match count. All
// matches are found before anything changes, so a replacement that contains
// the query (`foo` -> `self.foo`) can never be matched again.
pub(super) fn replace_all_edit(
    doc: &Document,
    matcher: &Matcher,
    replacement: &str,
) -> Option<(Pos, Pos, String, usize)> {
    let matches = doc.find_matches(matcher);
    let (first, last) = (matches.first()?.0, matches.last()?.1);
    let mut text = String::new();
    let mut from = first;
    for &(start, end) in &matches {
        text.push_str(&doc.text_range(from, start));
        // In regex mode `$1` and the like come from this match.
        text.push_str(&matcher.replacement(
            doc.line(start.line),
            start.byte,
            end.byte,
            replacement,
        ));
        from = end;
    }
    Some((first, last, text, matches.len()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FileAction {
    Run,
    PreviewMarkdown,
}

impl FileAction {
    pub(super) fn hint(self) -> &'static str {
        match self {
            FileAction::Run => "Run File (Ctrl+Shift+R)",
            FileAction::PreviewMarkdown => "Open Preview to the Side",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ExtensionsFilter {
    All,
    Themes,
    Snippets,
    Languages,
    Checkers,
}

impl ExtensionsFilter {
    // The Marketplace filter pills: label and unscaled width, shared by the
    // painter and the click handler so the two can't drift apart.
    pub(super) const PILLS: [(ExtensionsFilter, &'static str, i32); 5] = [
        (ExtensionsFilter::All, "All", 36),
        (ExtensionsFilter::Themes, "Themes", 60),
        (ExtensionsFilter::Snippets, "Snippets", 68),
        (ExtensionsFilter::Languages, "Languages", 78),
        (ExtensionsFilter::Checkers, "Checkers", 73),
    ];
}

// What LightLine knows an extension to be. Only the curated entries are
// known up front; a registry entry's kind is found out when it's installed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ExtensionCategory {
    Formatter,
    IconTheme,
    ColorTheme,
    Language,
    Snippets,
    Tool,
    Unknown,
}

impl ExtensionCategory {
    pub(super) fn label(self) -> &'static str {
        match self {
            ExtensionCategory::Formatter => "Formatter",
            ExtensionCategory::IconTheme => "Icon theme",
            ExtensionCategory::ColorTheme => "Color theme",
            ExtensionCategory::Language => "Language",
            ExtensionCategory::Snippets => "Snippets",
            ExtensionCategory::Tool => "Checker",
            ExtensionCategory::Unknown => "Zed extension",
        }
    }
}

/// How an install of an extension LightLine can't use fails; trying it
/// again won't help, so its row doesn't offer Retry.
pub(super) const UNSUPPORTED: &str = "isn't supported yet";

// Owned strings: entries come from LightLine's extension list and the live
// Zed registry at runtime.
#[derive(Clone, Debug, Default)]
pub(super) struct Extension {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) publisher: String,
    // The version an install gets: the list's for an extension it pins,
    // else the Zed registry's.
    pub(super) version: String,
    // The version on this PC, from its extension.toml (the scan); empty
    // when it isn't installed.
    pub(super) installed_version: String,
    pub(super) description: String,
    pub(super) installed: bool,
    // Installing, or updating when `installed` too.
    pub(super) installing: bool,
    // What an installed registry extension turned out to be, and the icon
    // made from its files (extensions_panel.rs scans them); None until then.
    pub(super) kind: Option<ExtensionCategory>,
    pub(super) icon: Option<ExtensionIcon>,
    // Its place in LightLine's extension list (registry/extensions.toml),
    // or None for an extension that isn't on it.
    pub(super) listed: Option<usize>,
    // Shown under RECOMMENDED.
    pub(super) recommended: bool,
    // The repository, commit and (for one of several in a repository) the
    // folder the list pins, for an extension that isn't in the Zed
    // registry; None installs the Zed registry's pin.
    pub(super) repository: Option<(String, String, Option<String>)>,
    // An installed language or checker whose server isn't on this PC and
    // that LightLine can download: (server, command). Its row offers Set
    // up (server_setup.rs).
    pub(super) missing_server: Option<(String, String)>,
    // Why its last install, update, removal or server setup failed, shown
    // on its row until the next try.
    pub(super) failed: Option<String>,
}

/// Update All while it runs: the updates start together and the installer
/// takes them one at a time.
#[derive(Debug, Default)]
pub(super) struct ExtensionUpdateBatch {
    /// The ids not finished yet.
    pub(super) pending: Vec<String>,
    pub(super) total: usize,
    /// The name of each one that failed, and why.
    pub(super) failed: Vec<(String, String)>,
}

/// An installed extension's icon, made from its own files: Zed extensions
/// have no icon of their own. Anything without one gets a monogram.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum ExtensionIcon {
    /// A color theme: its editor background, its edge, and three syntax
    /// colors drawn as short lines of "code".
    Swatch {
        background: u32,
        edge: u32,
        lines: [u32; 3],
    },
    /// An icon theme: its own folder icon (an SVG file).
    Svg(PathBuf),
    /// A language: the file icon for this suffix, e.g. "lua".
    Language(String),
}

/// An installed extension as the scan found it (extensions_panel.rs).
#[derive(Clone, Debug)]
pub(super) struct ScannedExtension {
    /// Its folder under the extensions directory, e.g. "catppuccin".
    pub(super) id: String,
    pub(super) name: String,
    pub(super) version: String,
    pub(super) description: Option<String>,
    pub(super) kind: ExtensionCategory,
    pub(super) icon: Option<ExtensionIcon>,
    /// The server it's missing that LightLine can download.
    pub(super) missing_server: Option<(String, String)>,
}

impl Extension {
    pub(super) fn category(&self) -> ExtensionCategory {
        match self.id.as_str() {
            "prettier" => ExtensionCategory::Formatter,
            _ => self.kind.unwrap_or(ExtensionCategory::Unknown),
        }
    }

    /// Installed, and the list or the Zed registry pins a newer version
    /// than the one on this PC. A new commit without a new version isn't
    /// an update.
    pub(super) fn has_update(&self) -> bool {
        self.installed
            && self.id != "prettier"
            && !self.version.is_empty()
            && !self.installed_version.is_empty()
            && lightline::extensions::lightline_list::newer(&self.version, &self.installed_version)
    }

    /// What its row shows as the version: the one on this PC once it's
    /// installed, else the one an install would get.
    pub(super) fn shown_version(&self) -> &str {
        if self.installed && !self.installed_version.is_empty() {
            &self.installed_version
        } else {
            &self.version
        }
    }
}

pub(super) struct Tab {
    pub(super) document: Document,
    // The .editorconfig rules for the file at this path (editor_config.rs),
    // read when first needed; None until then or after a change.
    pub(super) editorconfig:
        RefCell<Option<(PathBuf, std::rc::Rc<lightline::editorconfig::Rules>)>>,
    // The lines with a TODO marker, for the scrollbar (todo_highlight.rs).
    pub(super) todo_lines: RefCell<Option<super::todo_highlight::TodoLines>>,
    pub(super) views: [EditorView; 2],
    pub(super) syntax: Option<Syntax>,
    pub(super) diagnostics: Vec<LspDiagnostic>,
    // Inlay hints shown in the text (inlay.rs), by position, and the LSP
    // version they were asked for.
    pub(super) inlay_hints: Vec<InlayHintAt>,
    pub(super) inlay_version: Option<i32>,
    pub(super) lsp_version: i32,
    pub(super) lsp_serial: u64,
    pub(super) lsp_opened: bool,
    pub(super) lsp_language: Option<LspLanguage>,
    // The project root of the server the file was opened with.
    pub(super) lsp_root: Option<PathBuf>,
    // Tools such as spell checkers the file is open in (language_tools.rs),
    // by server and root. They all get the same edits, so they share one
    // version and the change serial they've seen.
    pub(super) tools: Vec<(LspLanguage, PathBuf)>,
    pub(super) tools_version: i32,
    pub(super) tools_serial: u64,
    // Some for a read-only raster image preview; `document` is then an empty,
    // unsaved placeholder that must never actually be written to disk.
    pub(super) image: Option<image_view::ImageAsset>,
    // True for a read-only hex-dump preview of a non-UTF-8, non-image file;
    // `document` holds the generated dump text as its only "content", which
    // must never be written back over the real file.
    pub(super) binary_preview: bool,
    // True for the empty document LightLine keeps open when no file is (the
    // editor always needs one tab). It gets no tab or breadcrumb, and the
    // pane shows how to open a file instead; Ctrl+N makes it a real file.
    pub(super) placeholder: bool,
    // Some for a rendered, read-only preview of a Markdown file; `document`
    // is then an empty placeholder with no path.
    pub(super) markdown: Option<MarkdownPreview>,
    // Word wrap chosen for this tab with Alt+Z; None follows the setting.
    pub(super) word_wrap: Option<bool>,
    // The language Run treats the file as, chosen in the language picker;
    // None follows the file's name, or a choice remembered for the file
    // (run_language.rs).
    pub(super) run_language: Option<super::run_language::RunLanguage>,
    // An installed extension language chosen for this file in the language
    // picker: it colors and edits the file whatever its name says.
    pub(super) extension_choice: Option<Arc<lightline::extensions::language::ExtensionLanguage>>,
    // True for a tab restored from the last session whose file hasn't been
    // read yet: it's read the first time the tab is shown (show_active_tab).
    // `document` is then an empty placeholder with the file's path and must
    // never be edited or saved over the real file; `views` holds the saved
    // cursor and scroll positions.
    pub(super) unloaded: bool,
    // Bracket depth at each line's start (bracket_colors.rs).
    pub(super) bracket_depths: RefCell<super::bracket_colors::BracketDepths>,
    // The last session snapshot of `document`'s text, by (id, change_serial).
    pub(super) recovery_cache: RefCell<Option<RecoveryCache>>,
}

#[derive(Clone)]
pub(super) struct ExplorerEntry {
    pub(super) path: PathBuf,
    pub(super) is_dir: bool,
}

// Borrowed from the directory cache: rows are rebuilt on every paint, and a
// large expanded tree must not mean cloning thousands of paths each time.
pub(super) struct ExplorerRow<'a> {
    pub(super) entry: &'a ExplorerEntry,
    pub(super) depth: usize,
    pub(super) expanded: bool,
}

// Shared by the Run language detection (run_language.rs) and the on-save syntax check
// (panels::check_c_syntax_on_save), which only has a bare path, not a Document.
pub(super) fn is_c_family_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "c" | "cc" | "cpp" | "cxx"
            )
        })
}

// LightLine's internal extension id for Material Icon Theme predates this
// session's registry work and is used throughout the UI (has_extension
// checks, keybinding hints, ...); the real Zed registry entry is named
// "material-icon-theme". Every other id (found via registry search) is
// already the real registry id, so this is the identity function for them.
/// Gives LightLine's window the keyboard, but only while it's the active
/// window. SetFocus on an inactive window activates it, so a program starting
/// in Output or a panel opening would otherwise pull the user away from the
/// app they're in (and a hidden test window would take their typing).
pub(super) fn take_keyboard(hwnd: Win) {
    unsafe {
        if GetForegroundWindow() == hwnd.0 {
            SetFocus(hwnd.0);
        }
    }
}

pub(super) fn is_cpp_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "cc" | "cpp" | "cxx"))
}

pub(super) fn is_c_family_or_header_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "c" | "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" | "ino"
            )
        })
}

impl Tab {
    pub(super) fn new(document: Document) -> Self {
        let syntax = if Self::is_rust(&document) {
            Some(Syntax::new_rust())
        } else if Self::is_python(&document) {
            Some(Syntax::new_python())
        } else if Self::is_markdown(&document) {
            Some(Syntax::new_markdown())
        } else if Self::is_c_family_or_header(&document) {
            Some(Syntax::new_c())
        } else if Self::is_javascript(&document) {
            Some(Syntax::new_javascript())
        } else if Self::is_tsx(&document) {
            Some(Syntax::new_tsx())
        } else if Self::is_typescript(&document) {
            Some(Syntax::new_typescript())
        } else if Self::is_json(&document) {
            Some(Syntax::new_json())
        } else {
            Self::extension_language(&document).map(Syntax::new_extension)
        };
        Self {
            document,
            views: [EditorView::default(), EditorView::default()],
            syntax,
            diagnostics: Vec::new(),
            inlay_hints: Vec::new(),
            inlay_version: None,
            lsp_version: 1,
            lsp_serial: 0,
            lsp_opened: false,
            lsp_language: None,
            lsp_root: None,
            tools: Vec::new(),
            tools_version: 1,
            tools_serial: 0,
            image: None,
            binary_preview: false,
            placeholder: false,
            markdown: None,
            word_wrap: None,
            run_language: None,
            extension_choice: None,
            unloaded: false,
            bracket_depths: RefCell::default(),
            recovery_cache: RefCell::new(None),
            editorconfig: RefCell::default(),
            todo_lines: RefCell::default(),
        }
    }

    // The document's text for a session snapshot. Copying a large buffer
    // takes tens of milliseconds, so it's done once per change, not once per
    // snapshot: those also follow caret moves and other tabs' edits.
    pub(super) fn recovery_text(&self) -> workflow::RecoveryText {
        let key = (self.document.id(), self.document.change_serial());
        let mut cache = self.recovery_cache.borrow_mut();
        match &*cache {
            Some((cached, text)) if *cached == key => text.clone(),
            _ => {
                let text = workflow::RecoveryText::from(self.document.text());
                *cache = Some((key, text.clone()));
                text
            }
        }
    }

    // Whether a session snapshot keeps this tab's text: it has unsaved
    // changes, or no file. Previews and the empty stand-in don't.
    pub(super) fn keeps_recovery_text(&self) -> bool {
        !self.read_only()
            && !self.unloaded
            && (self.document.is_dirty() || self.document.path.is_none())
    }

    // A document too large to copy at once for a snapshot: its text is
    // copied a slice at a time first (session.rs).
    pub(super) fn large_for_recovery(&self) -> bool {
        self.document.line_count() > super::session::RECOVERY_COPY_LINES
    }

    // The change_serial of the text a queued snapshot would keep: a large
    // document's last copy, even if it's older (the recovery timer copies it
    // again, in slices), else the text now.
    pub(super) fn snapshot_serial(&self) -> u64 {
        if self.large_for_recovery()
            && let Some(((id, serial), _)) = &*self.recovery_cache.borrow()
            && *id == self.document.id()
        {
            return *serial;
        }
        self.document.change_serial()
    }

    // Whether the recovery timer should copy this tab's text in slices: a
    // large document that changed since its last copy, or was never copied.
    pub(super) fn needs_recovery_copy(&self) -> bool {
        self.keeps_recovery_text()
            && self.large_for_recovery()
            && !matches!(&*self.recovery_cache.borrow(), Some((key, _))
                if *key == (self.document.id(), self.document.change_serial()))
    }

    // The text a queued snapshot keeps (see `snapshot_serial`).
    pub(super) fn snapshot_text(&self) -> workflow::RecoveryText {
        if self.large_for_recovery()
            && let Some(((id, _), text)) = &*self.recovery_cache.borrow()
            && *id == self.document.id()
        {
            return text.clone();
        }
        self.recovery_text()
    }

    // A tab from the last session, read when first shown (see `unloaded`).
    pub(super) fn unloaded(path: PathBuf, views: [EditorView; 2]) -> Self {
        let mut document = Document::new();
        document.path = Some(path);
        let mut tab = Self::new(document);
        tab.views = views;
        tab.unloaded = true;
        tab
    }

    pub(super) fn new_markdown_preview(source: PathBuf) -> Self {
        let mut tab = Self::new(Document::new());
        tab.markdown = Some(MarkdownPreview::new(source));
        tab
    }

    // The file this tab shows: its own path, or the Markdown file it previews.
    pub(super) fn display_path(&self) -> Option<&Path> {
        self.document.path.as_deref().or_else(|| {
            self.markdown
                .as_ref()
                .map(|preview| preview.source.as_path())
        })
    }

    // The empty stand-in document shown as "no file open" (see `placeholder`).
    pub(super) fn placeholder() -> Self {
        let mut tab = Self::new(Document::new());
        tab.placeholder = true;
        tab
    }

    // Still the untouched stand-in: nothing typed (edits to it are refused)
    // and never saved to a path.
    pub(super) fn is_placeholder(&self) -> bool {
        self.placeholder && self.document.path.is_none() && !self.document.is_dirty()
    }

    fn new_image(path: PathBuf, image: image_view::ImageAsset) -> Self {
        let mut document = Document::new();
        document.path = Some(path);
        let mut tab = Self::new(document);
        tab.image = Some(image);
        tab
    }

    // A read-only hex dump of a file that is neither valid UTF-8 text nor a
    // decodable image. `document` holds the generated dump text, which must
    // never be edited or written back over the real bytes on disk. `bytes`
    // is the start of the file, which is `total` bytes long.
    fn new_binary_preview(path: PathBuf, bytes: &[u8], total: u64) -> Self {
        let mut document = Document::new();
        document.path = Some(path);
        document.seed(&binary_view::hex_dump(bytes, total));
        Self {
            document,
            views: [EditorView::default(), EditorView::default()],
            syntax: None,
            diagnostics: Vec::new(),
            inlay_hints: Vec::new(),
            inlay_version: None,
            lsp_version: 1,
            lsp_serial: 0,
            lsp_opened: false,
            lsp_language: None,
            lsp_root: None,
            tools: Vec::new(),
            tools_version: 1,
            tools_serial: 0,
            image: None,
            binary_preview: true,
            placeholder: false,
            markdown: None,
            word_wrap: None,
            run_language: None,
            extension_choice: None,
            unloaded: false,
            bracket_depths: RefCell::default(),
            recovery_cache: RefCell::new(None),
            editorconfig: RefCell::default(),
            todo_lines: RefCell::default(),
        }
    }

    // True for a generated preview (image or hex dump) whose content is not
    // real document text and must be treated as read-only everywhere else,
    // and for a tab whose file hasn't been read yet.
    pub(super) fn read_only(&self) -> bool {
        self.image.is_some() || self.binary_preview || self.markdown.is_some() || self.unloaded
    }

    pub(super) fn is_rust(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
    }

    pub(super) fn is_markdown(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .is_some_and(lightline::markdown::is_markdown_path)
    }

    pub(super) fn is_python(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("py"))
    }

    pub(super) fn is_c_family_or_header(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .is_some_and(is_c_family_or_header_path)
    }

    pub(super) fn is_javascript(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "js" | "jsx" | "mjs" | "cjs"
                )
            })
    }

    fn is_tsx(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tsx"))
    }

    pub(super) fn is_typescript(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "ts" | "tsx" | "mts" | "cts"
                )
            })
    }

    // A language from an installed extension, for a file no built-in
    // language claims. The installed languages are listed the first time.
    fn extension_language(
        document: &Document,
    ) -> Option<std::sync::Arc<lightline::extensions::language::ExtensionLanguage>> {
        document
            .path
            .as_deref()
            .and_then(lightline::extensions::language::for_path)
    }

    pub(super) fn is_json(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "json" | "jsonc"))
    }

    pub(super) fn is_go(document: &Document) -> bool {
        document
            .path
            .as_deref()
            .and_then(Path::extension)
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("go"))
    }

    /// The language server this tab's file is for: an extension language's
    /// (when it is colored as one and has a server to try), else the one its
    /// name says.
    pub(super) fn lsp_language(&self) -> Option<LspLanguage> {
        match self.syntax.as_ref().and_then(Syntax::extension) {
            Some(language) => language.lsp_language(),
            None => Self::builtin_lsp_language(&self.document),
        }
    }

    /// The comment, bracket and indentation rules of the extension language
    /// this tab is colored as; None for LightLine's own languages.
    pub(super) fn editing_rules(&self) -> Option<&lightline::extensions::editing::EditingRules> {
        self.syntax
            .as_ref()
            .and_then(Syntax::extension)
            .map(|language| &language.editing)
    }

    pub(super) fn builtin_lsp_language(document: &Document) -> Option<LspLanguage> {
        if Self::is_rust(document) {
            Some(LspLanguage::Rust)
        } else if Self::is_python(document) {
            Some(LspLanguage::Python)
        } else if Self::is_c_family_or_header(document) {
            Some(LspLanguage::C)
        } else if Self::is_typescript(document) || Self::is_javascript(document) {
            Some(LspLanguage::TypeScript)
        } else if Self::is_go(document) {
            Some(LspLanguage::Go)
        } else {
            None
        }
    }

    pub(super) fn update_syntax_language(&mut self) {
        if let Some(language) = self.extension_choice.clone() {
            self.use_extension_syntax(language);
        } else if Self::is_rust(&self.document) {
            if !matches!(self.syntax, Some(Syntax::Rust(_))) {
                self.syntax = Some(Syntax::new_rust());
            }
        } else if Self::is_python(&self.document) {
            if !matches!(self.syntax, Some(Syntax::Python(_))) {
                self.syntax = Some(Syntax::new_python());
            }
        } else if Self::is_markdown(&self.document) {
            if !matches!(self.syntax, Some(Syntax::Markdown(_))) {
                self.syntax = Some(Syntax::new_markdown());
            }
        } else if Self::is_c_family_or_header(&self.document) {
            if !matches!(self.syntax, Some(Syntax::C(_))) {
                self.syntax = Some(Syntax::new_c());
            }
        } else if Self::is_javascript(&self.document) {
            if !matches!(self.syntax, Some(Syntax::JavaScript(_))) {
                self.syntax = Some(Syntax::new_javascript());
            }
        } else if Self::is_tsx(&self.document) {
            if !matches!(self.syntax, Some(Syntax::Tsx(_))) {
                self.syntax = Some(Syntax::new_tsx());
            }
        } else if Self::is_typescript(&self.document) {
            if !matches!(self.syntax, Some(Syntax::TypeScript(_))) {
                self.syntax = Some(Syntax::new_typescript());
            }
        } else if Self::is_json(&self.document) {
            if !matches!(self.syntax, Some(Syntax::Json(_))) {
                self.syntax = Some(Syntax::new_json());
            }
        } else if let Some(language) = Self::extension_language(&self.document) {
            self.use_extension_syntax(language);
        } else {
            self.syntax = None;
        }
    }

    fn use_extension_syntax(
        &mut self,
        language: Arc<lightline::extensions::language::ExtensionLanguage>,
    ) {
        // The same listing's language: nothing to do. A new listing (after
        // an install or removal) may have changed its rules.
        let current = self.syntax.as_ref().and_then(Syntax::extension);
        if !current.is_some_and(|current| Arc::ptr_eq(current, &language)) {
            self.syntax = Some(Syntax::new_extension(language));
            // Brackets in its strings and comments, and maybe which
            // characters are brackets, changed.
            *self.bracket_depths.borrow_mut() = Default::default();
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ExplorerInputState {
    pub is_folder: bool,
    pub is_rename: bool,
    pub target_dir: PathBuf,
    pub old_path: Option<PathBuf>,
    pub buffer: String,
}

pub(super) struct App {
    pub(super) tabs: Vec<Tab>,
    pub(super) active: usize,
    pub(super) pane_tabs: [usize; 2],
    pub(super) focused_pane: usize,
    pub(super) split_visible: bool,
    pub(super) split_ratio: f64,
    pub(super) divider_dragging: bool,
    /// A press on a tab that may become a drag (tab_drag.rs).
    pub(super) tab_drag: Option<super::tab_drag::TabDrag>,
    pub(super) tab_first: usize,
    pub(super) font: HFONT,
    pub(super) ui_font: HFONT,
    // 12 px Segoe UI: the status bar and breadcrumbs (22 px rows), key caps.
    pub(super) small_font: HFONT,
    pub(super) brand_font: HFONT,
    // 14 px Segoe UI Semibold: ui_font's weight for emphasis (a commit
    // card's subject).
    pub(super) semibold_font: HFONT,
    // 11 px Segoe UI Semibold: side panels' section headings (CHANGES,
    // VARIABLES, INSTALLED) and their count badges.
    pub(super) heading_font: HFONT,
    pub(super) title_font: HFONT,
    pub(super) hero_icon: HICON,
    pub(super) icons: IconSet,
    pub(super) theme: Theme,
    // The registry id of the color-theme extension currently applied to
    // `theme`, if any -- lets uninstalling *that* extension revert to
    // LightLine's default, without disturbing the theme when an unrelated
    // extension is installed/removed.
    pub(super) active_color_theme: Option<String>,
    // Where the Extensions panel drew its "Color Theme" row, for clicks.
    pub(super) dpi: u32,
    pub(super) zoom: i32,
    pub(super) line_height: i32,
    pub(super) backbuffer: Option<Surface>,
    // While the editor's scrollbar slider is held: the mouse's y when it was
    // pressed, and the visible line then at the top (see scrollbar_drag).
    pub(super) scrollbar_grab: Option<(i32, usize)>,
    // The pane whose scrollbar is under the mouse, drawn lighter.
    pub(super) scrollbar_hover: Option<usize>,
    // While the Problems scrollbar slider is held: the mouse's y when it
    // was pressed, and the problem index then at the top.
    pub(super) problem_scrollbar_grab: Option<(i32, usize)>,
    // Whether the Problems scrollbar is under the mouse.
    pub(super) problem_scrollbar_hover: bool,
    // The window title last set, for the same reason: setting it on every
    // click and keystroke made Windows redraw the frame and tell the
    // taskbar each time, even when it hadn't changed.
    pub(super) title_shown: RefCell<String>,
    pub(super) transition: Option<Transition>,
    pub(super) status: String,
    pub(super) focused: bool,
    pub(super) caret_on: bool,
    // The editor's themed right-click menu. This is painted in the same
    // backbuffer as the workbench so installed color themes reach it too.
    pub(super) editor_context: Option<EditorContextMenu>,
    // The menu behind a pane's "..." button.
    pub(super) more_menu: Option<MoreMenu>,
    // The menu bar in the title bar (menu_bar.rs): the open menu; the
    // title with the keyboard after Alt was tapped; Alt held (access
    // letters underlined) and pressed alone so far; the titles' widths for
    // the font they were measured in.
    pub(super) menu_bar: Option<MenuBar>,
    pub(super) menu_bar_focus: Option<usize>,
    pub(super) menu_alt_held: bool,
    pub(super) menu_alt_tap: bool,
    pub(super) menu_title_widths: RefCell<super::menu_bar::TitleWidths>,
    // Ctrl, Shift, Alt as a menu item replaying its shortcut says, while
    // `key` handles it (`modifier_down`).
    pub(super) replayed_modifiers: Option<(bool, bool, bool)>,
    // Ctrl, Shift and Alt as of the input message being handled, filled in
    // by the window layer (window.rs) so handlers never ask the OS.
    pub(super) modifiers: super::events::Modifiers,
    /// Dialogs waiting to be shown (`ask.rs`), and what the one that is up
    /// does with its answer.
    pub(super) asks: std::collections::VecDeque<Ask>,
    pub(super) asking: Option<Then>,
    // Background wakes (WM_APP+n) that arrived while a dialog was up, sent
    // again once it's answered so their queued results aren't left waiting.
    pub(super) missed_wakes: Vec<u32>,
    // Every unsaved tab was answered: the next WM_CLOSE closes the window
    // without asking again.
    pub(super) close_confirmed: bool,
    // File changed on disk was answered Overwrite for this document: its
    // next save writes to this path without asking again.
    pub(super) overwrite_confirmed: Option<(u64, PathBuf)>,
    // keybindings.json, resolved (keybindings.rs).
    pub(super) keymap: super::keybindings::Keymap,
    // A two-step shortcut's first key, waiting for the second.
    pub(super) pending_chord: Option<lightline::keybindings::Chord>,
    // That key, or the one after it, was taken: its WM_CHAR isn't typed.
    pub(super) chord_ate_char: bool,
    pub(super) run_choice: Option<(lightline::run_config::Configurations, usize, usize)>,
    // The name the Run dropdown shows, keyed by run.json's path and stamp, so
    // painting doesn't read and parse the file every frame.
    pub(super) run_choice_name: RefCell<Option<run_choice::ShownName>>,
    pub(super) run_config_panel: Option<run_config_ui::RunConfigPanel>,
    // The AI provider card (AI: Choose Provider), over the workbench.
    pub(super) ai_provider: Option<ai_provider::ProviderCard>,
    // How far the Settings view in the side panel is scrolled, in pixels.
    pub(super) settings_scroll: i32,
    // The Settings view's search: its text, and whether it has the keyboard.
    pub(super) settings_query: String,
    pub(super) settings_search_active: bool,
    pub(super) dragging: bool,
    /// A column selection is being dragged (column_select.rs), the box it
    /// made last, and whether Column Selection Mode is on.
    pub(super) column_dragging: bool,
    pub(super) column_box: Option<super::column_select::ColumnBox>,
    pub(super) column_mode: bool,
    pub(super) find_mode: bool,
    pub(super) find_query: String,
    // Match Case, Whole Word and Regex for the find box (search_options.rs).
    pub(super) find_options: lightline::text_search::SearchOptions,
    // Why the find text isn't a valid pattern, shown in place of the count.
    pub(super) find_error: Option<String>,
    pub(super) replace_mode: bool,
    pub(super) replace_query: String,
    pub(super) replace_field: usize,
    // Where find-as-you-type searches from, and the (current, total) matches
    // shown in the find box.
    pub(super) find_origin: Pos,
    pub(super) find_count: (usize, usize),
    // A big file's count still going, a slice per FIND_COUNT_TIMER.
    pub(super) find_counting: Option<find_widget::FindCounting>,
    // The last finished count, while it still applies (find_widget.rs).
    pub(super) find_index: Option<find_widget::FindIndex>,
    // The find text came from the selection and shows as selected: the
    // first key typed replaces it.
    pub(super) find_text_selected: bool,
    pub(super) pending_high_surrogate: Option<u16>,
    pub(super) explorer_visible: bool,
    pub(super) sidebar_width: i32,
    pub(super) sidebar_user_width: i32,
    pub(super) sidebar_from: i32,
    pub(super) sidebar_target: i32,
    pub(super) sidebar_started: Option<Instant>,
    // The terminal easing open or closed (motion.rs): its height on
    // screen, unscaled, and when it started from where. Shown or hidden
    // as of the last frame, to notice a change.
    pub(super) terminal_shown: i32,
    pub(super) terminal_anim: Option<(Instant, i32)>,
    pub(super) terminal_was_visible: bool,
    /// The popups in the last frame, and those still fading in since when.
    pub(super) popups_shown: u8,
    pub(super) popup_fade: Option<(Instant, u8)>,
    // A smooth scroll under way: the pane and the screen rows still to go.
    pub(super) scroll_glide: Option<(usize, isize)>,
    // Windows' "Show animations", read at start and when it changes.
    pub(super) system_animations: bool,
    pub(super) sidebar_dragging: bool,
    /// The AI Assistant panel's width once its edge was dragged (96-dpi
    /// pixels; kept in session.json), and whether it's being dragged.
    pub(super) ai_user_width: Option<i32>,
    pub(super) ai_dragging: bool,
    pub(super) terminal_height: i32,
    pub(super) terminal_resizing: bool,
    // Cell coordinates (column, row), not pixels. Selecting text is allowed
    // on both tabs (copying a build error from Output is legitimate) even
    // though only Terminal accepts typed input.
    pub(super) terminal_selecting: bool,
    pub(super) terminal_select_anchor: Option<(u16, u16)>,
    pub(super) terminal_select_end: Option<(u16, u16)>,
    pub(super) problem_selected: usize,
    pub(super) problem_first: usize,
    pub(super) explorer_first_row: usize,
    pub(super) explorer_input: Option<ExplorerInputState>,
    pub(super) selected_explorer_path: Option<PathBuf>,
    pub(super) workspace_root: Option<PathBuf>,
    pub(super) workspace_branch: Option<String>,
    pub(super) expanded_dirs: HashSet<PathBuf>,
    pub(super) directory_cache: HashMap<PathBuf, Vec<ExplorerEntry>>,
    pub(super) directory_requests: HashMap<PathBuf, u64>,
    pub(super) directory_request_serial: u64,
    // A RECOVERY_TIMER is pending (see arm_recovery).
    pub(super) recovery_armed: std::cell::Cell<bool>,
    pub(super) recovery_key: RefCell<Option<session::RecoveryKey>>,
    // Documents (ids) whose text RECOVERY_COPY_TIMER is copying, in slices,
    // before the next snapshot (session.rs).
    pub(super) recovery_copies: Vec<u64>,
    pub(super) welcome: bool,
    // Milliseconds from the process starting to its first paint, shown on
    // the Welcome page; measured once (see paint).
    pub(super) startup_ms: Option<u32>,
    pub(super) ai_assistant_visible: bool,
    // The AI Assistant's conversation and message box (see ai_chat.rs).
    pub(super) ai: AiChat,
    pub(super) side_view: SideView,
    pub(super) quick_open: bool,
    pub(super) quick_query: String,
    pub(super) quick_selected: usize,
    // First Quick Open row on screen; moves to keep the selection visible.
    pub(super) quick_first: usize,
    // Every workspace file with its lowercase relative path (the match key).
    pub(super) quick_files: Vec<(PathBuf, String)>,
    pub(super) quick_loading: bool,
    // The Quick Open box is the language picker (run_language.rs).
    pub(super) language_pick: bool,
    // The Quick Open box lists the active file's saved versions
    // (local_history.rs).
    pub(super) history_pick: Option<Vec<lightline::local_history::Version>>,
    // A saved version shown in the diff view beside the file.
    pub(super) history_compare: Option<super::local_history::HistoryCompare>,
    /// A change the AI proposed, shown in the diff view (ai_edits.rs).
    pub(super) ai_review: Option<super::ai_edits::ProposalReview>,
    /// Claude Code's open question about an edit, shown in the diff view.
    pub(super) claude_review: bool,
    /// What a Claude Code answer changed in a file, shown in the diff view
    /// from its tool line: the file's name.
    pub(super) claude_answer_diff: Option<String>,
    pub(super) search_input: bool,
    pub(super) project_query: String,
    pub(super) search_options: lightline::text_search::SearchOptions,
    pub(super) search_results: Vec<SearchHit>,
    /// Shown above the results while they are a call hierarchy list.
    pub(super) calls_header: String,
    pub(super) search_cancel: Option<Arc<AtomicBool>>,
    // The Search panel's replacement; typing goes there while
    // `search_input && replace_focus`.
    pub(super) search_replacement: String,
    pub(super) replace_focus: bool,
    pub(super) replace_request: Option<super::replace_in_files::ReplaceRequest>,
    pub(super) terminal: TerminalService,
    pub(super) terminal_tab: TerminalTab,
    // Interactive shell sessions shown as tabs in the Terminal area; the
    // active index points into `terminals`. `terminal_counter` only feeds
    // the "1", "2", ... tab labels so a closed tab's number is not reused.
    pub(super) terminals: Vec<TerminalPane>,
    pub(super) terminal_active: usize,
    pub(super) terminal_counter: usize,
    pub(super) run_session: Option<SessionId>,
    // The run that is a Push, Pull or Fetch: Source Control refreshes when it ends.
    pub(super) git_run: Option<SessionId>,
    // What Output says is running ("main.rs", "git push"), while it runs.
    pub(super) run_label: Option<String>,
    // The bottom panel's height before Maximize, to go back to.
    pub(super) terminal_restore_height: Option<i32>,
    // The font for private-use symbols in the terminal (a Nerd Font), made
    // the first time a row needs one; `tried` stops a fruitless search
    // repeating on every paint.
    pub(super) terminal_symbol_font: Option<HFONT>,
    pub(super) terminal_symbol_font_tried: bool,
    pub(super) run_snapshot: Option<Arc<Snapshot>>,
    pub(super) run_applied_size: Option<TerminalSize>,
    pub(super) terminal_visible: bool,
    pub(super) terminal_focus: bool,
    pub(super) problem_focus: bool,
    pub(super) terminal_profile_menu_open: bool,
    pub(super) terminal_profile_defaults_open: bool,
    pub(super) terminal_profile_availability: Vec<(ShellKind, bool)>,
    pub(super) terminal_context_menu: Option<(SessionId, RECT)>,
    pub(super) terminal_rename_input: Option<(SessionId, String)>,
    pub(super) cell_width: i32,
    // Width of one character of the editor font, for word wrap columns.
    pub(super) char_width: i32,
    pub(super) changes: Vec<Change>,
    pub(super) review_loading: bool,
    pub(super) review_file: Option<PathBuf>,
    /// The commit whose change to `review_file` the diff view shows, when
    /// it was opened from History.
    pub(super) review_commit: Option<String>,
    // True while the open diff shows the staged side of a file.
    pub(super) review_staged: bool,
    // Repository top level, which sits above workspace_root when a subfolder
    // was opened; every Git path is relative to it.
    pub(super) git_root: Option<PathBuf>,
    pub(super) git_busy: bool,
    // Absolute path whose gutter diff is currently in flight.
    pub(super) gutter_request: Option<PathBuf>,
    // Absolute path whose gutter diff is already cached.
    pub(super) gutter_done: Option<PathBuf>,
    // The large file being saved on a worker, if any (background_save.rs),
    // and the id the last one was given.
    pub(super) background_save: Option<super::background_save::BackgroundSave>,
    pub(super) background_save_serial: u64,
    pub(super) git_generation: u64,
    // Bumped whenever the workspace is opened, switched or closed, so a
    // background result from an earlier workspace (Add File...) is dropped.
    pub(super) workspace_generation: u64,
    pub(super) git_ahead: usize,
    pub(super) git_behind: usize,
    pub(super) git_conflicted: bool,
    // Why the Source Control panel has no repository to show (git.rs).
    pub(super) git_absent: Option<git::GitAbsent>,
    // The repository's remotes, the branch's upstream, and whether HEAD is
    // detached: what the branch row says and what Push runs.
    pub(super) git_remotes: Vec<String>,
    pub(super) git_upstream: Option<String>,
    pub(super) git_detached: bool,
    pub(super) git_staged_collapsed: bool,
    pub(super) git_changes_collapsed: bool,
    pub(super) git_history_collapsed: bool,
    pub(super) git_stashes: Vec<workflow::Stash>,
    pub(super) git_stash_collapsed: bool,
    /// What History lists (how many, which file) and what it knows
    /// (git_history.rs): the opened commit, the commits it was asked about,
    /// the commit whose card shows, and what's to push and to pull.
    pub(super) git_history_query: workflow::HistoryQuery,
    pub(super) git_open_commit: Option<String>,
    pub(super) git_commits: super::git_history::CommitCache,
    pub(super) git_card: Option<String>,
    pub(super) git_outgoing: Vec<String>,
    pub(super) git_incoming: Vec<CommitEntry>,
    pub(super) commit_message: String,
    pub(super) commit_focus: bool,
    // Set when Commit staged everything first, so the commit follows the stage
    // instead of racing it.
    pub(super) commit_after_stage: bool,
    pub(super) history: Vec<CommitEntry>,
    pub(super) diff_rows: Vec<DiffRow>,
    pub(super) diff_first: usize,
    pub(super) panel_first: usize,
    pub(super) panel_selected: usize,
    pub(super) panel_focus: bool,
    pub(super) recent: Vec<PathBuf>,
    pub(super) worker_tx: WorkerSender,
    pub(super) worker_rx: Receiver<WorkerMessage>,
    // One per language and project root (see ensure_lsp).
    pub(super) lsp: Vec<LspClient>,
    pub(super) lsp_event_tx: Sender<LspEvent>,
    pub(super) lsp_events: Receiver<LspEvent>,
    // Servers not started again until this is cleared (a restart, a new
    // workspace, changed settings): not installed, or crashing over and over.
    pub(super) lsp_failed_at: HashMap<(LspLanguage, PathBuf), Instant>,
    // Each server's state for the status bar (server_health.rs).
    pub(super) server_health: HashMap<(LspLanguage, PathBuf), server_health::ServerHealth>,
    // The user turned down downloading Pyright this session.
    pub(super) pyright_declined: bool,
    pub(super) python_interpreter: Option<PathBuf>,
    pub(super) hover_mouse: Option<(i32, i32)>,
    pub(super) hover_target: Option<HoverTarget>,
    pub(super) hover_card: Option<HoverCard>,
    pub(super) hover_request_id: u64,
    pub(super) definition_target: Option<NavTarget>,
    pub(super) references_target: Option<NavTarget>,
    pub(super) format_target: Option<NavTarget>,
    pub(super) request_id: u64,
    pub(super) completion_request: Option<CompletionRequest>,
    pub(super) completion_resolve: Option<CompletionResolve>,
    pub(super) completion: Option<CompletionPopup>,
    // A path being typed waits for its folder to be read: document,
    // change serial, caret and folder (path_complete.rs).
    pub(super) path_pending: Option<(u64, u64, Pos, PathBuf)>,
    // .gitignore rules for folders listed by path suggestions, with the
    // folder's path from its repository (path_complete.rs).
    pub(super) path_rules: HashMap<PathBuf, (lightline::gitignore::Rules, String)>,
    // Installed snippets by language key, read on a worker the first time
    // a completion list is asked for in that language (snippet_packs.rs).
    pub(super) snippet_packs: HashMap<String, super::snippet_packs::SnippetPack>,
    // Ctrl+Space in a file with no language server, waiting for its
    // language's snippets to be read.
    pub(super) snippet_wait: Option<super::snippet_packs::SnippetWait>,
    // Tool extensions (language_tools.rs): whether they're being listed on
    // a worker, the tool servers that stopped or couldn't start (not tried
    // again this session), and the tools whose problem was already said.
    pub(super) tools_listing: bool,
    pub(super) tools_failed: HashSet<(LspLanguage, PathBuf)>,
    pub(super) tools_reported: HashSet<LspLanguage>,
    // Checkers whose program is being downloaded, by server name.
    pub(super) tools_downloading: HashSet<String>,
    // Rename Symbol: the box asking for the new name, then the request.
    pub(super) rename_box: Option<RenameBox>,
    pub(super) rename_target: Option<RenameRequest>,
    // Quick fixes (Ctrl+.): the request, then the list.
    pub(super) code_action_request: Option<CodeActionRequest>,
    pub(super) code_actions: Option<CodeActionMenu>,
    // Go to Symbol (`@` in Quick Open): the active file's list, and the request.
    pub(super) file_symbols: Option<FileSymbols>,
    // The same list from the language extension's outline query, used when
    // the server has none.
    pub(super) outline_symbols: Option<OutlineSymbols>,
    pub(super) symbols_request: Option<SymbolsRequest>,
    // `#` in Quick Open: symbols in the whole project.
    pub(super) workspace_search: WorkspaceSearch,
    // The inlay hints asked for (inlay.rs), until they come.
    pub(super) inlay_request: Option<InlayRequest>,
    // The other uses of the name at the caret (occurrences.rs).
    pub(super) occurrences: Occurrences,
    // The tag pair at the caret (linked_tag.rs), and what it was found for.
    pub(super) tag_pair: super::linked_tag::TagPairCache,
    // The tab width of the pane being drawn, for text_width; None outside
    // painting a pane (the active file's is used then).
    pub(super) measure_tab_width: std::cell::Cell<Option<usize>>,
    // The Debug Console tab's lines (debug_console.rs).
    pub(super) debug_console: DebugConsole,
    // A completion's snippet being filled in (snippet.rs).
    pub(super) snippet: Option<SnippetSession>,
    // Each pane's lines pinned by sticky scroll when last drawn (sticky.rs).
    pub(super) sticky_shown: RefCell<[Vec<usize>; 2]>,
    // The minimap (minimap.rs): what each pane's strip last showed, its
    // pixels, the pane whose strip the mouse holds (and how far below the
    // shading's top it took hold), and a count bumped when
    // syntax colors change (or the theme does), which its pixels depend on.
    pub(super) minimap_shown: RefCell<[Option<super::minimap::MinimapShown>; 2]>,
    pub(super) minimap_pixels: RefCell<[Option<super::minimap::MinimapPixels>; 2]>,
    pub(super) minimap_grab: Option<(usize, i32)>,
    // The edit whose minimap redraw MINIMAP_TIMER is waiting for.
    pub(super) minimap_waiting: std::cell::Cell<Option<u64>>,
    pub(super) syntax_epoch: u64,
    // What check_brackets last saw in each pane.
    pub(super) brackets_shown: RefCell<[super::bracket_colors::BracketsShown; 2]>,
    // Widths of long lines' starts measured lately (hscroll.rs).
    pub(super) prefix_widths: RefCell<Vec<super::hscroll::PrefixWidth>>,
    // Run/Debug links (codelens.rs): where paint put them, and which lines
    // of each pane had one when check_lenses last looked.
    pub(super) lens_hits: RefCell<super::codelens::LensHits>,
    pub(super) lenses_shown: RefCell<[(u64, usize, Vec<usize>); 2]>,
    // Run languages chosen for files (run_language.rs).
    pub(super) chosen_languages: RefCell<super::run_language::ChosenLanguages>,
    // Backbuffer rows a wheel scroll moved that the screen doesn't show yet
    // (scroll_blit.rs); the next paint copies them out.
    pub(super) blitted: Option<RECT>,
    // Parameter hints: the card shown, and the latest request.
    pub(super) signature: Option<SignatureCard>,
    pub(super) signature_request: Option<SignatureRequest>,
    // True while an edit is made at every caret (multiple cursors); any
    // other edit drops the extra carets, whose places it doesn't track.
    pub(super) multi_editing: bool,
    // The line typing just outdented because it became `end`, `else`...
    // (an extension language's decrease_indent_pattern): document id, line
    // and the indentation taken off, put back if more typing makes it
    // something else (`endpoint`). See comment.rs.
    pub(super) auto_outdent: Option<(u64, usize, String)>,
    // The button under the mouse (see hot.rs).
    pub(super) hot: Option<Hot>,
    // When `hot` last changed, for its fade (motion.rs).
    pub(super) hot_since: Instant,
    // Suppresses session snapshots while restore_session replays the last
    // run's tabs, so opening many files does not rewrite the file each time.
    // Also true from startup until the session is back (see run): a snapshot
    // taken before then would replace the saved session with an empty one.
    pub(super) restoring: bool,
    pub(super) watcher: Option<lightline::watcher::FileWatcher>,
    pub(super) settings: lightline::settings::Settings,
    pub(super) git_diff_cache: HashMap<PathBuf, GutterDiff>,
    // HEAD's text per file, shared with gutter diff workers without copying.
    pub(super) git_head_cache: HashMap<PathBuf, Arc<str>>,
    // Bumped per gutter diff request; only the latest request's result is kept.
    pub(super) gutter_generation: u64,
    // The status text last painted and when it first appeared (see fresh_status).
    pub(super) status_seen: RefCell<(String, Instant)>,
    // The main window, for timers started from code paths without an HWND
    // parameter (edits funnel through replace_range, which has none).
    pub(super) hwnd: Win,
    // Files that are new relative to HEAD, whose every line is marked added.
    pub(super) git_untracked: HashSet<PathBuf>,
    // Git blame per file as of HEAD (blame.rs), the files being blamed, and
    // a count bumped when HEAD moves, which drops answers asked before.
    pub(super) blame_cache: HashMap<PathBuf, Arc<workflow::Blame>>,
    pub(super) blame_requests: HashSet<PathBuf>,
    pub(super) blame_generation: u64,
    // The repository's .git/index and .git/HEAD, watched so a commit, stage
    // or checkout run in a terminal refreshes the Git panel and gutter.
    pub(super) git_watch_files: Vec<PathBuf>,
    pub(super) extensions: Vec<Extension>,
    // The first Extensions list row on screen, and which of its sections
    // (installed, recommended or Zed registry, in use, LightLine list) are
    // folded.
    pub(super) extensions_first: usize,
    pub(super) extension_sections_collapsed: [bool; 4],
    // Whether LightLine's built-in extension list has been read in (the
    // first time the Extensions panel opens).
    pub(super) extension_list_read: bool,
    pub(super) extensions_filter: ExtensionsFilter,
    pub(super) extensions_query: String,
    pub(super) extensions_search_active: bool,
    pub(super) zed_registry_loaded: bool,
    pub(super) zed_registry_loading: bool,
    // The last attempt to download Zed's registry failed.
    pub(super) zed_registry_failed: bool,
    // Update All in progress: the ids still updating, how many it started
    // with, and the ones that failed with why.
    pub(super) extension_update_batch: Option<ExtensionUpdateBatch>,
    // The two lists (Zed's and LightLine's) still downloading, and whether
    // to say what updates there are once they and the scan are in: Some(true)
    // after Check for Updates (which also says "up to date"), Some(false)
    // after the panel opens (only when there are some).
    pub(super) extension_lists_pending: u8,
    // Help → Check for Updates is waiting for GitHub (updates.rs).
    pub(super) update_check_pending: bool,
    pub(super) extension_updates_report: Option<bool>,
    pub(super) extension_scan_pending: bool,
    // Whether the installed extensions have been scanned since startup (the
    // first time the Extensions panel opens).
    pub(super) extensions_scanned: bool,
    pub(super) debug: Option<DebugClient>,
    pub(super) debug_event_tx: Sender<DebugEvent>,
    pub(super) debug_events: Receiver<DebugEvent>,
    pub(super) debug_state: DebugState,
    pub(super) debug_pending_root: Option<PathBuf>,
    pub(super) debug_pending_breakpoints: Vec<(PathBuf, Vec<u32>)>,
    pub(super) debug_sections_expanded: [bool; 3],
    // The configuration picked in the Run & Debug dropdown; None follows the
    // active file (see App::auto_debug_config).
    pub(super) debug_config: Option<DebugConfig>,
    // The first Run & Debug list row on screen (the list scrolls).
    pub(super) debug_first: usize,
    // Folders whose Markdown previews may load web images; read from disk
    // when the first preview opens.
    pub(super) web_image_folders: Option<Vec<PathBuf>>,
    pub(super) ghost_text: Option<GhostText>,
    pub(super) ghost_cancel: Arc<AtomicBool>,
}

// Everything the Debug side panel paints, kept separate from the live
// `DebugClient` so it survives the moment a session ends (the last stop
// stays visible, like VS Code, until the next run clears it).
#[derive(Default)]
pub(super) struct DebugState {
    pub(super) status: String,
    // What the current (or last) session launched; None before the first.
    pub(super) config: Option<DebugConfig>,
    // The script a Python session launched, so Restart relaunches that file
    // rather than whichever tab is active by then.
    pub(super) python_file: Option<PathBuf>,
    pub(super) running: bool,
    pub(super) thread_id: i64,
    pub(super) frames: Vec<DebugFrame>,
    pub(super) scopes: Vec<DebugScope>,
    // Which struct/collection variables the user has expanded, and the
    // children fetched for each (keyed by DAP `variablesReference`); a
    // reference present in `expanded` but absent from `children` is still
    // waiting on its `Command::Variables` round trip.
    pub(super) expanded: HashSet<i64>,
    pub(super) children: HashMap<i64, Vec<DebugVariable>>,
}

// Records which pane/request an in-flight definition or format call belongs to
// so poll_lsp can validate the response against the current document state.
pub(super) struct NavTarget {
    pub(super) language: LspLanguage,
    pub(super) id: u64,
    pub(super) uri: String,
    pub(super) version: i32,
    pub(super) pane: usize,
    /// Where the caret was when asked: a jump that comes back after the
    /// caret moved (a slow-starting server) is dropped.
    pub(super) caret: Pos,
}

pub(super) struct HoverTarget {
    pub(super) language: LspLanguage,
    pub(super) id: u64,
    pub(super) uri: String,
    pub(super) version: i32,
    pub(super) pane: usize,
    pub(super) x: i32,
    pub(super) y: i32,
}

pub(super) struct HoverCard {
    pub(super) text: String,
    pub(super) x: i32,
    pub(super) y: i32,
}

// Tracks an in-flight textDocument/completion request. The replace range and
// caret anchor are captured at trigger time so the popup can be positioned and
// applied even though the reply arrives asynchronously through poll_lsp.
// A chosen completion's completionItem/resolve under way: its other edits
// (an import) are made when they come back, if the file hasn't changed since
// the item went in. Those edits are in the file as it was before it; only
// ones that end at or before `start`, where the item went, still apply.
pub(super) struct CompletionResolve {
    pub(super) language: LspLanguage,
    pub(super) id: u64,
    pub(super) uri: String,
    pub(super) version: i32,
    pub(super) document: u64,
    pub(super) start: Pos,
}

pub(super) struct CompletionRequest {
    pub(super) language: LspLanguage,
    pub(super) id: u64,
    pub(super) uri: String,
    pub(super) version: i32,
    pub(super) pane: usize,
    pub(super) replace_start: Pos,
    pub(super) replace_end: Pos,
    pub(super) x: i32,
    pub(super) y: i32,
}

// A resolved completion list shown as a popup near the caret. Selecting an
// item replaces [replace_start, replace_end) with the item's insert text.
pub(super) struct CompletionPopup {
    pub(super) items: Vec<LspCompletionItem>,
    pub(super) selected: usize,
    pub(super) replace_start: Pos,
    pub(super) replace_end: Pos,
    pub(super) x: i32,
    pub(super) y: i32,
    // For file path suggestions (path_complete.rs): the folder listed, for
    // the Explorer's icons, the letters typed and the footer.
    pub(super) folder: Option<super::path_complete::PathList>,
}

// Checks whether a font family is actually installed, rather than just
// asking Windows to substitute the closest match silently.
unsafe extern "system" fn note_family_found(
    _logfont: *const LOGFONTW,
    _metrics: *const TEXTMETRICW,
    _font_type: u32,
    found: LPARAM,
) -> i32 {
    unsafe {
        *(found as *mut bool) = true;
    }
    0
}

fn family_available(name: &str) -> bool {
    unsafe {
        let hdc = GetDC(null_mut());
        if hdc.is_null() {
            return false;
        }
        let mut logfont: LOGFONTW = zeroed();
        logfont.lfCharSet = DEFAULT_CHARSET;
        let wide_name = wide(name);
        let len = wide_name.len().min(logfont.lfFaceName.len());
        logfont.lfFaceName[..len].copy_from_slice(&wide_name[..len]);
        let mut found = false;
        EnumFontFamiliesExW(
            hdc,
            &logfont,
            Some(note_family_found),
            &mut found as *mut bool as LPARAM,
            0,
        );
        ReleaseDC(null_mut(), hdc);
        found
    }
}

// Gutter mark lines after an edit that replaced lines `start..=old_end` and
// changed the line count by `delta`: marks above stay, marks below move by
// `delta`, and marks on lines the edit removed are dropped.
fn shifted_mark_lines(
    lines: &HashSet<usize>,
    start: usize,
    old_end: usize,
    delta: isize,
) -> HashSet<usize> {
    let new_end = old_end as isize + delta;
    lines
        .iter()
        .filter_map(|&line| {
            if line <= start {
                Some(line)
            } else if line > old_end {
                usize::try_from(line as isize + delta).ok()
            } else {
                (line as isize <= new_end).then_some(line)
            }
        })
        .collect()
}

impl App {
    // Cascadia Mono ships with Windows Terminal and recent Windows builds but
    // isn't guaranteed present (e.g. Windows 10 without Terminal installed),
    // so this is resolved once and cached rather than assumed.
    pub(super) fn code_font_family() -> &'static str {
        static FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        FAMILY.get_or_init(|| {
            if family_available("Cascadia Code") {
                "Cascadia Code"
            } else if family_available("Cascadia Mono") {
                "Cascadia Mono"
            } else {
                "Consolas"
            }
        })
    }

    // The code font at `fontSize` pixels (at 100% scale) in `fontFamily`, or
    // the default family when that isn't installed.
    pub(super) fn font_for_dpi(
        dpi: u32,
        zoom: i32,
        settings: &lightline::settings::Settings,
    ) -> HFONT {
        let family = match settings.font_family.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() && family_available(name) => name,
            _ => Self::code_font_family(),
        };
        let font_name = wide(family);
        unsafe {
            CreateFontW(
                -scaled(settings.font_size, dpi, zoom),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                FIXED_PITCH as u32 | (FF_MODERN as u32),
                font_name.as_ptr(),
            )
        }
    }

    // Real ascent+descent+leading for the resolved font, instead of a fixed
    // guess — keeps the editor and terminal's cell grid consistent with
    // whichever font actually got selected (Cascadia Mono or the Consolas
    // fallback have different metrics).
    // Average width of a character in the (monospaced) editor font.
    fn measured_char_width(font: HFONT, dpi: u32, zoom: i32) -> i32 {
        unsafe {
            let hdc = GetDC(null_mut());
            if hdc.is_null() {
                return scaled(8, dpi, zoom);
            }
            let old = SelectObject(hdc, font);
            let sample: Vec<u16> = "abcdefghijklmnopqrstuvwxyz".encode_utf16().collect();
            let mut size = SIZE::default();
            let ok = GetTextExtentPoint32W(hdc, sample.as_ptr(), sample.len() as i32, &mut size);
            SelectObject(hdc, old);
            ReleaseDC(null_mut(), hdc);
            if ok == 0 {
                return scaled(8, dpi, zoom);
            }
            (size.cx / sample.len() as i32).max(1)
        }
    }

    fn measured_line_height(font: HFONT, dpi: u32, zoom: i32) -> i32 {
        unsafe {
            let hdc = GetDC(null_mut());
            if hdc.is_null() {
                return scaled(21, dpi, zoom);
            }
            let old = SelectObject(hdc, font);
            let mut metrics: TEXTMETRICW = zeroed();
            let ok = GetTextMetricsW(hdc, &mut metrics);
            SelectObject(hdc, old);
            ReleaseDC(null_mut(), hdc);
            if ok == 0 {
                return scaled(21, dpi, zoom);
            }
            (metrics.tmHeight + metrics.tmExternalLeading).max(scaled(12, dpi, zoom))
        }
    }

    pub(super) fn ui_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        Self::segoe_ui(14, dpi, zoom)
    }

    pub(super) fn small_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        Self::segoe_ui(12, dpi, zoom)
    }

    fn segoe_ui(pixels: i32, dpi: u32, zoom: i32) -> HFONT {
        let font_name = wide("Segoe UI");
        unsafe {
            CreateFontW(
                -scaled(pixels, dpi, zoom),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                font_name.as_ptr(),
            )
        }
    }

    pub(super) fn brand_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        let font_name = wide("Segoe UI Semibold");
        unsafe {
            CreateFontW(
                -scaled(17, dpi, zoom),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                font_name.as_ptr(),
            )
        }
    }

    pub(super) fn semibold_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        Self::display_font(14, dpi, zoom)
    }

    pub(super) fn heading_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        Self::display_font(11, dpi, zoom)
    }

    // The Welcome page's "LightLine": far larger than brand_font, which is
    // sized for tab strips and headers.
    pub(super) fn title_font_for_dpi(dpi: u32, zoom: i32) -> HFONT {
        Self::display_font(30, dpi, zoom)
    }

    fn display_font(points: i32, dpi: u32, zoom: i32) -> HFONT {
        let font_name = wide("Segoe UI Semibold");
        unsafe {
            CreateFontW(
                -scaled(points, dpi, zoom),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                font_name.as_ptr(),
            )
        }
    }

    pub(super) fn new(hwnd: Win, hero_icon: HICON) -> Self {
        let dpi = unsafe { GetDpiForWindow(hwnd.0) }.max(96);
        let zoom = 100;
        let settings = lightline::settings::Settings::load();
        lightline::syntax::set_parse_limit_kb(settings.parse_limit_kb);
        lightline::local_history::set_enabled(settings.local_history);
        lightline::ai::set_chat_effort(&settings.ai_effort);
        lightline::extensions::language_servers::set_overrides(settings.language_servers.clone());
        let font = Self::font_for_dpi(dpi, zoom, &settings);
        let line_height = Self::measured_line_height(font, dpi, zoom);
        let char_width = Self::measured_char_width(font, dpi, zoom);
        let (worker_tx, worker_rx) = mpsc::channel();
        let (lsp_tx, lsp_rx) = mpsc::channel();
        let (debug_tx, debug_rx) = mpsc::channel();
        // The theme settings.json chose, remembered across restarts.
        let (theme, active_color_theme) = Self::build_theme(&settings);
        super::theme::activate(&theme);
        Self {
            tabs: vec![Tab::placeholder()],
            active: 0,
            pane_tabs: [0, 0],
            focused_pane: 0,
            split_visible: false,
            split_ratio: 0.5,
            divider_dragging: false,
            tab_drag: None,
            tab_first: 0,
            font,
            ui_font: Self::ui_font_for_dpi(dpi, zoom),
            small_font: Self::small_font_for_dpi(dpi, zoom),
            brand_font: Self::brand_font_for_dpi(dpi, zoom),
            semibold_font: Self::semibold_font_for_dpi(dpi, zoom),
            heading_font: Self::heading_font_for_dpi(dpi, zoom),
            title_font: Self::title_font_for_dpi(dpi, zoom),
            hero_icon,
            icons: IconSet::new(dpi, zoom),
            theme,
            active_color_theme,
            dpi,
            zoom,
            line_height,
            backbuffer: None,
            scrollbar_grab: None,
            scrollbar_hover: None,
            problem_scrollbar_grab: None,
            problem_scrollbar_hover: false,
            transition: None,
            status: "Ready".into(),
            title_shown: RefCell::new(String::new()),
            focused: false,
            caret_on: true,
            editor_context: None,
            more_menu: None,
            menu_bar: None,
            menu_bar_focus: None,
            menu_alt_held: false,
            menu_alt_tap: false,
            menu_title_widths: RefCell::new(None),
            replayed_modifiers: None,
            modifiers: super::events::Modifiers::default(),
            asks: std::collections::VecDeque::new(),
            asking: None,
            missed_wakes: Vec::new(),
            close_confirmed: false,
            overwrite_confirmed: None,
            keymap: super::keybindings::Keymap::default(),
            pending_chord: None,
            chord_ate_char: false,
            run_choice: None,
            run_choice_name: RefCell::new(None),
            run_config_panel: None,
            ai_provider: None,
            settings_scroll: 0,
            settings_query: String::new(),
            settings_search_active: false,
            dragging: false,
            column_dragging: false,
            column_box: None,
            column_mode: false,
            find_mode: false,
            find_query: String::new(),
            find_options: Default::default(),
            find_error: None,
            replace_mode: false,
            replace_query: String::new(),
            replace_field: 0,
            find_origin: Pos::default(),
            find_count: (0, 0),
            find_counting: None,
            find_index: None,
            find_text_selected: false,
            pending_high_surrogate: None,
            explorer_visible: true,
            sidebar_width: SIDEBAR,
            sidebar_user_width: SIDEBAR,
            sidebar_from: SIDEBAR,
            sidebar_target: SIDEBAR,
            sidebar_started: None,
            terminal_shown: 0,
            terminal_anim: None,
            terminal_was_visible: false,
            popups_shown: 0,
            popup_fade: None,
            scroll_glide: None,
            system_animations: super::motion::system_animations(),
            sidebar_dragging: false,
            ai_user_width: None,
            ai_dragging: false,
            terminal_height: 210,
            terminal_resizing: false,
            terminal_selecting: false,
            terminal_select_anchor: None,
            terminal_select_end: None,
            explorer_first_row: 0,
            explorer_input: None,
            selected_explorer_path: None,
            workspace_root: None,
            workspace_branch: None,
            expanded_dirs: HashSet::new(),
            directory_cache: HashMap::new(),
            directory_requests: HashMap::new(),
            directory_request_serial: 0,
            recovery_armed: std::cell::Cell::new(false),
            recovery_key: RefCell::new(None),
            recovery_copies: Vec::new(),
            welcome: true,
            startup_ms: None,
            ai_assistant_visible: false,
            ai: AiChat::new(),
            side_view: SideView::Files,
            quick_open: false,
            quick_query: String::new(),
            quick_selected: 0,
            quick_first: 0,
            quick_files: Vec::new(),
            quick_loading: false,
            language_pick: false,
            history_pick: None,
            history_compare: None,
            ai_review: None,
            claude_review: false,
            claude_answer_diff: None,
            search_input: false,
            project_query: String::new(),
            search_options: Default::default(),
            search_results: Vec::new(),
            calls_header: String::new(),
            search_cancel: None,
            search_replacement: String::new(),
            replace_focus: false,
            replace_request: None,
            terminal: TerminalService::new({
                let waker = hwnd.waker();
                move || waker.wake(TERMINAL_EVENT_MESSAGE)
            }),
            terminal_tab: TerminalTab::Terminal,
            terminals: Vec::new(),
            problem_selected: 0,
            problem_first: 0,
            terminal_active: 0,
            terminal_counter: 0,
            run_session: None,
            git_run: None,
            run_label: None,
            terminal_restore_height: None,
            terminal_symbol_font: None,
            terminal_symbol_font_tried: false,
            run_snapshot: None,
            run_applied_size: None,
            terminal_visible: false,
            terminal_focus: false,
            problem_focus: false,
            terminal_profile_menu_open: false,
            terminal_profile_defaults_open: false,
            terminal_profile_availability: Vec::new(),
            terminal_context_menu: None,
            terminal_rename_input: None,
            cell_width: 0,
            char_width,
            changes: Vec::new(),
            review_loading: false,
            review_file: None,
            review_commit: None,
            review_staged: false,
            git_root: None,
            git_busy: false,
            gutter_request: None,
            gutter_done: None,
            background_save: None,
            background_save_serial: 0,
            git_generation: 0,
            workspace_generation: 0,
            git_ahead: 0,
            git_behind: 0,
            git_conflicted: false,
            git_absent: None,
            git_remotes: Vec::new(),
            git_upstream: None,
            git_detached: false,
            git_staged_collapsed: false,
            git_changes_collapsed: false,
            git_history_collapsed: false,
            git_stashes: Vec::new(),
            git_stash_collapsed: false,
            git_history_query: workflow::HistoryQuery::default(),
            git_open_commit: None,
            git_commits: Default::default(),
            git_card: None,
            git_outgoing: Vec::new(),
            git_incoming: Vec::new(),
            commit_message: String::new(),
            commit_focus: false,
            commit_after_stage: false,
            history: Vec::new(),
            diff_rows: Vec::new(),
            diff_first: 0,
            panel_first: 0,
            panel_selected: 0,
            panel_focus: false,
            recent: workflow::recent_workspaces(),
            worker_tx: WorkerSender {
                tx: worker_tx,
                waker: hwnd.waker(),
            },
            worker_rx,
            lsp: Vec::new(),
            lsp_event_tx: lsp_tx,
            lsp_events: lsp_rx,
            lsp_failed_at: HashMap::new(),
            server_health: HashMap::new(),
            pyright_declined: false,
            python_interpreter: None,
            hover_mouse: None,
            hover_target: None,
            hover_card: None,
            hover_request_id: 1000,
            definition_target: None,
            references_target: None,
            format_target: None,
            request_id: 5000,
            completion_request: None,
            completion_resolve: None,
            completion: None,
            path_pending: None,
            path_rules: HashMap::new(),
            snippet_packs: HashMap::new(),
            snippet_wait: None,
            tools_listing: false,
            tools_failed: HashSet::new(),
            tools_reported: HashSet::new(),
            tools_downloading: HashSet::new(),
            rename_box: None,
            rename_target: None,
            code_action_request: None,
            code_actions: None,
            file_symbols: None,
            outline_symbols: None,
            symbols_request: None,
            workspace_search: WorkspaceSearch::default(),
            inlay_request: None,
            occurrences: Occurrences::default(),
            tag_pair: (None, None),
            measure_tab_width: std::cell::Cell::new(None),
            debug_console: DebugConsole::default(),
            snippet: None,
            sticky_shown: RefCell::new([Vec::new(), Vec::new()]),
            minimap_shown: RefCell::new([None, None]),
            minimap_pixels: RefCell::new([None, None]),
            minimap_grab: None,
            minimap_waiting: std::cell::Cell::new(None),
            syntax_epoch: 0,
            brackets_shown: RefCell::default(),
            prefix_widths: RefCell::default(),
            lens_hits: RefCell::default(),
            lenses_shown: RefCell::default(),
            chosen_languages: RefCell::default(),
            blitted: None,
            signature: None,
            signature_request: None,
            multi_editing: false,
            auto_outdent: None,
            hot: None,
            hot_since: Instant::now(),
            restoring: true,
            watcher: Some({
                let waker = hwnd.waker();
                lightline::watcher::FileWatcher::start(move || waker.wake(WATCHER_EVENT_MESSAGE))
            }),
            settings,
            git_diff_cache: HashMap::new(),
            git_head_cache: HashMap::new(),
            gutter_generation: 0,
            status_seen: RefCell::new((String::new(), Instant::now())),
            hwnd,
            git_untracked: HashSet::new(),
            blame_cache: HashMap::new(),
            blame_requests: HashSet::new(),
            blame_generation: 0,
            git_watch_files: Vec::new(),
            // Only what's needed before the Extensions panel opens: file
            // icons everywhere ask whether Material icons are installed. The
            // rest comes from LightLine's extension list and the Zed registry
            // when the panel opens (`read_extension_list`).
            extensions: vec![
                Extension {
                    id: "prettier".into(),
                    name: "Prettier".into(),
                    ..Extension::default()
                },
                Extension {
                    id: "material-icon-theme".into(),
                    name: "Material Icon Theme".into(),
                    installed: lightline::extensions::installer::is_installed(
                        "material-icon-theme",
                    ),
                    ..Extension::default()
                },
            ],
            extensions_first: 0,
            extension_sections_collapsed: [false; 4],
            extension_list_read: false,
            extensions_filter: ExtensionsFilter::All,
            extensions_query: String::new(),
            zed_registry_loaded: false,
            extension_update_batch: None,
            extension_lists_pending: 0,
            update_check_pending: false,
            extension_updates_report: None,
            extension_scan_pending: false,
            zed_registry_loading: false,
            zed_registry_failed: false,
            extensions_scanned: false,
            debug: None,
            debug_event_tx: debug_tx,
            debug_events: debug_rx,
            debug_state: DebugState {
                status: "Not running".into(),
                ..Default::default()
            },
            debug_pending_root: None,
            debug_pending_breakpoints: Vec::new(),
            debug_sections_expanded: [true; 3],
            debug_config: None,
            debug_first: 0,
            web_image_folders: None,
            ghost_text: None,
            ghost_cancel: Arc::new(AtomicBool::new(false)),
            extensions_search_active: false,
        }
    }

    // Replaces the active color theme at runtime and repaints. Not called
    // from anywhere yet (no theme-switching UI, no color-theme parser) --
    // this is the extension point a future Zed color-theme adapter uses,
    // the same way icon themes already replace `self.icons`' loaded theme.
    #[allow(dead_code)]
    pub(super) fn set_theme(&mut self, hwnd: Win, theme: Theme) {
        self.theme = theme;
        hwnd.invalidate();
    }

    pub(super) fn has_extension(&self, id: &str) -> bool {
        self.extensions
            .iter()
            .any(|ext| ext.id == id && ext.installed)
    }

    // Kicks off a one-time fetch of every id/version in the Zed registry, so
    // the search box has the whole registry to match against, and of the
    // latest LightLine extension list beside it. Idempotent: does nothing
    // once loaded or while already loading.
    pub(super) fn ensure_zed_registry_loaded(&mut self) {
        self.read_extension_list();
        if self.zed_registry_loaded || self.zed_registry_loading {
            return;
        }
        // Updates found on opening the panel are said once, quietly.
        self.extension_updates_report.get_or_insert(false);
        self.load_extension_lists(false);
    }

    /// Downloads Zed's registry and LightLine's list on workers; `fresh`
    /// skips copies from the last 10 minutes.
    pub(super) fn load_extension_lists(&mut self, fresh: bool) {
        self.zed_registry_loading = true;
        self.zed_registry_failed = false;
        self.extension_lists_pending = 2;
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = lightline::extensions::zed_registry::list_ids(fresh);
            tx.send(WorkerMessage::ZedRegistryList(result));
        });
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            tx.send(WorkerMessage::ExtensionList(
                lightline::extensions::lightline_list::fetch(fresh),
            ));
            // The server recipes come from the same repository; a failure
            // keeps the copy in use, so it isn't reported.
            let _ = lightline::extensions::server_recipes::fetch(fresh);
        });
    }

    pub(super) fn toggle_extension(&mut self, hwnd: Win, id: &str) {
        let Some(idx) = self.extensions.iter().position(|e| e.id == id) else {
            return;
        };
        if self.extensions[idx].installing {
            return;
        }
        if id != "prettier" {
            // Every other entry is a real Zed-format extension, from the Zed
            // registry or a repository LightLine's list pins, installed and
            // uninstalled the same way.
            let registry_id = id.to_string();
            if self.extensions[idx].installed {
                // A real uninstall (deletes the local files), not just a
                // preference flip -- IconSet already handles "no theme
                // loaded" gracefully, so this is a safe, meaningful action.
                // A program LightLine downloaded for one of its servers goes
                // too, if the user agrees: asked first, when there is one.
                let name = self.extensions[idx].name.clone();
                let servers = extension_servers_of(&registry_id);
                if !self.ask_to_remove_servers(hwnd, &registry_id, &name, &servers) {
                    self.uninstall_extension(hwnd, &registry_id, false);
                }
                return;
            }
            self.start_extension_install(hwnd, idx);
            return;
        }
        // Prettier: unrelated to the Zed registry, detected via PATH probing.
        self.toggle_prettier(hwnd, idx);
    }

    /// Uninstalls the extension `registry_id`; with `remove_servers`, also
    /// deletes the programs LightLine downloaded for its servers.
    pub(super) fn uninstall_extension(
        &mut self,
        hwnd: Win,
        registry_id: &str,
        remove_servers: bool,
    ) {
        let Some(idx) = self
            .extensions
            .iter()
            .position(|e| e.id == registry_id && e.installed)
        else {
            return;
        };
        let registry_id = registry_id.to_string();
        let name = self.extensions[idx].name.clone();
        // Its languages, and the servers it declares.
        let folder = lightline::workflow::extensions_dir().map(|dir| dir.join(&registry_id));
        let languages: Vec<String> = folder
            .as_deref()
            .map(lightline::extensions::language::language_configs)
            .unwrap_or_default()
            .into_iter()
            .map(|(_, config)| config.name)
            .collect();
        let servers = extension_servers_of(&registry_id);
        let removed = lightline::extensions::installer::uninstall(&registry_id);
        // A failed removal (a file in use) can leave the extension
        // whole, or with its manifest already gone, which is no
        // longer usable and counts as removed.
        if let Err(error) = &removed
            && lightline::extensions::installer::is_installed(&registry_id)
        {
            let reason = if super::extensions_panel::held_by_windows(error) {
                "some of its files are in use. Restart LightLine, then uninstall it".to_string()
            } else {
                error.clone()
            };
            self.status = format!("Could not remove {name}: {reason}");
            self.extensions[idx].failed = Some(reason);
            self.refresh(hwnd);
            return;
        }
        self.extensions[idx].installed = false;
        self.extensions[idx].failed = None;
        self.extensions[idx].installed_version.clear();
        self.extensions[idx].icon = None;
        self.extensions[idx].missing_server = None;
        if registry_id == "material-icon-theme" {
            self.icons = IconSet::new(self.dpi, self.zoom);
        }
        if self.active_color_theme.as_deref() == Some(registry_id.as_str()) {
            self.set_color_theme(hwnd, None);
        }
        // Its languages' servers stop.
        let running: Vec<LspLanguage> = self
            .lsp
            .iter()
            .map(|client| client.language())
            .filter(|language| {
                matches!(language, LspLanguage::Extension(_))
                    && languages.iter().any(|name| name == language.name())
            })
            .collect();
        for language in running {
            self.reset_language_client(language, None);
        }
        self.reload_extension_languages();
        self.forget_snippets();
        self.restart_tools();
        if remove_servers {
            // Its server is stopping; the program is deleted once
            // it has.
            std::thread::spawn(move || lightline::extensions::tool_download::remove(&servers));
        }
        self.status = match removed {
            Ok(()) => format!("{name} removed"),
            Err(error) => format!("{name} removed, but some files remain: {error}"),
        };
        self.refresh(hwnd);
    }

    /// Installs the extension at `idx`, or updates it when it's installed:
    /// the same staged download, checks, backup and swap either way.
    pub(super) fn start_extension_install(&mut self, hwnd: Win, idx: usize) {
        let ext = &mut self.extensions[idx];
        if ext.installing || ext.id == "prettier" {
            return;
        }
        ext.installing = true;
        ext.failed = None;
        let registry_id = ext.id.clone();
        let name = ext.name.clone();
        let pinned = ext.repository.clone();
        let status = if ext.installed {
            format!("Updating {name} to {}...", ext.version)
        } else {
            format!("Installing {name}...")
        };
        self.status = status;
        {
            let tx = self.worker_tx.clone();
            let worker_id = registry_id.clone();
            std::thread::spawn(move || {
                // The list's own pin needs no lookup; anything else is the
                // commit the Zed registry pins.
                let source = match pinned {
                    Some(pinned) => Ok(pinned),
                    None => lightline::extensions::zed_registry::resolve(&registry_id)
                        .map(|resolved| (resolved.git_url, resolved.commit, resolved.path)),
                };
                let outcome = source.and_then(|(git_url, commit, folder)| {
                    let dir = lightline::extensions::installer::install(
                        &registry_id,
                        &git_url,
                        &commit,
                        folder.as_deref(),
                    )?;
                    if lightline::extensions::language::is_language_extension(&dir) {
                        // Already validated before it was moved into place.
                        let names: Vec<String> =
                            lightline::extensions::language::language_configs(&dir)
                                .into_iter()
                                .map(|(_, config)| config.name)
                                .collect();
                        let servers = lightline::extensions::language::language_servers(&dir);
                        let setup = names.first().and_then(|name| {
                            lightline::extensions::language_servers::needs_download(name, &servers)
                        });
                        return Ok(ExtensionInstallKind::Languages {
                            names,
                            servers,
                            setup,
                        });
                    }
                    if lightline::extensions::zed_manifest::is_icon_theme(&dir) {
                        return Ok(ExtensionInstallKind::IconTheme);
                    }
                    if lightline::extensions::zed_manifest::is_color_theme(&dir) {
                        let Some(zed_theme) = lightline::color_theme::ZedColorTheme::load(&dir)
                        else {
                            return Err("its theme file could not be parsed".to_string());
                        };
                        return Ok(ExtensionInstallKind::ColorTheme(zed_theme.name));
                    }
                    if lightline::extensions::snippets::is_snippet_pack(&dir) {
                        use lightline::extensions::snippets;
                        return Ok(ExtensionInstallKind::Snippets {
                            count: snippets::validate(&dir)?,
                            languages: snippets::pack_languages(&dir),
                        });
                    }
                    let tools = lightline::extensions::tools::tools_of(&dir);
                    // A server LightLine can't start would only fail on
                    // every file it claims.
                    let known = tools.iter().any(|tool| {
                        lightline::extensions::language_servers::knows_server(&tool.server)
                    });
                    if !tools.is_empty() && !known {
                        let _ = lightline::extensions::installer::uninstall(&registry_id);
                        return Err(format!("{UNSUPPORTED}: LightLine can't start its program"));
                    }
                    if !tools.is_empty() {
                        return Ok(ExtensionInstallKind::Tools(
                            super::language_tools::installed_tools(&tools),
                        ));
                    }
                    // Not something LightLine can actually use yet
                    // (needs WASM execution) -- don't leave a dead,
                    // silently-half-installed entry behind.
                    let _ = lightline::extensions::installer::uninstall(&registry_id);
                    Err(format!(
                        "{UNSUPPORTED}: LightLine can use themes, snippets, checkers and \
                         Tree-sitter languages"
                    ))
                });
                tx.send(WorkerMessage::ZedExtensionInstalled(worker_id, outcome));
            });
            self.refresh(hwnd);
        }
    }

    /// Prettier isn't downloaded: Install looks for it and Turn Off is a
    /// preference.
    fn toggle_prettier(&mut self, hwnd: Win, idx: usize) {
        {
            if self.extensions[idx].installed {
                // Turning this off is just a preference flip: LightLine never
                // owned an install to undo, so there's nothing to uninstall.
                self.extensions[idx].installed = false;
                self.settings.prettier_enabled = false;
                self.status = match self.settings.save() {
                    Ok(()) => "Prettier formatting disabled".into(),
                    Err(error) => format!("Prettier formatting disabled (not saved: {error})"),
                };
                self.refresh(hwnd);
                return;
            }
            // Detect, don't install: LightLine doesn't own a Prettier install
            // to manage. The same lookup as formatting (the project's
            // node_modules, then PATH) decides whether it can be turned on.
            self.extensions[idx].installing = true;
            self.status = "Checking for Prettier...".into();
            let tx = self.worker_tx.clone();
            let near = self
                .doc()
                .path
                .clone()
                .or_else(|| self.workspace_root.as_ref().map(|root| root.join("_")));
            std::thread::spawn(move || {
                #[cfg(windows)]
                use std::os::windows::process::CommandExt;
                let prettier = near
                    .as_deref()
                    .and_then(lightline::formatter::prettier_for)
                    .or_else(|| workflow::resolve_command("prettier"));
                let found = prettier.is_some_and(|prettier| {
                    let mut cmd = std::process::Command::new(prettier);
                    cmd.arg("--version")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    #[cfg(windows)]
                    cmd.creation_flags(0x08000000);
                    cmd.status().is_ok_and(|status| status.success())
                });
                tx.send(WorkerMessage::ExtensionInstalled("prettier".into(), found));
            });
            self.refresh(hwnd);
        }
    }

    pub(super) fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub(super) fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    pub(super) fn doc(&self) -> &Document {
        &self.tab().document
    }
    pub(super) fn doc_mut(&mut self) -> &mut Document {
        &mut self.tab_mut().document
    }
    pub(super) fn view(&self) -> &EditorView {
        &self.tab().views[self.focused_pane]
    }
    pub(super) fn view_mut(&mut self) -> &mut EditorView {
        &mut self.tabs[self.active].views[self.focused_pane]
    }
    pub(super) fn tab_for_pane(&self, pane: usize) -> usize {
        if self.split_visible {
            self.pane_tabs[pane]
        } else {
            self.active
        }
    }
    pub(super) fn view_for_pane(&self, pane: usize) -> &EditorView {
        &self.tabs[self.tab_for_pane(pane)].views[pane]
    }
    pub(super) fn set_active_index(&mut self, index: usize) {
        self.active = index;
        self.pane_tabs[self.focused_pane] = index;
    }
    pub(super) fn focus_pane(&mut self, hwnd: Win, pane: usize) {
        if !self.split_visible || pane > 1 || pane == self.focused_pane {
            return;
        }
        self.auto_save_on_focus_change(hwnd, AutoSaveReason::TabSwitch);
        self.focused_pane = pane;
        self.active = self.pane_tabs[pane];
        self.show_active_tab(hwnd);
    }
    pub(super) fn toggle_split(&mut self, hwnd: Win) {
        if self.split_visible {
            let selected = self.pane_tabs[self.focused_pane];
            if self.focused_pane == 1 {
                self.tabs[selected].views[0] = self.tabs[selected].views[1].clone();
            }
            self.split_visible = false;
            self.divider_dragging = false;
            self.focused_pane = 0;
            self.pane_tabs = [selected, selected];
            self.active = selected;
            self.status = "Split closed".into();
        } else {
            if self.editor_right(hwnd) - self.editor_left() < self.scale(430) {
                self.status = "Widen the window to split the editor".into();
                hwnd.invalidate();
                return;
            }
            self.tabs[self.active].views[1] = self.tabs[self.active].views[0].clone();
            self.pane_tabs = [self.active, self.active];
            self.focused_pane = 0;
            self.split_visible = true;
            self.status = "Editor split into two panes".into();
        }
        self.cancel_transition(hwnd);
        self.show_active_tab(hwnd);
    }
    pub(super) fn ai_width(&self, rect: RECT) -> i32 {
        if !self.ai_assistant_visible {
            return 0;
        }
        // 420 px unless dragged; at most half the room, at least 260 px.
        let preferred = self
            .scale(self.ai_user_width.unwrap_or(AI_WIDTH))
            .min((rect.right - self.editor_left()) / 2)
            .max(self.scale(260));
        // Only the room the editor can spare, so in a narrow window the
        // panel narrows with it instead of running past the window's edge.
        let gap = self.chrome_gap();
        let spare = rect.right - gap - gap - self.editor_left() - self.scale(160);
        preferred.min(spare).max(0)
    }

    pub(super) fn editor_right(&self, hwnd: Win) -> i32 {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        let gap = self.chrome_gap();
        let total_right = rect.right - gap;
        if self.ai_assistant_visible {
            total_right - self.ai_width(rect) - gap
        } else {
            total_right
        }
    }

    pub(super) fn pane_divider(&self, hwnd: Win) -> i32 {
        let right = self.editor_right(hwnd);
        let width = (right - self.editor_left()).max(0);
        let minimum = self.scale(150).min(width / 2);
        self.editor_left()
            + ((width as f64 * self.split_ratio).round() as i32).clamp(minimum, width - minimum)
    }
    pub(super) fn split_divider_at(&self, hwnd: Win, x: i32, y: i32) -> bool {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        let bottom = if self.terminal_visible {
            self.terminal_top(hwnd)
        } else {
            rect.bottom - self.scale(STATUS)
        };
        self.split_visible
            && !self.welcome
            && !self.quick_open
            && !self.showing_diff()
            && y >= self.tab_strip_bottom()
            && y < bottom
            && (x - self.pane_divider(hwnd)).abs() <= self.scale(6)
    }
    pub(super) fn resize_split(&mut self, hwnd: Win, x: i32) {
        let right = self.editor_right(hwnd);
        let width = (right - self.editor_left()).max(1);
        let minimum = self.scale(150).min(width / 2);
        let offset = (x - self.editor_left()).clamp(minimum, width - minimum);
        self.split_ratio = offset as f64 / width as f64;
        hwnd.invalidate();
    }

    /// Dragging the AI Assistant panel's left edge to `x`.
    pub(super) fn resize_ai_panel(&mut self, hwnd: Win, x: i32) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        let right = rect.right - self.chrome_gap();
        let half = self.unscale((rect.right - self.editor_left()) / 2);
        let width = self
            .unscale((right - x).max(0))
            .clamp(AI_MIN_WIDTH, half.max(AI_MIN_WIDTH));
        self.ai_user_width = Some(width);
        hwnd.invalidate();
    }

    /// Whether `x` is on the AI Assistant panel's left edge, where it's
    /// dragged.
    pub(super) fn on_ai_edge(&self, hwnd: Win, x: i32) -> bool {
        self.ai_assistant_visible
            && !self.welcome
            && (x - (self.editor_right(hwnd) + self.chrome_gap() / 2)).abs() <= self.scale(4)
    }

    pub(super) fn resize_sidebar(&mut self, hwnd: Win, x: i32) {
        let width = self.unscale((x - self.scale(RAIL)).max(0)).clamp(140, 480);
        self.sidebar_width = width;
        self.sidebar_user_width = width;
        self.sidebar_from = width;
        self.sidebar_target = width;
        self.sidebar_started = None;
        hwnd.kill_timer(5);
        hwnd.invalidate();
    }

    pub(super) fn resize_terminal_panel(&mut self, hwnd: Win, y: i32) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        let max_height = self.unscale((rect.bottom - self.editor_top()).max(0));
        let height = self
            .unscale((rect.bottom - self.scale(STATUS) - y).max(0))
            .clamp(80, max_height.saturating_sub(80).max(80));
        self.terminal_height = height;
        self.resize_terminal_to_fit(hwnd);
        hwnd.invalidate();
    }
    pub(super) fn pane_left(&self, hwnd: Win, pane: usize) -> i32 {
        if self.split_visible && pane == 1 {
            self.pane_divider(hwnd)
        } else {
            self.editor_left()
        }
    }
    pub(super) fn pane_right(&self, hwnd: Win, pane: usize) -> i32 {
        if self.split_visible && pane == 0 {
            self.pane_divider(hwnd)
        } else {
            self.editor_right(hwnd)
        }
    }

    // The side panel, editor and terminal are drawn as cards floating on the
    // window background. These four are the single source of truth for that
    // geometry: painting and hit testing both derive from them, so a card can
    // never be drawn somewhere clicks do not follow.
    /// Where the side panel's own coordinates start, in the window: its
    /// header is drawn SIDE_SHIFT higher than the panel's top, so it shows
    /// as tall as the tab strip. Painting and clicks both use this.
    pub(super) fn side_origin(&self) -> i32 {
        self.chrome_top() - self.scale(SIDE_SHIFT)
    }

    pub(super) fn chrome_gap(&self) -> i32 {
        self.scale(CARD_GAP)
    }

    pub(super) fn chrome_top(&self) -> i32 {
        self.scale(WORKBENCH_HEADER)
    }

    pub(super) fn tab_strip_bottom(&self) -> i32 {
        self.chrome_top() + self.scale(TAB_HEIGHT)
    }

    // The command center is shared by painting and hit testing. Keeping it in
    // the tab chrome makes Quick Open discoverable without spending another
    // permanent row of vertical editor space.
    //
    // It's centred on the window, as Quick Open's list below it is, and
    // narrows (to 260 px) rather than leave the centre when the menu bar is
    // in the way. Only a window too narrow for that centres it between the
    // menu bar and the window buttons.
    pub(super) fn command_center_rect(&self, hwnd: Win) -> RECT {
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut client) };
        // Right of the menu bar (menu_bar.rs).
        let usable_left = self.menu_bar_right(hwnd) + self.scale(menu_bar::SEARCH_GAP);
        let usable_right = client.right - self.scale(46 * 3 + 16);
        let centre = client.right / 2;
        let half = self
            .scale(260)
            .min(centre - usable_left)
            .min(usable_right - centre);
        let (left, width) = if half >= self.scale(130) {
            (centre - half, half * 2)
        } else {
            let available = (usable_right - usable_left).max(0);
            let width = self
                .scale(520)
                .min((available - self.scale(32)).max(self.scale(260)));
            (usable_left + (available - width) / 2, width)
        };
        RECT {
            left,
            top: self.scale(4),
            right: left + width,
            bottom: self.scale(WORKBENCH_HEADER - 4),
        }
    }

    // Right edge of the side panel card, which is one gap left of the editor.
    pub(super) fn sidebar_right(&self) -> i32 {
        self.scale(RAIL + self.sidebar_width)
    }

    pub(super) fn editor_top(&self) -> i32 {
        self.chrome_top() + self.scale(TAB_HEIGHT + BREADCRUMB_HEIGHT + TOP)
    }

    pub(super) fn editor_left(&self) -> i32 {
        self.sidebar_right() + self.chrome_gap()
    }

    // The controls at the right end of a pane's breadcrumb row, measured here
    // rather than in the painter so the glyph and the pixel that reacts to a
    // click are derived from the same numbers. A control sized inside the paint
    // code is a control that can end up drawn where clicks never land.
    pub(super) fn pane_actions(&self, pane_right: i32) -> (RECT, RECT) {
        let top = self.tab_strip_bottom();
        let bottom = self.editor_top();
        let width = self.scale(24);
        let more = RECT {
            left: pane_right - width - self.scale(6),
            top,
            right: pane_right - self.scale(6),
            bottom,
        };
        let split = RECT {
            left: more.left - width,
            top,
            right: more.left,
            bottom,
        };
        (split, more)
    }

    // What the button at the right end of the tab strip does for the active
    // file: run it (Python, C/C++) or preview it beside itself (Markdown).
    pub(super) fn file_action(&self) -> Option<FileAction> {
        if self.welcome {
            return None;
        }
        // A preview beside its file keeps the file's button, which closes it.
        if self.tab().markdown.is_some() {
            return self.preview_beside().map(|_| FileAction::PreviewMarkdown);
        }
        if self.tab().read_only() {
            return None;
        }
        let doc = self.doc();
        if self.run_language().is_some() {
            Some(FileAction::Run)
        } else if doc
            .path
            .as_deref()
            .is_some_and(lightline::markdown::is_markdown_path)
        {
            Some(FileAction::PreviewMarkdown)
        } else {
            None
        }
    }

    // Where that button sits. Painting, clicks and the hover hint all use
    // this, so what is drawn is exactly what responds.
    pub(super) fn file_action_rect(&self, hwnd: Win) -> RECT {
        let right = self.editor_right(hwnd);
        RECT {
            left: right - self.scale(82),
            top: self.chrome_top(),
            right: right - self.scale(50),
            bottom: self.tab_strip_bottom(),
        }
    }

    pub(super) fn set_sidebar_visible(&mut self, hwnd: Win, visible: bool) {
        let target = if visible { self.sidebar_user_width } else { 0 };
        self.explorer_visible = visible;
        if self.sidebar_width == target || !self.motion() {
            self.sidebar_width = target;
            self.sidebar_target = target;
            self.sidebar_started = None;
            hwnd.kill_timer(5);
        } else {
            self.sidebar_from = self.sidebar_width;
            self.sidebar_target = target;
            self.sidebar_started = Some(Instant::now());
            hwnd.set_timer(5, 16);
        }
        hwnd.invalidate();
    }

    /// Shows or hides the side panel (Ctrl+B, the rail's ☰), keeping the
    /// view it shows.
    pub(super) fn toggle_sidebar(&mut self, hwnd: Win) {
        let visible = !self.explorer_visible;
        if !visible {
            // Typing goes back to the editor.
            self.panel_focus = false;
            self.search_input = false;
            self.extensions_search_active = false;
            self.settings_search_active = false;
            self.commit_focus = false;
        }
        self.set_sidebar_visible(hwnd, visible);
        self.show_active_tab(hwnd);
    }

    pub(super) fn toggle_side_view(&mut self, hwnd: Win, view: SideView) {
        if self.side_view == SideView::Search && view != SideView::Search {
            self.cancel_search();
        }
        // The commit box only exists in the source control view.
        self.commit_focus = false;
        self.terminal_focus = false;
        if view != SideView::Extensions {
            self.extensions_search_active = false;
        }
        self.settings_search_active = false;
        if self.side_view == view && self.explorer_visible {
            self.set_sidebar_visible(hwnd, false);
        } else {
            self.side_view = view;
            self.panel_focus = false;
            self.set_sidebar_visible(hwnd, true);
            if view == SideView::Extensions {
                self.ensure_zed_registry_loaded();
                if !self.extensions_scanned {
                    self.scan_installed_extensions();
                }
            }
        }
        self.show_active_tab(hwnd);
    }

    pub(super) fn advance_sidebar(&mut self, hwnd: Win) {
        let Some(started) = self.sidebar_started else {
            return;
        };
        let elapsed = (started.elapsed().as_secs_f32() * 1000.0 / super::motion::PANEL_MS).min(1.0);
        let ease = super::motion::ease_out(elapsed);
        self.sidebar_width = self.sidebar_from
            + ((self.sidebar_target - self.sidebar_from) as f32 * ease).round() as i32;
        let visible_tabs = self.visible_tab_count(hwnd);
        if self.active >= self.tab_first + visible_tabs {
            self.tab_first = self.active + 1 - visible_tabs;
        }
        if elapsed >= 1.0 {
            self.sidebar_width = self.sidebar_target;
            self.sidebar_started = None;
            hwnd.kill_timer(5);
        }
        hwnd.invalidate();
    }

    pub(super) fn toggle_ai_assistant(&mut self, hwnd: Win) {
        // An opened assistant takes the keyboard, as a chat box does.
        let opening = self.welcome || !self.ai_assistant_visible;
        if opening && self.ai_ready() {
            self.focus_ai_input();
            self.claude_offer_check(hwnd);
        } else {
            self.ai.focused = false;
        }
        if self.welcome {
            self.welcome = false;
            self.ai_assistant_visible = true;
            self.show_active_tab(hwnd);
            return;
        }
        self.ai_assistant_visible = !self.ai_assistant_visible;
        // Only the editor's width changed: keep the active tab in view and
        // resize the scrollbar, but leave Find/Replace and the rest of the
        // editor's state alone (show_active_tab would close them).
        self.clear_hover(hwnd);
        self.keep_active_tab_visible(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn code_left(&self, hwnd: Win) -> i32 {
        self.pane_left(hwnd, self.focused_pane) + self.scale(GUTTER + PAD)
    }

    pub(super) fn show_welcome(&mut self, hwnd: Win) {
        self.cancel_search();
        self.welcome = true;
        self.quick_open = false;
        self.search_input = false;
        self.panel_focus = false;
        self.terminal_focus = false;
        self.find_mode = false;
        self.update_title(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn new_file(&mut self, hwnd: Win) {
        self.cancel_search();
        let from_welcome = self.welcome;
        self.welcome = false;
        self.search_input = false;
        self.panel_focus = false;
        self.terminal_focus = false;
        self.close_diff();
        self.side_view = SideView::Files;
        if self.tab().is_placeholder() {
            // The hidden stand-in becomes the new file rather than staying
            // open, invisible, beside it.
            self.tab_mut().placeholder = false;
        } else if !from_welcome
            || self.tab().read_only()
            || self.doc().path.is_some()
            || self.doc().is_dirty()
            || !self.doc().line(0).is_empty()
        {
            if !from_welcome {
                self.start_transition(hwnd);
            }
            self.auto_save_on_focus_change(hwnd, AutoSaveReason::TabSwitch);
            self.tabs.push(Tab::new(Document::new()));
            self.set_active_index(self.tabs.len() - 1);
        }
        self.status = "New document".into();
        self.show_active_tab(hwnd);
    }

    // Tells the active tab's highlighter about the edit just recorded as the
    // document's last change. Callers only call this after a real change.
    pub(super) fn syntax_changed(&mut self) {
        let tab = &mut self.tabs[self.active];
        if let Some(syntax) = &mut tab.syntax {
            match tab.document.last_change() {
                Some(change) => syntax.edited(change),
                None => syntax.invalidate_from(0),
            }
        }
    }

    pub(super) fn advance_syntax(&mut self, hwnd: Win) {
        let target = (self.view().first_line + self.visible_lines(hwnd))
            .min(self.doc().line_count().saturating_sub(1));
        let tab = self.tab_mut();
        let pending = tab
            .syntax
            .as_mut()
            .is_some_and(|syntax| !syntax.advance_to(&tab.document, target, 2048));
        let recolored = tab
            .syntax
            .as_mut()
            .map_or(lightline::syntax::Recolored::Nothing, |syntax| {
                syntax.take_recolored()
            });
        if pending {
            hwnd.set_timer(2, 16);
        } else {
            hwnd.kill_timer(2);
        }

        // Only lines whose colors changed are redrawn: while a parse was
        // pending, every 16 ms poll redrew the whole editor.
        if recolored != lightline::syntax::Recolored::Nothing {
            self.syntax_epoch += 1;
        }
        // Brackets may have moved into or out of a string.
        let mut depths = self.tab().bracket_depths.borrow_mut();
        match recolored {
            lightline::syntax::Recolored::Nothing => {}
            lightline::syntax::Recolored::Lines(first, _) => depths.invalidate_from(first),
            lightline::syntax::Recolored::Unknown => depths.invalidate_from(0),
        }
        drop(depths);
        let panes = if self.split_visible { 0..2 } else { 0..1 };
        for pane in panes.filter(|&pane| self.tab_for_pane(pane) == self.active) {
            if recolored != lightline::syntax::Recolored::Nothing
                && let Some(strip) = self.minimap_rect(hwnd, pane)
            {
                hwnd.invalidate_rect(&strip);
            }
            let areas = match recolored {
                lightline::syntax::Recolored::Nothing => Vec::new(),
                lightline::syntax::Recolored::Lines(first, last) => {
                    self.rows_showing(hwnd, pane, &[(first, last)])
                }
                lightline::syntax::Recolored::Unknown => vec![self.editor_area(hwnd, false)],
            };
            for area in areas {
                hwnd.invalidate_rect(&area);
            }
        }
    }

    pub(super) fn tab_label(&self, index: usize) -> String {
        let tab = &self.tabs[index];
        if let Some(preview) = &tab.markdown {
            let name = preview.source.file_name().unwrap_or_default();
            return format!("Preview {}", name.to_string_lossy());
        }
        let doc = &tab.document;
        let name = doc
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        format!("{}{}", name, if doc.is_dirty() { " *" } else { "" })
    }

    pub(super) fn visible_tab_count(&self, hwnd: Win) -> usize {
        let right = self.editor_right(hwnd);
        ((right - self.editor_left() - self.scale(120)) / self.scale(TAB_WIDTH).max(1)).max(1)
            as usize
    }

    /// The file action button, if the tab strip has room for it after the
    /// tabs. The painter, the click handler and the hover hint all ask this,
    /// so a button that isn't drawn (e.g. while the Assistant narrows the
    /// editor) can't take clicks meant for a tab.
    pub(super) fn shown_file_action(&self, hwnd: Win) -> Option<FileAction> {
        let room = self.editor_left()
            + self.scale(TAB_WIDTH) * self.tabs.len().saturating_sub(self.tab_first) as i32
            + self.scale(12)
            < self.editor_right(hwnd) - self.scale(92);
        self.file_action().filter(|_| room)
    }

    pub(super) fn keep_active_tab_visible(&mut self, hwnd: Win) {
        let count = self.visible_tab_count(hwnd);
        if self.active < self.tab_first {
            self.tab_first = self.active;
        } else if self.active >= self.tab_first + count {
            self.tab_first = self.active + 1 - count;
        }
    }

    pub(super) fn show_active_tab(&mut self, hwnd: Win) {
        if !self.load_active_tab(hwnd) {
            // Its file is gone; closing it showed another tab.
            return;
        }
        self.clear_hover(hwnd);
        self.keep_active_tab_visible(hwnd);
        self.find_mode = false;
        self.replace_mode = false;
        self.dragging = false;
        self.update_title(hwnd);
        self.advance_syntax(hwnd);
        self.ensure_lsp(hwnd);
        self.refresh_active_git_diff();
        hwnd.invalidate();
    }

    pub(super) fn activate_tab(&mut self, hwnd: Win, index: usize) {
        if index < self.tabs.len() {
            self.terminal_focus = false;
            self.problem_focus = false;
            if index != self.active {
                self.auto_save_on_focus_change(hwnd, AutoSaveReason::TabSwitch);
                self.start_transition(hwnd);
            }
            // The side panel keeps its view: switching to Explorer here made
            // opening a search result or a changed file (when already open)
            // swap the whole panel and throw away the search.
            self.close_diff();
            self.search_input = false;
            self.extensions_search_active = false;
            self.settings_search_active = false;
            self.panel_focus = false;
            self.set_active_index(index);
            self.show_active_tab(hwnd);
            self.git_history_follow_tab();
        }
    }

    pub(super) fn same_path(a: &Path, b: &Path) -> bool {
        let absolute = |path: &Path| {
            std::fs::canonicalize(path)
                .or_else(|_| {
                    let parent = path.parent().unwrap_or_else(|| Path::new("."));
                    std::fs::canonicalize(parent)
                        .map(|p| p.join(path.file_name().unwrap_or_default()))
                })
                .unwrap_or_else(|_| path.to_path_buf())
                .to_string_lossy()
                .to_lowercase()
        };
        absolute(a) == absolute(b)
    }

    pub(super) fn close_tab(&mut self, hwnd: Win, index: usize) {
        // A Markdown preview beside its file closes like the preview button
        // does: the split goes too, instead of showing the file twice.
        if self.preview_pane_beside_source(index) {
            self.close_markdown_preview(hwnd, index);
            self.save_session();
            return;
        }
        // Shown first so a save prompt names the right file. A tab whose file
        // was never read has nothing to save, and isn't read just to close.
        if !self.tabs.get(index).is_some_and(|tab| tab.unloaded) {
            self.activate_tab(hwnd, index);
            let doc = self.doc().id();
            if self.ask_to_save(hwnd, Then::CloseTab { index, doc }) {
                return;
            }
        }
        self.remove_tab(hwnd, index);
    }

    /// Save changes? was answered for closing the tab at `index`, showing
    /// document `doc`: Yes saves, then closes it if the save went through;
    /// No closes it; Cancel keeps it.
    pub(super) fn close_tab_answered(&mut self, hwnd: Win, answer: isize, index: usize, doc: u64) {
        // Found again by its document, in case an earlier answer moved it.
        let Some(index) = (self
            .tabs
            .get(index)
            .is_some_and(|tab| tab.document.id() == doc))
        .then_some(index)
        .or_else(|| self.tabs.iter().position(|tab| tab.document.id() == doc)) else {
            return;
        };
        if answer == dialog::DLG_YES {
            self.activate_tab(hwnd, index);
            // Saved after File changed on disk: closed then, as for No.
            let after: AfterSave =
                Box::new(move |app, hwnd| app.close_tab_answered(hwnd, dialog::DLG_NO, index, doc));
            if !self.save_then(hwnd, after) {
                return;
            }
        } else if answer != dialog::DLG_NO {
            return;
        }
        self.remove_tab(hwnd, index);
    }

    // Closes the tab at `index` without asking.
    fn remove_tab(&mut self, hwnd: Win, index: usize) {
        if let Some(path) = self.tabs.get(index).and_then(|t| t.document.path.clone())
            && let Some(watcher) = &self.watcher
        {
            watcher.unwatch_file(path);
        }
        self.close_lsp_tab(index);
        self.close_tools(index);
        self.start_transition(hwnd);
        let was_shown = self.pane_tabs.contains(&index);
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            if self.workspace_root.is_none() {
                self.welcome = true;
            }
            self.tabs.push(Tab::placeholder());
            self.pane_tabs = [0, 0];
        } else {
            for tab in &mut self.pane_tabs {
                *tab = tab_index_after_close(*tab, index, self.tabs.len());
            }
        }
        // Closing a pane's tab can leave both panes on the same tab; one pane
        // is enough then. (Two panes on one file by choice stay split.)
        if was_shown && self.split_visible && self.pane_tabs[0] == self.pane_tabs[1] {
            let shown = self.pane_tabs[0];
            if self.focused_pane == 1 {
                self.tabs[shown].views[0] = self.tabs[shown].views[1].clone();
            }
            self.split_visible = false;
            self.divider_dragging = false;
            self.focused_pane = 0;
        }
        self.active = self.pane_tabs[self.focused_pane];
        self.status = "Ready".into();
        self.show_active_tab(hwnd);
        self.save_session();
    }

    /// Before the window closes (or the workspace does, `closing`): asks
    /// Save changes? for each unsaved tab, in turn. True when there was
    /// nothing to ask, so closing goes on now; otherwise `closing_answered`
    /// goes on once every tab is answered, or stops at Cancel.
    pub(super) fn can_close_window(&mut self, hwnd: Win, closing: Closing) -> bool {
        // A file still being written is finished first: the process must not
        // end halfway through, and the tabs' unsaved state is only known then.
        self.finish_background_save(hwnd);
        self.close_from(hwnd, closing, 0, Vec::new())
    }

    // Asks about the first unsaved tab from `from` on; with none left, puts
    // away the unsaved text of the `discarded` tabs and answers true.
    fn close_from(
        &mut self,
        hwnd: Win,
        closing: Closing,
        from: usize,
        mut discarded: Vec<usize>,
    ) -> bool {
        for index in from..self.tabs.len() {
            if !self.tabs[index].document.is_dirty() {
                continue;
            }
            self.activate_tab(hwnd, index);
            // Showing it can save it (auto-save on focus change saves every
            // unsaved tab), and then there's nothing to ask: on to the next.
            if !self.needs_save_prompt(hwnd) {
                continue;
            }
            let then = Then::Closing {
                closing,
                index,
                discarded: std::mem::take(&mut discarded),
            };
            self.ask_save_changes(hwnd, then);
            return false;
        }
        for index in discarded {
            let path = self.tabs[index].document.path.clone();
            self.tabs[index] = path
                .filter(|p| p.is_file())
                .map(|p| Tab::unloaded(p, [EditorView::default(), EditorView::default()]))
                .unwrap_or_else(Tab::placeholder);
        }
        true
    }

    /// Save changes? was answered for the tab at `index` while closing:
    /// Yes saves it, No leaves its edits to be put away, and either goes on
    /// to the next tab; Cancel, or a save that didn't go through, stops.
    pub(super) fn closing_answered(
        &mut self,
        hwnd: Win,
        answer: isize,
        closing: Closing,
        index: usize,
        mut discarded: Vec<usize>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        if answer == dialog::DLG_YES {
            self.activate_tab(hwnd, index);
            // Saved after File changed on disk: closing goes on then, as
            // for No (the tab is saved, so it isn't put away).
            let rest = discarded.clone();
            let after: AfterSave = Box::new(move |app, hwnd| {
                app.closing_answered(hwnd, dialog::DLG_NO, closing, index, rest)
            });
            if !self.save_then(hwnd, after) {
                return;
            }
        } else if answer != dialog::DLG_NO {
            return;
        }
        if self.tabs[index].document.is_dirty() {
            discarded.push(index);
        }
        if !self.close_from(hwnd, closing, index + 1, discarded) {
            return;
        }
        match closing {
            // Closed by its own handler, which saves the session first. If
            // a dialog opens before that WM_CLOSE arrives, it's dropped and
            // the flag cleared (ask.rs), so a later close asks again.
            Closing::Window => {
                self.close_confirmed = true;
                unsafe { PostMessageW(hwnd.0, WM_CLOSE, 0, 0) };
            }
            Closing::Workspace => self.clear_workspace(hwnd),
        }
    }

    pub(super) fn scale(&self, pixels: i32) -> i32 {
        scaled(pixels, self.dpi, self.zoom)
    }

    // Approximate inverse of `scale`, for turning a live drag position back
    // into the logical pixels layout fields are stored in. Only used for
    // interactive resize feedback, where sub-pixel drift is not visible.
    pub(super) fn unscale(&self, pixels: i32) -> i32 {
        let denom = (self.dpi as i64 * self.zoom as i64).max(1);
        ((pixels as i64 * 9600) / denom) as i32
    }

    pub(super) fn set_dpi(&mut self, dpi: u32) {
        let dpi = dpi.max(96);
        if dpi == self.dpi {
            return;
        }
        self.set_metrics(dpi, self.zoom);
    }

    pub(super) fn set_zoom(&mut self, hwnd: Win, zoom: i32) {
        let zoom = zoom.clamp(60, 200);
        if zoom == self.zoom {
            return;
        }
        self.set_metrics(self.dpi, zoom);
        self.transition = None;
        hwnd.kill_timer(3);
        let count = self.visible_tab_count(hwnd);
        if self.active >= self.tab_first + count {
            self.tab_first = self.active + 1 - count;
        }
        self.status = format!("Zoom: {}%", self.zoom);
        self.keep_cursor_visible(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn set_metrics(&mut self, dpi: u32, zoom: i32) {
        let font = Self::font_for_dpi(dpi, zoom, &self.settings);
        let ui_font = Self::ui_font_for_dpi(dpi, zoom);
        let small_font = Self::small_font_for_dpi(dpi, zoom);
        let brand_font = Self::brand_font_for_dpi(dpi, zoom);
        let title_font = Self::title_font_for_dpi(dpi, zoom);
        let semibold_font = Self::semibold_font_for_dpi(dpi, zoom);
        let heading_font = Self::heading_font_for_dpi(dpi, zoom);
        // All or nothing: a partial swap would leave the app drawing with a
        // mix of old and new metrics, so drop everything and keep the old set.
        let created = [
            font,
            ui_font,
            small_font,
            brand_font,
            title_font,
            semibold_font,
            heading_font,
        ];
        if created.iter().any(|handle| handle.is_null()) {
            for handle in created {
                if !handle.is_null() {
                    unsafe {
                        DeleteObject(handle);
                    }
                }
            }
            return;
        }
        unsafe {
            DeleteObject(self.font);
            DeleteObject(self.ui_font);
            DeleteObject(self.small_font);
            DeleteObject(self.brand_font);
            DeleteObject(self.title_font);
            DeleteObject(self.semibold_font);
            DeleteObject(self.heading_font);
        }
        self.line_height = Self::measured_line_height(font, dpi, zoom);
        self.char_width = Self::measured_char_width(font, dpi, zoom);
        self.font = font;
        // The symbol font is made at the terminal font's height.
        self.reset_terminal_symbol_font();
        self.ui_font = ui_font;
        self.small_font = small_font;
        self.brand_font = brand_font;
        self.title_font = title_font;
        self.semibold_font = semibold_font;
        self.heading_font = heading_font;
        self.icons = IconSet::new(dpi, zoom);
        self.dpi = dpi;
        self.zoom = zoom;
    }

    pub(super) fn start_transition(&mut self, hwnd: Win) {
        if self.split_visible {
            return;
        }
        let Some(backbuffer) = &self.backbuffer else {
            return;
        };
        let left = self.editor_left();
        let top = self.editor_top();
        let width = backbuffer.width - left;
        let height = backbuffer.height - self.scale(STATUS) - top;
        let dc = unsafe { GetDC(hwnd.0) };
        let snapshot = Surface::new(dc, width, height);
        unsafe { ReleaseDC(hwnd.0, dc) };
        let Some(snapshot) = snapshot else { return };
        unsafe {
            BitBlt(
                snapshot.dc,
                0,
                0,
                snapshot.width,
                snapshot.height,
                backbuffer.dc,
                left,
                top,
                SRCCOPY,
            );
            hwnd.set_timer(3, 16);
        }
        self.transition = Some(Transition {
            previous_frame: snapshot,
            started: Instant::now(),
            left,
            top,
        });
    }

    pub(super) fn cancel_transition(&mut self, hwnd: Win) {
        if self.transition.take().is_some() {
            hwnd.kill_timer(3);
            hwnd.invalidate();
        }
    }

    pub(super) fn visible_lines(&self, hwnd: Win) -> usize {
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(hwnd.0, &mut rect);
        }
        ((rect.bottom - rect.top - self.editor_top() - self.scale(STATUS) - self.terminal_panel())
            .max(1)
            / self.line_height)
            .max(1) as usize
    }

    /// `pane`'s scrollbar, as VS Code draws it: the track down the right edge
    /// of its code, and the slider in it, sized to the share of the file on
    /// screen. None for panes that aren't code (images, Markdown previews,
    /// the diff view) and for one-line files. It counts lines as scrolling
    /// does: a folded block is one, and so is a wrapped line.
    pub(super) fn scrollbar(&self, hwnd: Win, pane: usize) -> Option<(RECT, RECT)> {
        let tab = &self.tabs[self.tab_for_pane(pane)];
        if self.welcome
            || tab.image.is_some()
            || tab.markdown.is_some()
            || tab.is_placeholder()
            || self.showing_diff()
        {
            return None;
        }
        let last = tab.document.visible_line_count().saturating_sub(1);
        let right = self.pane_right(hwnd, pane);
        let track = RECT {
            left: right - self.scale(SCROLLBAR),
            top: self.editor_top(),
            right,
            bottom: self.editor_area(hwnd, false).bottom,
        };
        let height = track.bottom - track.top;
        if last == 0 || height <= 0 {
            return None;
        }
        // The last line can scroll up to the top, so the file takes a page
        // more than its own length.
        let page = self.visible_lines(hwnd);
        let length = ((height as usize * page / (last + page)) as i32)
            .clamp(self.scale(20).min(height), height);
        let top_index = tab
            .document
            .visual_index(self.view_top(hwnd, pane).0)
            .min(last);
        let top = track.top + ((height - length) as usize * top_index / last) as i32;
        Some((
            track,
            RECT {
                top,
                bottom: top + length,
                ..track
            },
        ))
    }
    /// The code pane whose scrollbar is at (`x`, `y`).
    pub(super) fn scrollbar_at(&self, hwnd: Win, x: i32, y: i32) -> Option<usize> {
        if self.quick_open {
            return None;
        }
        (0..if self.split_visible { 2 } else { 1 }).find(|&pane| {
            self.scrollbar(hwnd, pane).is_some_and(|(track, _)| {
                x >= track.left && x < track.right && y >= track.top && y < track.bottom
            })
        })
    }

    pub(super) fn invalidate_scrollbar(&self, hwnd: Win, pane: usize) {
        if let Some((track, _)) = self.scrollbar(hwnd, pane) {
            hwnd.invalidate_rect(&track);
        }
    }

    /// Lights up the scrollbar of the pane under the mouse, if any, and asks
    /// to hear when the mouse leaves the window, which would leave it lit.
    pub(super) fn set_scrollbar_hover(&mut self, hwnd: Win, pane: Option<usize>) {
        if pane == self.scrollbar_hover {
            return;
        }
        for pane in [self.scrollbar_hover, pane].into_iter().flatten() {
            self.invalidate_scrollbar(hwnd, pane);
        }
        self.scrollbar_hover = pane;
        if pane.is_some() {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd.0,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut leave) };
        }
    }

    /// A press at `y` on the focused pane's scrollbar. On the slider it
    /// starts a drag; on the track it first jumps there, the slider centered
    /// under the mouse, as in VS Code, then follows the mouse the same way.
    pub(super) fn scrollbar_press(&mut self, hwnd: Win, y: i32) {
        let pane = self.focused_pane;
        let Some((track, slider)) = self.scrollbar(hwnd, pane) else {
            return;
        };
        let mut index = self.doc().visual_index(self.view_top(hwnd, pane).0);
        if y < slider.top || y >= slider.bottom {
            let length = slider.bottom - slider.top;
            let room = (track.bottom - track.top - length).max(1);
            let offset = (y - length / 2 - track.top).clamp(0, room) as usize;
            let last = self.doc().visible_line_count().saturating_sub(1);
            index = (offset * last + room as usize / 2) / room as usize;
            self.scroll_to_index(hwnd, index);
        }
        self.scrollbar_grab = Some((y, index));
        unsafe { SetCapture(hwnd.0) };
        self.invalidate_scrollbar(hwnd, pane);
    }

    /// While the slider is held: scrolls by as many lines as the mouse has
    /// moved it since the press, so grabbing it never moves the view.
    pub(super) fn scrollbar_drag(&mut self, hwnd: Win, y: i32) {
        let Some((from_y, from_index)) = self.scrollbar_grab else {
            return;
        };
        let Some((track, slider)) = self.scrollbar(hwnd, self.focused_pane) else {
            return;
        };
        let room = (track.bottom - track.top - (slider.bottom - slider.top)).max(1) as i64;
        let last = self.doc().visible_line_count().saturating_sub(1) as i64;
        let moved = (y - from_y) as i64 * last / room;
        self.scroll_to_index(hwnd, (from_index as i64 + moved).clamp(0, last) as usize);
    }

    /// Scrolls the focused pane so the `index`th visible line is at the top,
    /// redrawing only that pane: the caret, and so the status bar, stay put.
    pub(super) fn scroll_to_index(&mut self, hwnd: Win, index: usize) {
        let pane = self.focused_pane;
        let top = (self.doc().line_at_visual_index(index), 0);
        if top == self.view_top(hwnd, pane) {
            return;
        }
        self.set_view_top(top);
        let area = RECT {
            left: self.pane_left(hwnd, pane),
            right: self.pane_right(hwnd, pane),
            ..self.editor_area(hwnd, false)
        };
        hwnd.invalidate_rect(&area);
    }

    pub(super) fn keep_cursor_visible(&mut self, hwnd: Win) {
        // A minimized window has no rows; scrolling the caret into that view
        // would leave the editor scrolled to the caret line after restoring.
        if unsafe { IsIconic(hwnd.0) } != 0 {
            return;
        }
        let visible = self.visible_lines(hwnd);
        let line = self.view().cursor.line;
        // The caret must never sit inside collapsed text, whatever moved it
        // there (search, go to definition, undo): open the folds around it.
        let anchor = self.view().selection_anchor;
        let doc = self.doc_mut();
        doc.unfold_to_reveal(line);
        if let Some(anchor) = anchor {
            doc.unfold_to_reveal(anchor.line);
        }
        // Screen rows, not lines: with word wrap one line can take several,
        // and folded lines take none.
        let pane = self.focused_pane;
        let top = self.view_top(hwnd, pane);
        let cursor = self.doc().clamp(self.view().cursor);
        let caret = (line, self.line_rows(hwnd, pane, line).row_of(cursor.byte));
        if caret < top {
            self.set_view_top(caret);
        } else if self.locate(hwnd, pane, cursor, visible - 1).is_none() {
            // Scroll so the caret is on the last row.
            let top = self.step_rows(hwnd, pane, caret, 1 - visible as isize);
            self.set_view_top(top);
        } else {
            self.set_view_top(top);
        }
        // And sideways, when a line is wider than the pane (hscroll.rs).
        self.reveal_caret_x(hwnd, pane);
        self.caret_on = true;
        hwnd.invalidate();
    }

    pub(super) fn update_title(&self, hwnd: Win) {
        let title = if self.welcome || self.tab().is_placeholder() {
            "LightLine".to_string()
        } else {
            format!("{} — LightLine IDE", self.tab_label(self.active))
        };
        let mut shown = self.title_shown.borrow_mut();
        if *shown != title {
            unsafe { SetWindowTextW(hwnd.0, wide(&title).as_ptr()) };
            *shown = title;
        }
    }

    pub(super) fn refresh(&mut self, hwnd: Win) {
        self.update_title(hwnd);
        self.keep_cursor_visible(hwnd);
        self.advance_syntax(hwnd);
    }

    /// Lists the installed languages again after an extension is installed
    /// or removed, so open files they now claim (or no longer do) change
    /// colors.
    pub(super) fn reload_extension_languages(&mut self) {
        lightline::extensions::language::reload();
        for tab in &mut self.tabs {
            // A language chosen for a file follows its reinstall, and goes
            // with its removal.
            if let Some(chosen) = &tab.extension_choice {
                tab.extension_choice = lightline::extensions::language::by_name(&chosen.name);
            }
            tab.update_syntax_language();
        }
    }

    pub(super) fn selection_range(&self) -> Option<(Pos, Pos)> {
        let anchor = self.view().selection_anchor?;
        let cursor = self.view().cursor;
        if anchor == cursor {
            None
        } else if anchor < cursor {
            Some((anchor, cursor))
        } else {
            Some((cursor, anchor))
        }
    }

    pub(super) fn move_cursor(&mut self, pos: Pos, extend: bool) {
        self.drop_extra_carets();
        let cursor = self.view().cursor;
        if extend {
            self.view_mut().selection_anchor.get_or_insert(cursor);
        } else {
            self.view_mut().selection_anchor = None;
        }
        let pos = self.doc().grapheme_position(pos);
        if pos != cursor {
            self.ghost_text = None;
            self.ghost_cancel.store(true, Ordering::Relaxed);
        }
        self.view_mut().cursor = pos;
    }

    pub(super) fn replace_selection(&mut self, text: &str) {
        let (start, end) = self
            .selection_range()
            .unwrap_or((self.view().cursor, self.view().cursor));
        self.replace_range(start, end, text);
        self.view_mut().selection_anchor = None;
    }

    pub(super) fn replace_range(&mut self, start: Pos, end: Pos, text: &str) {
        // The single choke point every edit path (typing, backspace, delete,
        // paste, cut) goes through. A generated preview tab (image or hex dump)
        // holds a placeholder document that must never be written to disk as if
        // it were real content, so refuse to touch it here rather than trusting
        // every caller to check first.
        if self.tab().read_only() || self.tab().is_placeholder() {
            return;
        }
        if !self.multi_editing {
            self.drop_extra_carets();
        }
        self.ghost_text = None;
        self.ghost_cancel.store(true, Ordering::Relaxed);

        let lines_before = self.doc().line_count();
        let serial_before = self.doc().change_serial();
        let cursor = self.doc_mut().replace(start, end, text);
        let delta = self.doc().line_count() as isize - lines_before as isize;
        self.shift_gutter_marks(start.line, end.line, delta);
        self.schedule_gutter_diff();
        self.schedule_auto_save();
        // A no-op replace records no change, and replaying the previous one
        // would move the highlighter's colors a second time.
        if self.doc().change_serial() != serial_before {
            self.syntax_changed();
            self.shift_snippet(start, end, cursor);
        }
        self.view_mut().cursor = cursor;
        self.revalidate_other_view(Some((start, end, cursor)));
        self.sync_lsp_edit();
        self.hover_target = None;
        self.hover_card = None;
    }

    /// Ctrl+Z, or Ctrl+Y with `redo`: one step, or every edit of a group
    /// (a rename's places in this file) one by one, so the highlighter and
    /// the language server follow each.
    pub(super) fn undo_or_redo(&mut self, redo: bool) {
        self.drop_extra_carets();
        self.snippet = None;
        self.view_mut().selection_anchor = None;
        loop {
            let lines_before = self.doc().line_count();
            let applied = if redo {
                self.doc_mut().redo()
            } else {
                self.doc_mut().undo()
            };
            let Some((cursor, line)) = applied else {
                return;
            };
            self.view_mut().cursor = cursor;
            self.syntax_changed();
            self.revalidate_other_view(None);
            self.sync_lsp_edit();
            // Undo/redo report only the first changed line; a removal
            // spanned `-delta` lines below it.
            let delta = self.doc().line_count() as isize - lines_before as isize;
            self.shift_gutter_marks(line, line + (-delta).max(0) as usize, delta);
            self.schedule_gutter_diff();
            self.schedule_auto_save();
            let more = if redo {
                self.doc().redo_continues()
            } else {
                self.doc().undo_continues()
            };
            if !more {
                return;
            }
        }
    }

    pub(super) fn revalidate_other_view(&mut self, edit: Option<(Pos, Pos, Pos)>) {
        if !self.split_visible || self.pane_tabs[1 - self.focused_pane] != self.active {
            return;
        }
        let other = 1 - self.focused_pane;
        let tab = &mut self.tabs[self.active];
        let old = tab.views[other].clone();
        let cursor = edit.map_or(old.cursor, |(start, end, inserted)| {
            remap_position(old.cursor, start, end, inserted)
        });
        let anchor = old.selection_anchor.map(|anchor| {
            edit.map_or(anchor, |(start, end, inserted)| {
                remap_position(anchor, start, end, inserted)
            })
        });
        tab.views[other].cursor = tab.document.clamp(cursor);
        tab.views[other].selection_anchor = anchor.map(|pos| tab.document.clamp(pos));
        tab.views[other].first_line = edit
            .map_or(old.first_line, |(start, end, inserted)| {
                if old.first_line > end.line {
                    old.first_line
                        .saturating_add(inserted.line.saturating_sub(end.line))
                        .saturating_sub(end.line.saturating_sub(inserted.line))
                } else if old.first_line >= start.line {
                    inserted.line
                } else {
                    old.first_line
                }
            })
            .min(tab.document.line_count().saturating_sub(1));
    }

    pub(super) fn copy_selection(&mut self, hwnd: Win) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        let text = self.doc().text_range(start, end);
        match clipboard::copy(hwnd.0, &text) {
            Ok(()) => {
                self.status = "Copied selection".into();
                true
            }
            Err(error) => {
                self.error(hwnd, &error);
                false
            }
        }
    }

    /// The find box's text with its options; Err when it isn't a valid
    /// regular expression.
    pub(super) fn find_matcher(&self) -> Result<Matcher, String> {
        Matcher::new(&self.find_query, self.find_options)
    }

    pub(super) fn find(&mut self, hwnd: Win, forward: bool) {
        if self.find_query.is_empty() {
            if !self.find_mode {
                self.status = "Find: enter a query with Ctrl+F".into();
            }
            self.refresh(hwnd);
            return;
        }
        let matcher = match self.find_matcher() {
            Ok(matcher) => matcher,
            Err(error) => {
                self.status = error;
                self.refresh(hwnd);
                return;
            }
        };
        let match_at = if forward {
            self.doc().find_next(self.view().cursor, &matcher)
        } else {
            let origin = self
                .selection_range()
                .map(|(start, _)| start)
                .unwrap_or(self.view().cursor);
            self.doc().find_previous(origin, &matcher)
        };
        if let Some((start, end)) = match_at {
            self.view_mut().selection_anchor = Some(start);
            self.view_mut().cursor = end;
            self.find_origin = start;
            // The find box shows the count; F3 with the box closed has only
            // the status bar.
            if !self.find_mode {
                self.status = format!("Found: {}", self.find_query);
            }
        } else if !self.find_mode {
            self.status = format!("Not found: {}", self.find_query);
        }
        self.update_find_position();
        self.refresh(hwnd);
        hwnd.invalidate();
    }

    pub(super) fn replace_next(&mut self, hwnd: Win) {
        if self.find_query.is_empty() {
            self.status = "Find & Replace: enter search term".into();
            self.refresh(hwnd);
            return;
        }
        // The selection is replaced when it's exactly a match (the text
        // around it still counts for Whole Word and the pattern).
        if let (Ok(matcher), Some((start, end))) = (self.find_matcher(), self.selection_range())
            && start.line == end.line
        {
            let line = self.doc().line(start.line);
            if matcher.find_at(line, start.byte) == Some((start.byte, end.byte)) {
                let replacement =
                    matcher.replacement(line, start.byte, end.byte, &self.replace_query);
                self.replace_selection(&replacement);
            }
        }
        self.find(hwnd, true);
    }

    pub(super) fn replace_all(&mut self, hwnd: Win) {
        if self.find_query.is_empty() {
            self.status = "Find & Replace: enter search term".into();
            self.refresh(hwnd);
            return;
        }
        let matcher = match self.find_matcher() {
            Ok(matcher) => matcher,
            Err(error) => {
                self.status = error;
                self.refresh(hwnd);
                return;
            }
        };
        let count = match replace_all_edit(self.doc(), &matcher, &self.replace_query) {
            Some((start, end, text, count)) => {
                // One edit: one undo step and one language-server change.
                self.replace_range(start, end, &text);
                self.view_mut().selection_anchor = None;
                count
            }
            None => 0,
        };
        self.status = format!("Replaced {} occurrence(s) of '{}'", count, self.find_query);
        self.update_find_count();
        self.refresh(hwnd);
        hwnd.invalidate();
    }

    // Replaces tab `index`'s text with its file's, dropping unsaved edits
    // and undo history. False if the file can't be read.
    pub(super) fn reload_tab_from_disk(&mut self, hwnd: Win, index: usize) -> bool {
        let Some(path) = self.tabs[index].document.path.clone() else {
            return false;
        };
        let Ok(document) = Document::open(path) else {
            return false;
        };
        let visible = self.visible_lines(hwnd);
        let tab = &mut self.tabs[index];
        tab.document = document;
        // The new text can be shorter: keep every cursor, selection and
        // scroll inside it.
        let last_line = tab.document.line_count().saturating_sub(1);
        let last_page = last_line.saturating_sub(visible.saturating_sub(1));
        for view in &mut tab.views {
            view.cursor = tab.document.clamp(view.cursor);
            view.selection_anchor = view
                .selection_anchor
                .map(|anchor| tab.document.clamp(anchor));
            view.first_line = view.first_line.min(last_page);
        }
        if let Some(syntax) = &mut tab.syntax {
            syntax.invalidate_from(0);
        }
        // The language server still holds the old text, and later edits are
        // sent as changes to it: reopen the file with its new text. A
        // background tab reopens when it is next shown (ensure_lsp).
        self.close_lsp_tab(index);
        self.close_tools(index);
        self.tabs[index].diagnostics.clear();
        if index == self.active {
            self.ensure_lsp(hwnd);
        }
        for preview in self.tabs.iter().filter_map(|tab| tab.markdown.as_ref()) {
            preview.invalidate();
        }
        // The buffer was replaced without replace_range, so the gutter marks
        // are recomputed here.
        self.schedule_gutter_diff();
        true
    }

    pub(super) fn poll_watcher(&mut self, hwnd: Win) {
        let Some(watcher) = &self.watcher else {
            return;
        };
        let events = watcher.poll();
        if events.is_empty() {
            return;
        }
        let mut needs_refresh = false;
        let mut git_changed = false;
        for event in events {
            match event {
                lightline::watcher::WatchEvent::FileChanged(path)
                    if self.git_watch_files.contains(&path) =>
                {
                    git_changed = true;
                }
                lightline::watcher::WatchEvent::FileChanged(path)
                    if path.file_name().is_some_and(|name| {
                        name.eq_ignore_ascii_case(lightline::editorconfig::FILE_NAME)
                    }) && !self.tabs.iter().any(|tab| {
                        tab.document
                            .path
                            .as_deref()
                            .is_some_and(|p| Self::same_path(p, &path))
                    }) =>
                {
                    self.forget_editorconfig();
                    needs_refresh = true;
                }
                lightline::watcher::WatchEvent::FileChanged(path) => {
                    if path.file_name().is_some_and(|name| {
                        name.eq_ignore_ascii_case(lightline::editorconfig::FILE_NAME)
                    }) {
                        self.forget_editorconfig();
                    }
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    // A tab not read yet reads the latest file when shown.
                    // LightLine's own save fires this event too; reloading
                    // then would wipe the undo history and the save's status.
                    // A save still on its worker hasn't recorded the file's
                    // new time and size yet, so its own write is skipped too.
                    let changed: Vec<usize> = (0..self.tabs.len())
                        .filter(|&index| {
                            let tab = &self.tabs[index];
                            !tab.unloaded
                                && !self.saving_in_background(tab.document.id())
                                && tab
                                    .document
                                    .path
                                    .as_deref()
                                    .is_some_and(|p| Self::same_path(p, &path))
                                && !tab.document.disk_matches_last_save()
                        })
                        .collect();
                    for index in changed {
                        if !self.tabs[index].document.is_dirty() {
                            if self.reload_tab_from_disk(hwnd, index) {
                                self.status = format!("Reloaded: {name}");
                            }
                        } else {
                            self.status = format!(
                                "{name} changed on disk; your unsaved edits are kept, and \
                                 saving asks which to keep"
                            );
                        }
                        needs_refresh = true;
                    }
                }
                lightline::watcher::WatchEvent::DirectoryChanged(dir) => {
                    // It may have gained or lost an .editorconfig or a
                    // .gitignore.
                    self.forget_editorconfig();
                    self.path_rules.clear();
                    self.directory_cache.remove(&dir);
                    self.directory_requests.remove(&dir);
                    if self.workspace_root.as_ref() == Some(&dir)
                        || self.expanded_dirs.contains(&dir)
                    {
                        self.load_directory(&dir);
                    }
                    needs_refresh = true;
                }
            }
        }
        if needs_refresh {
            self.backbuffer = None;
            hwnd.invalidate();
        }
        // Something outside LightLine's own Git actions (which refresh when
        // they finish) staged, committed or checked out -- e.g. in the
        // built-in terminal, where the window never loses focus.
        if git_changed && !self.git_busy {
            self.refresh_git();
        }
    }

    /// Gutter change marks for the visible file, read with `git diff HEAD`.
    /// This runs on the worker channel: doing it inline spawned two Git
    /// processes per repaint, and repaints follow every keystroke.
    pub(super) fn refresh_active_git_diff(&mut self) {
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        // Only files inside a Git repository get change marks; a plain folder
        // (or a file outside the repo) has nothing to compare against.
        let Some(root) = self.git_root.clone() else {
            return;
        };
        let Some(relative) = repo_relative(&path, &root) else {
            return;
        };
        // Gutter marks compare the file on disk with HEAD, so unsaved edits do
        // not change them: one read per file until it is saved or the
        // repository moves. Drop `gutter_done` to ask again.
        if self.gutter_done.as_deref() == Some(path.as_path()) {
            return;
        }
        if self.gutter_request.as_ref() == Some(&path) {
            return;
        }
        self.gutter_request = Some(path.clone());
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let head_text = workflow::git_head_text(&root, &relative).ok();
            let result = workflow::git_diff(&root, &relative, DiffScope::Head);
            tx.send(WorkerMessage::GutterDiff(path, relative, head_text, result));
        });
    }

    pub(super) fn gutter_diff_finished(
        &mut self,
        path: &Path,
        head_text: Option<String>,
        result: Result<Vec<DiffRow>, String>,
    ) {
        if self.gutter_request.as_deref() != Some(path) {
            return;
        }
        self.gutter_request = None;
        self.gutter_done = Some(path.to_path_buf());
        if let Some(text) = head_text {
            self.git_untracked.remove(path);
            self.git_head_cache.insert(path.to_path_buf(), text.into());
        } else {
            self.git_head_cache.remove(path);
            // Not in HEAD. `git diff` lists a new (untracked or newly staged)
            // file as all-added rows; anything else is an error, which shows
            // no marks rather than a misleading all-green gutter.
            if matches!(&result, Ok(rows) if rows.iter().all(|row| row.before_number.is_none())) {
                self.git_untracked.insert(path.to_path_buf());
            } else {
                self.git_untracked.remove(path);
            }
        }
        self.start_gutter_diff();
    }

    /// Asks for the active buffer's gutter marks to be recomputed once typing
    /// pauses. Called after every edit: restarting the timer coalesces a burst
    /// of keystrokes into a single diff.
    /// The status message while it's fresh: shown for a few seconds after it
    /// changes, so a stale "Saved x" doesn't sit in the status bar forever.
    /// Paint calls this, so the change is tracked through a RefCell.
    pub(super) fn fresh_status(&self) -> Option<&str> {
        const VISIBLE: std::time::Duration = std::time::Duration::from_secs(5);
        // "Waiting for the second key" stays while it's true.
        if self.pending_chord.is_some() {
            return Some(self.status.as_str());
        }
        let mut seen = self.status_seen.borrow_mut();
        if seen.0 != self.status {
            *seen = (self.status.clone(), Instant::now());
            if !self.status.is_empty() {
                // Repaint once it expires so the message goes away on time.
                self.hwnd
                    .set_timer(STATUS_TIMER, VISIBLE.as_millis() as u32 + 50);
            }
        }
        (!self.status.is_empty() && seen.1.elapsed() < VISIBLE).then_some(self.status.as_str())
    }

    pub(super) fn schedule_gutter_diff(&mut self) {
        self.hwnd.set_timer(GUTTER_DIFF_TIMER, 120);
    }

    /// Moves the active buffer's gutter marks with an edit that replaced
    /// lines `start..=old_end` and changed the line count by `delta`, so
    /// they stay on their lines until the debounced recompute lands.
    pub(super) fn shift_gutter_marks(&mut self, start: usize, old_end: usize, delta: isize) {
        if delta == 0 {
            return;
        }
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        let Some(diff) = self.git_diff_cache.get_mut(&path) else {
            return;
        };
        for lines in [&mut diff.added, &mut diff.modified, &mut diff.deleted] {
            *lines = shifted_mark_lines(lines, start, old_end, delta);
        }
    }

    /// Recomputes the active buffer's gutter marks against its cached HEAD
    /// text. Only the lines that differ from HEAD are copied (every line of
    /// the file used to be, after each pause in typing): a few are compared
    /// right here, more on a worker thread, where `gutter_generation`
    /// discards a result that a newer request has already superseded.
    pub(super) fn start_gutter_diff(&mut self) {
        const LIVE_GUTTER_LINE_LIMIT: usize = 50_000;
        // Differing lines compared on the UI thread; a few microseconds.
        const INLINE_GUTTER_LINES: usize = 64;
        self.hwnd.kill_timer(GUTTER_DIFF_TIMER);
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        self.gutter_generation += 1;
        if self.doc().line_count() > LIVE_GUTTER_LINE_LIMIT {
            self.git_diff_cache.remove(&path);
        } else if let Some(head_text) = self.git_head_cache.get(&path).cloned() {
            match workflow::gutter_work(&head_text, self.doc().lines()) {
                workflow::GutterWork::Done(diff) => {
                    self.git_diff_cache.insert(path, diff);
                }
                workflow::GutterWork::Job(job) if job.lines() <= INLINE_GUTTER_LINES => {
                    self.git_diff_cache.insert(path, job.run());
                }
                workflow::GutterWork::Job(job) => {
                    let generation = self.gutter_generation;
                    let tx = self.worker_tx.clone();
                    std::thread::spawn(move || {
                        let diff = job.run();
                        tx.send(WorkerMessage::GutterComputed(generation, path, diff));
                    });
                    return;
                }
            }
        } else if self.git_untracked.contains(&path) {
            let added = (0..self.doc().line_count()).collect();
            self.git_diff_cache.insert(
                path,
                GutterDiff {
                    added,
                    ..GutterDiff::default()
                },
            );
        } else {
            self.git_diff_cache.remove(&path);
        }
        self.hwnd.invalidate();
    }

    pub(super) fn gutter_diff_computed(
        &mut self,
        generation: u64,
        path: PathBuf,
        diff: GutterDiff,
    ) {
        if generation == self.gutter_generation {
            self.git_diff_cache.insert(path, diff);
        }
    }

    pub(super) fn active_gutter_diff(&self) -> Option<&GutterDiff> {
        let path = self.doc().path.as_ref()?;
        self.git_diff_cache.get(path)
    }

    pub(super) fn active_hunk_at_cursor(&self) -> Option<DiffHunk> {
        if self.tabs.is_empty() {
            return None;
        }
        let cursor_line = self.view().cursor.line;
        self.active_gutter_diff()?
            .hunk_at_line(cursor_line)
            .cloned()
    }

    pub(super) fn stage_cursor_hunk(&mut self, hwnd: Win) {
        let Some(hunk) = self.active_hunk_at_cursor() else {
            return;
        };
        let Some(root) = self
            .git_root
            .clone()
            .or_else(|| self.workspace_root.clone())
        else {
            return;
        };
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        match workflow::stage_hunk(&root, &path, &hunk) {
            Ok(()) => {
                self.status = format!("Staged hunk at line {}", hunk.buffer_start + 1);
                self.refresh_git();
                self.start_gutter_diff();
            }
            Err(err) => {
                self.error(hwnd, &format!("Failed to stage hunk: {err}"));
            }
        }
    }

    pub(super) fn discard_cursor_hunk(&mut self, hwnd: Win) {
        let Some(hunk) = self.active_hunk_at_cursor() else {
            return;
        };
        let doc = self.doc();
        let total_lines = doc.line_count();
        let start = Pos {
            line: hunk.buffer_start.min(total_lines.saturating_sub(1)),
            byte: 0,
        };
        let end_line = hunk.buffer_start + hunk.buffer_len;

        let (actual_start, actual_end, replacement) = if hunk.buffer_len == 0 {
            let text = if hunk.head_lines.is_empty() {
                String::new()
            } else {
                format!("{}\n", hunk.head_lines.join("\n"))
            };
            (start, start, text)
        } else if hunk.head_lines.is_empty() {
            if end_line < total_lines {
                (
                    start,
                    Pos {
                        line: end_line,
                        byte: 0,
                    },
                    String::new(),
                )
            } else if hunk.buffer_start > 0 {
                let prev_line = hunk.buffer_start - 1;
                (
                    Pos {
                        line: prev_line,
                        byte: doc.line(prev_line).len(),
                    },
                    doc.end(),
                    String::new(),
                )
            } else {
                (Pos::default(), doc.end(), String::new())
            }
        } else {
            let text = hunk.head_lines.join("\n");
            if end_line < total_lines {
                (
                    start,
                    Pos {
                        line: end_line,
                        byte: 0,
                    },
                    format!("{text}\n"),
                )
            } else {
                (start, doc.end(), text)
            }
        };

        self.doc_mut()
            .replace(actual_start, actual_end, &replacement);
        self.view_mut().cursor = self.doc().clamp(actual_start);
        self.view_mut().selection_anchor = None;
        self.start_gutter_diff();
        self.status = format!("Discarded hunk at line {}", hunk.buffer_start + 1);
        hwnd.invalidate();
    }

    pub(super) fn review_cursor_file_diff(&mut self, hwnd: Win) {
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        self.show_diff(hwnd, path, false);
    }

    pub(super) fn trigger_inline_ai(&mut self, hwnd: Win) {
        if self.tabs.is_empty() {
            return;
        }
        if lightline::claude_code::is_endpoint(&self.settings.ai_endpoint) {
            self.status = "Inline completion needs a model server; Claude Code works in the \
                           AI Assistant panel"
                .into();
            hwnd.invalidate();
            return;
        }
        let tab = self.active;
        let pos = self.view().cursor;
        let serial = self.doc().change_serial();

        self.ghost_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.ghost_cancel = cancel.clone();

        let server = lightline::ai::server(&self.settings.ai_endpoint);
        let Some(model) = self.settings.ai_model.clone() else {
            self.status = "No AI model selected in AI Assistant".into();
            hwnd.invalidate();
            return;
        };

        let doc = self.doc();
        let total_lines = doc.line_count();
        let start_line = pos.line.saturating_sub(40);
        let end_line = (pos.line + 40).min(total_lines);
        let prefix = doc.text_range(
            Pos {
                line: start_line,
                byte: 0,
            },
            pos,
        );
        let suffix = doc.text_range(
            pos,
            Pos {
                line: end_line.saturating_sub(1),
                byte: doc.line(end_line.saturating_sub(1)).len(),
            },
        );
        let language = self
            .doc()
            .path
            .as_ref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .unwrap_or("code")
            .to_string();

        let tx = self.worker_tx.clone();
        self.status = "AI completing inline...".into();
        hwnd.invalidate();

        std::thread::spawn(move || {
            let res = lightline::ai::complete_inline(
                &server, &model, &prefix, &suffix, &language, &cancel,
            );
            tx.send(WorkerMessage::GhostSuggestion {
                tab,
                pos,
                serial,
                text: res,
            });
        });
    }

    pub(super) fn accept_ghost_text(&mut self, hwnd: Win) -> bool {
        if let Some(ghost) = self.ghost_text.take()
            && self.active == ghost.tab
            && self.view().cursor == ghost.pos
        {
            let end = self.doc_mut().replace(ghost.pos, ghost.pos, &ghost.text);
            self.view_mut().cursor = end;
            self.view_mut().selection_anchor = None;
            self.start_gutter_diff();
            self.status = "Accepted inline completion".into();
            hwnd.invalidate();
            return true;
        }
        false
    }

    pub(super) fn clear_ghost_text(&mut self, hwnd: Win) -> bool {
        if self.ghost_text.is_some() {
            self.ghost_text = None;
            self.ghost_cancel.store(true, Ordering::Relaxed);
            hwnd.invalidate();
            return true;
        }
        false
    }

    pub(super) fn error(&mut self, hwnd: Win, error: &impl std::fmt::Display) {
        self.status = error.to_string();
        self.ask(
            hwnd,
            Ask {
                title: "LightLine".into(),
                message: self.status.clone(),
                icon: dialog::DialogIcon::Error,
                buttons: &[dialog::BTN_OK],
                then: Then::Refresh,
            },
        );
    }

    pub(super) fn dialog(&self, hwnd: Win, save: bool) -> Option<PathBuf> {
        self.file_dialog(hwnd, save, false)
    }

    /// The Open dialog with "All files" selected, for picking a file of any
    /// kind rather than one to edit (Explorer: Add File...).
    pub(super) fn pick_any_file(&self, hwnd: Win) -> Option<PathBuf> {
        self.file_dialog(hwnd, false, true)
    }

    fn file_dialog(&self, hwnd: Win, save: bool, all_files: bool) -> Option<PathBuf> {
        let mut buffer = [0u16; 32768];
        if save && let Some(path) = &self.doc().path {
            let name: Vec<u16> = path.file_name()?.to_string_lossy().encode_utf16().collect();
            buffer[..name.len()].copy_from_slice(&name);
        }
        let filter = wide("Text files\0*.txt;*.rs;*.py;*.c;*.cpp;*.h;*.md\0All files\0*.*\0");
        let mut dialog: OPENFILENAMEW = unsafe { zeroed() };
        dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        dialog.hwndOwner = hwnd.0;
        dialog.lpstrFilter = filter.as_ptr();
        // 1-based index into `filter`: text files, or all files.
        dialog.nFilterIndex = if all_files { 2 } else { 1 };
        dialog.lpstrFile = buffer.as_mut_ptr();
        dialog.nMaxFile = buffer.len() as u32;
        dialog.Flags = OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            };
        let ok = unsafe {
            if save {
                GetSaveFileNameW(&mut dialog)
            } else {
                GetOpenFileNameW(&mut dialog)
            }
        };
        if ok == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..buffer.iter().position(|c| *c == 0)?],
        )))
    }

    /// Saves the active file; true once it's written.
    /// Like `save`, for code that goes on once the file is saved. When the
    /// file changed on disk, the save waits for File changed on disk to be
    /// answered and answers false now; `after` runs once it's saved then.
    pub(super) fn save_then(&mut self, hwnd: Win, after: AfterSave) -> bool {
        self.save_in(hwnd, false, true, false, Some(after))
    }

    /// Ctrl+S: like `save`, but a large file is written on a worker
    /// (background_save.rs), so the answer can come before it's on disk.
    pub(super) fn save_command(&mut self, hwnd: Win, save_as: bool) {
        self.save_in(hwnd, save_as, true, true, None);
    }

    /// Saves the active file if it has unsaved changes, after any background
    /// save has finished; true once the file on disk has the text. For
    /// commands that read the file from disk, such as Run: `again` runs the
    /// command again if the save waits for File changed on disk.
    pub(super) fn save_if_dirty(&mut self, hwnd: Win, again: AfterSave) -> bool {
        self.finish_background_save(hwnd);
        !self.doc().is_dirty() || self.save_then(hwnd, again)
    }

    // `format` is false for the save that follows format-on-save.
    pub(super) fn save_with(&mut self, hwnd: Win, save_as: bool, format: bool) -> bool {
        self.save_in(hwnd, save_as, format, false, None)
    }

    // `background` lets a large file save on a worker; true then means the
    // save has started. `after`: see `save_then`.
    fn save_in(
        &mut self,
        hwnd: Win,
        save_as: bool,
        format: bool,
        background: bool,
        after: Option<AfterSave>,
    ) -> bool {
        // Overwrite or Save Again was answered for this file: written to the
        // path it was asked about, without asking again.
        let doc_id = self.doc().id();
        let confirmed = self
            .overwrite_confirmed
            .take()
            .filter(|(doc, _)| *doc == doc_id)
            .map(|(_, path)| path);
        // One save at a time: a background one finishes first. If that was
        // this file and nothing was typed since, it's saved already.
        // Ctrl+S again while this file's text is still being copied.
        if background && !save_as && self.repeat_background_save(hwnd, doc_id) {
            return true;
        }
        if self.finish_background_save(hwnd) == Some(doc_id) && !save_as && !self.doc().is_dirty() {
            return true;
        }
        // No file is open; Ctrl+S has nothing to write. A tab whose file
        // hasn't been read has only an empty stand-in, which must never be
        // written over the file (it's read whenever the tab is shown).
        if self.tab().is_placeholder() || self.tab().unloaded {
            return false;
        }
        if self.tab().markdown.is_some() {
            self.status = "This is a read-only preview; save the Markdown file itself".into();
            return false;
        }
        if self.tab().image.is_some() {
            self.status = "This is an image preview; there is nothing to save".into();
            return false;
        }
        if self.tab().binary_preview {
            self.status = "This is a read-only hex preview; there is nothing to save".into();
            return false;
        }
        let old_path = self.doc().path.clone();
        let path = if let Some(path) = confirmed.clone() {
            path
        } else if save_as || self.doc().path.is_none() {
            match self.dialog(hwnd, true) {
                Some(path) => path,
                None => return false,
            }
        } else {
            self.doc().path.clone().unwrap()
        };
        if self.tabs.iter().enumerate().any(|(index, tab)| {
            index != self.active
                && tab
                    .document
                    .path
                    .as_deref()
                    .is_some_and(|other| Self::same_path(other, &path))
        }) {
            self.error(hwnd, &"That file is already open in another tab");
            return false;
        }
        let same_file = old_path
            .as_deref()
            .is_some_and(|old| Self::same_path(old, &path));
        let overwrite = same_file && self.doc().changed_on_disk();
        if overwrite && confirmed.is_none() {
            let then = Then::SaveOverDisk {
                doc: doc_id,
                path: path.clone(),
                save_as,
                format,
                background,
                after,
            };
            self.ask_keep_own_version(hwnd, &path, then);
            return false;
        }
        // The project's .editorconfig: trailing whitespace, final newline,
        // line endings (editor_config.rs).
        self.apply_editorconfig_on_save(&path);
        let format_after = format && self.format_before_save(&path);
        // A large file already open from this path is written on a worker.
        // An external formatter's run after the save stays on this path,
        // since it changes the active document when it answers.
        if background
            && !save_as
            && same_file
            && !format_after
            && self.doc().byte_len() >= super::background_save::BACKGROUND_SAVE_BYTES
        {
            let checked = if overwrite {
                Ok(())
            } else {
                self.doc().check_unchanged_on_disk(&path)
            };
            if let Err(error) = checked {
                self.error(hwnd, &error);
                return false;
            }
            self.start_background_save(hwnd, &path);
            return true;
        }
        let written = if overwrite {
            self.doc_mut().save_over_disk_changes(&path)
        } else {
            self.doc_mut().save(&path)
        };
        match written {
            Ok(()) => {
                self.after_save(hwnd, self.active, old_path.as_deref(), &path);
                if format_after {
                    self.format_with_external_formatter(hwnd, true);
                }
                self.refresh(hwnd);
                true
            }
            Err(error) => {
                self.error(hwnd, &error);
                false
            }
        }
    }

    // What follows a successful save of tab `index` (the active one, except
    // for a background save that finished after the user switched tabs),
    // which was at `old_path` before and is now written to `path`.
    pub(super) fn after_save(
        &mut self,
        hwnd: Win,
        index: usize,
        old_path: Option<&Path>,
        path: &Path,
    ) {
        if index == self.active {
            self.lsp_after_save(hwnd, old_path);
        } else if self.tabs[index].lsp_opened
            && let Some(client) = self.tab_lsp(index)
        {
            // Only a save to the same path finishes in the background, so
            // there's no server to move the file to; it's just told.
            client.send(lightline::lsp::Command::Save {
                uri: lsp::file_uri(path),
            });
        }
        self.tabs[index].update_syntax_language();
        if path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(".gitignore"))
        {
            self.path_rules.clear();
        }
        self.check_c_syntax_on_save(path);
        self.reveal_file_in_explorer(path);
        if let Some(parent) = path.parent() {
            self.directory_cache.remove(parent);
            self.directory_requests.remove(parent);
            if self.expanded_dirs.contains(parent) || self.workspace_root.as_deref() == Some(parent)
            {
                self.load_directory(parent);
            }
        }
        self.status = format!(
            "Saved {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        if lightline::settings::Settings::settings_path()
            .is_some_and(|settings| Self::same_path(&settings, path))
            && self.reload_settings()
        {
            self.status = "Settings saved and applied".into();
        }
        if lightline::keybindings::path().is_some_and(|keys| Self::same_path(&keys, path)) {
            self.status = self.reload_keybindings().0;
        }
        self.gutter_done = None;
        self.refresh_active_git_diff();
        // A save is the moment a change appears or disappears, so the
        // panel and the branch chip ask Git again rather than guessing.
        self.refresh_git();
    }

    // The active file changed or was deleted on disk since it was read, and
    // it's being saved: asks whether to write this version over that change.
    // Reload takes the disk version instead. `then` writes it on Overwrite.
    fn ask_keep_own_version(&mut self, hwnd: Win, path: &Path, then: Then) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        const CANCEL: dialog::DialogButton = dialog::DialogButton {
            label: "Cancel",
            id: dialog::DLG_CANCEL,
            is_default: false,
            is_cancel: true,
        };
        let ask = if path.exists() {
            Ask {
                title: "File changed on disk".into(),
                message: format!(
                    "{name} was changed by another program since you opened it.\n\n\
                     Overwrite saves your version over that change. Reload replaces \
                     your unsaved edits with the version on disk."
                ),
                icon: dialog::DialogIcon::Question,
                buttons: &[
                    dialog::DialogButton {
                        label: "Overwrite",
                        id: OVERWRITE,
                        is_default: true,
                        is_cancel: false,
                    },
                    dialog::DialogButton {
                        label: "Reload",
                        id: RELOAD,
                        is_default: false,
                        is_cancel: false,
                    },
                    CANCEL,
                ],
                then,
            }
        } else {
            Ask {
                title: "File deleted on disk".into(),
                message: format!("{name} was deleted by another program. Save it again?"),
                icon: dialog::DialogIcon::Question,
                buttons: &[
                    dialog::DialogButton {
                        label: "Save Again",
                        id: OVERWRITE,
                        is_default: true,
                        is_cancel: false,
                    },
                    CANCEL,
                ],
                then,
            }
        };
        self.ask(hwnd, ask);
    }

    /// File changed (or deleted) on disk was answered while saving document
    /// `doc` to `path`: Overwrite saves it there, then runs `after`; Reload
    /// takes the version on disk; Cancel leaves it unsaved.
    pub(super) fn save_over_disk_answered(
        &mut self,
        hwnd: Win,
        answer: isize,
        doc: u64,
        path: PathBuf,
        (save_as, format, background): (bool, bool, bool),
        after: Option<AfterSave>,
    ) {
        let Some(index) = self.tabs.iter().position(|tab| tab.document.id() == doc) else {
            return;
        };
        if index != self.active {
            self.activate_tab(hwnd, index);
        }
        if answer == OVERWRITE {
            self.overwrite_confirmed = Some((doc, path));
            if self.save_in(hwnd, save_as, format, background, None)
                && let Some(after) = after
            {
                after(self, hwnd);
            }
        } else if answer == RELOAD {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.status = if self.reload_tab_from_disk(hwnd, self.active) {
                format!("Reloaded {name} from disk")
            } else {
                format!("Could not read {name}")
            };
            self.refresh(hwnd);
        }
    }

    /// Asks Save changes? when the active tab is unsaved, and answers whether
    /// it asked; `then` runs with the answer.
    pub(super) fn ask_to_save(&mut self, hwnd: Win, then: Then) -> bool {
        if !self.needs_save_prompt(hwnd) {
            return false;
        }
        self.ask_save_changes(hwnd, then);
        true
    }

    /// Whether the active tab is unsaved, once its background save is done.
    fn needs_save_prompt(&mut self, hwnd: Win) -> bool {
        if self.saving_in_background(self.doc().id()) {
            self.finish_background_save(hwnd);
        }
        self.doc().is_dirty()
    }

    /// Asks Save changes? for the active tab; `then` runs with the answer.
    fn ask_save_changes(&mut self, hwnd: Win, then: Then) {
        let message = format!("Save changes to {}?", self.tab_label(self.active));
        self.ask(
            hwnd,
            Ask {
                title: "LightLine".into(),
                message,
                icon: dialog::DialogIcon::Question,
                buttons: &dialog::YES_NO_CANCEL,
                then,
            },
        );
    }

    // Reads `path` into a new tab: an image preview, the text, or a hex dump
    // of a file that is neither.
    fn load_tab(path: &Path) -> io::Result<Tab> {
        if image_view::is_image_path(path) {
            return image_view::load_image(path)
                .map(|image| Tab::new_image(path.to_path_buf(), image))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "Could not decode this image")
                });
        }
        match Document::open(path.to_path_buf()) {
            Ok(document) => Ok(Tab::new(document)),
            // Not valid UTF-8 text and not a decodable image: fall back to
            // a read-only hex dump instead of refusing to open the file.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                binary_view::read_preview(path).map(|(bytes, total)| {
                    Tab::new_binary_preview(path.to_path_buf(), &bytes, total)
                })
            }
            Err(error) => Err(error),
        }
    }

    // Reads the file of a tab restored from the last session the first time
    // it's shown, keeping its saved cursor and scroll positions. False when
    // the file couldn't be read: the tab is then closed and another shown.
    fn load_active_tab(&mut self, hwnd: Win) -> bool {
        let index = self.active;
        let Some(tab) = self.tabs.get(index).filter(|tab| tab.unloaded) else {
            return true;
        };
        let path = tab.document.path.clone().unwrap_or_default();
        let saved = tab.views.clone();
        match Self::load_tab(&path) {
            Ok(mut loaded) => {
                let doc = &loaded.document;
                let views = saved.map(|view| EditorView {
                    cursor: doc.clamp(view.cursor),
                    selection_anchor: view.selection_anchor.map(|anchor| doc.clamp(anchor)),
                    first_line: view.first_line.min(doc.line_count().saturating_sub(1)),
                    first_row: 0,
                    scroll_x: 0,
                    extra: Vec::new(),
                });
                loaded.views = views;
                self.tabs[index] = loaded;
                self.apply_chosen_language(index);
                if let Some(watcher) = &self.watcher {
                    watcher.watch_file(path);
                }
                true
            }
            Err(error) => {
                // Deleted or unreadable since the session was saved. Still
                // unloaded, so closing it doesn't show it first.
                self.close_tab(hwnd, index);
                self.status = format!(
                    "Could not open {}: {error}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                false
            }
        }
    }

    pub(super) fn open(&mut self, hwnd: Win, path: Option<PathBuf>) {
        let Some(path) = path.or_else(|| self.dialog(hwnd, false)) else {
            return;
        };
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if let Some(index) = self.tabs.iter().position(|tab| {
            tab.document
                .path
                .as_deref()
                .is_some_and(|open| Self::same_path(open, &path))
        }) {
            self.activate_tab(hwnd, index);
            self.status = format!(
                "Already open: {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            return;
        }
        match Self::load_tab(&path) {
            Ok(tab) => {
                let preview = tab.binary_preview;
                self.terminal_focus = false;
                let from_welcome = self.welcome;
                self.welcome = false;
                self.quick_open = false;
                if from_welcome {
                    self.side_view = SideView::Files;
                    self.close_diff();
                    self.search_input = false;
                }
                if !from_welcome {
                    self.start_transition(hwnd);
                }
                if self.tabs.len() == 1
                    && !self.tab().read_only()
                    && self.doc().path.is_none()
                    && !self.doc().is_dirty()
                    && self.doc().line(0).is_empty()
                {
                    self.tabs[0] = tab;
                    self.set_active_index(0);
                } else {
                    self.auto_save_on_focus_change(hwnd, AutoSaveReason::TabSwitch);
                    self.tabs.push(tab);
                    self.set_active_index(self.tabs.len() - 1);
                }
                self.apply_chosen_language(self.active);
                self.reveal_file_in_explorer(&path);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.status = if preview {
                    format!("Opened {name} (read-only hex preview)")
                } else {
                    format!("Opened {name}")
                };
                self.show_active_tab(hwnd);
                if let Some(watcher) = &self.watcher {
                    watcher.watch_file(path.clone());
                }
                self.gutter_done = None;
                self.refresh_active_git_diff();
                self.save_session();
            }
            Err(error) => self.error(hwnd, &error),
        }
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn a_large_document_snapshot_uses_its_last_copy_until_copied_again() {
        let mut tab = Tab::new(Document::new());
        let lines = "line
"
        .repeat(session::RECOVERY_COPY_LINES + 1);
        tab.document.replace(Pos::default(), Pos::default(), &lines);
        assert!(tab.keeps_recovery_text() && tab.large_for_recovery());
        // Never copied: the timer copies it, and a snapshot meanwhile copies
        // it at once.
        assert!(tab.needs_recovery_copy());
        assert_eq!(tab.snapshot_serial(), tab.document.change_serial());
        assert_eq!(tab.snapshot_text().text(), lines);
        assert!(!tab.needs_recovery_copy());
        // Typed since: snapshots keep the last copy, with its serial, until
        // the timer copies it again.
        let copied = tab.document.change_serial();
        tab.document.replace(Pos::default(), Pos::default(), "new ");
        assert!(tab.needs_recovery_copy());
        assert_eq!(tab.snapshot_serial(), copied);
        assert_eq!(tab.snapshot_text().text(), lines);
        tab.document.start_text_copy();
        while !tab.document.continue_text_copy(1000) {}
        let (serial, parts) = tab.document.take_text_copy().unwrap();
        *tab.recovery_cache.borrow_mut() = Some((
            (tab.document.id(), serial),
            workflow::RecoveryText::from_parts(parts),
        ));
        assert!(!tab.needs_recovery_copy());
        assert_eq!(tab.snapshot_text().text(), format!("new {lines}"));
        // An exact snapshot always has the text as it is now.
        tab.document.replace(Pos::default(), Pos::default(), "x");
        assert_eq!(tab.recovery_text().text(), format!("xnew {lines}"));
        // A small document is copied at once, every time.
        let mut small = Tab::new(Document::new());
        small.document.replace(Pos::default(), Pos::default(), "a");
        assert!(!small.large_for_recovery() && !small.needs_recovery_copy());
        small.snapshot_text();
        small.document.replace(Pos::default(), Pos::default(), "b");
        assert_eq!(small.snapshot_serial(), small.document.change_serial());
        assert_eq!(small.snapshot_text().text(), "ba");
    }

    #[test]
    fn snapshot_text_is_copied_once_per_change_and_never_reused_across_documents() {
        let mut tab = Tab::new(Document::new());
        tab.document
            .replace(Pos::default(), Pos::default(), "first");
        let text = tab.recovery_text();
        assert_eq!(text.text(), "first");
        assert!(text.same_copy(&tab.recovery_text()), "unchanged: shared");
        tab.document.replace(Pos::default(), Pos::default(), "x");
        assert_eq!(tab.recovery_text().text(), "xfirst");
        // A reloaded file's new document can reach the same change_serial.
        let mut replaced = Document::new();
        replaced.replace(Pos::default(), Pos::default(), "o");
        replaced.replace(Pos::default(), Pos::default(), "t");
        assert_eq!(replaced.change_serial(), tab.document.change_serial());
        tab.document = replaced;
        assert_eq!(tab.recovery_text().text(), "to");
    }

    #[test]
    fn edits_remap_the_other_panes_cursor_across_lines() {
        let start = Pos { line: 1, byte: 2 };
        let end = Pos { line: 3, byte: 1 };
        let inserted = Pos { line: 2, byte: 4 };
        assert_eq!(
            remap_position(Pos { line: 0, byte: 5 }, start, end, inserted),
            Pos { line: 0, byte: 5 }
        );
        assert_eq!(
            remap_position(Pos { line: 2, byte: 3 }, start, end, inserted),
            inserted
        );
        assert_eq!(
            remap_position(Pos { line: 3, byte: 6 }, start, end, inserted),
            Pos { line: 2, byte: 9 }
        );
        assert_eq!(
            remap_position(Pos { line: 5, byte: 7 }, start, end, inserted),
            Pos { line: 4, byte: 7 }
        );
    }

    #[test]
    fn closing_a_tab_preserves_the_other_panes_reference() {
        assert_eq!(tab_index_after_close(0, 1, 2), 0);
        assert_eq!(tab_index_after_close(2, 1, 2), 1);
        assert_eq!(tab_index_after_close(1, 1, 2), 1);
        assert_eq!(tab_index_after_close(0, 0, 0), 0);
    }

    #[test]
    fn only_the_untouched_stand_in_tab_counts_as_the_placeholder() {
        assert!(Tab::placeholder().is_placeholder());
        // A new file the user asked for is a real document with a tab.
        assert!(!Tab::new(Document::new()).is_placeholder());
        // Once it has a path it is a real file, whatever the flag says.
        let mut saved = Tab::placeholder();
        saved.document.path = Some(PathBuf::from("notes.txt"));
        assert!(!saved.is_placeholder());
    }

    #[test]
    fn binary_preview_tab_is_a_read_only_unsaved_hex_dump() {
        let bytes = [0x00, 0x01, 0xff, b'H', b'i'];
        let tab = Tab::new_binary_preview(std::path::PathBuf::from("blob.bin"), &bytes, 5);
        assert!(tab.binary_preview);
        assert!(tab.read_only());
        // Seeding must not mark the document dirty, so closing never prompts
        // to save the generated hex text back over the real file.
        assert!(!tab.document.is_dirty());
        assert!(tab.document.line(0).starts_with("00000000  "));
        assert!(tab.document.line(0).contains("00 01 ff 48 69"));
        assert!(tab.document.line(0).ends_with("|...Hi|"));
    }

    fn replace_all(doc: &mut Document, query: &str, replacement: &str) -> usize {
        let matcher = Matcher::new(query, Default::default()).unwrap();
        let Some((start, end, text, count)) = replace_all_edit(doc, &matcher, replacement) else {
            return 0;
        };
        doc.replace(start, end, &text);
        count
    }

    #[test]
    fn find_and_replace_all_replaces_all_occurrences() {
        let mut doc = Document::new();
        doc.replace(
            Pos::default(),
            Pos::default(),
            "hello world hello rust hello",
        );
        assert_eq!(replace_all(&mut doc, "hello", "hi"), 3);
        assert_eq!(doc.line(0), "hi world hi rust hi");
        assert_eq!(replace_all(&mut doc, "absent", "x"), 0);
    }

    #[test]
    fn replace_all_terminates_when_the_replacement_contains_the_query() {
        let mut doc = Document::new();
        doc.replace(Pos::default(), Pos::default(), "foo bar\nx foo\nfoofoo");
        assert_eq!(replace_all(&mut doc, "foo", "self.foo"), 4);
        assert_eq!(doc.text(), "self.foo bar\nx self.foo\nself.fooself.foo");
        // The whole replacement is a single undo step.
        doc.undo();
        assert_eq!(doc.text(), "foo bar\nx foo\nfoofoo");
    }

    #[test]
    fn explorer_input_state_initialization() {
        let state = ExplorerInputState {
            is_folder: false,
            is_rename: false,
            target_dir: PathBuf::from("C:\\test\\workspace"),
            old_path: None,
            buffer: "hello.rs".into(),
        };
        assert!(!state.is_folder);
        assert!(!state.is_rename);
        assert_eq!(state.buffer, "hello.rs");
        assert_eq!(state.target_dir, PathBuf::from("C:\\test\\workspace"));
    }

    #[test]
    fn explorer_file_create_rename_delete() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lightline_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();

        // Create file
        let file_path = temp_dir.join("test_file.txt");
        std::fs::File::create(&file_path).unwrap();
        assert!(file_path.exists());

        // Rename file
        let new_file_path = temp_dir.join("renamed_file.txt");
        std::fs::rename(&file_path, &new_file_path).unwrap();
        assert!(!file_path.exists());
        assert!(new_file_path.exists());

        // Delete file
        std::fs::remove_file(&new_file_path).unwrap();
        assert!(!new_file_path.exists());

        // Clean up temp dir
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn gutter_marks_move_with_inserted_and_deleted_lines() {
        let marks: HashSet<usize> = [1, 5, 9].into_iter().collect();
        let sorted = |set: HashSet<usize>| {
            let mut lines: Vec<usize> = set.into_iter().collect();
            lines.sort_unstable();
            lines
        };
        // Enter on line 3: one line inserted after it; marks below move down.
        assert_eq!(sorted(shifted_mark_lines(&marks, 3, 3, 1)), vec![1, 6, 10]);
        // Lines 4..=6 joined into line 4 (two lines removed): the mark on
        // removed line 5 goes, the one below moves up.
        assert_eq!(sorted(shifted_mark_lines(&marks, 4, 6, -2)), vec![1, 7]);
        // Undo of that: two lines re-inserted after line 4.
        assert_eq!(
            sorted(shifted_mark_lines(&[1, 7].into_iter().collect(), 4, 4, 2)),
            vec![1, 9]
        );
    }

    #[test]
    fn repo_relative_matches_canonical_paths_against_git_roots() {
        // An opened file (canonicalize() form) against Git's own root form.
        assert_eq!(
            repo_relative(
                Path::new(r"\\?\C:\Work\repo\src\main.rs"),
                Path::new("C:/Work/repo")
            ),
            Some(PathBuf::from(r"src\main.rs"))
        );
        // Case differences, as Windows paths are case-insensitive.
        assert_eq!(
            repo_relative(
                Path::new(r"\\?\C:\work\Repo\a.rs"),
                Path::new("C:/Work/repo")
            ),
            Some(PathBuf::from("a.rs"))
        );
        // A file outside the repository has no repo-relative path.
        assert_eq!(
            repo_relative(Path::new(r"\\?\C:\Other\a.rs"), Path::new("C:/Work/repo")),
            None
        );
        assert_eq!(
            repo_relative(
                Path::new(r"C:\Work\repository\a.rs"),
                Path::new("C:/Work/repo")
            ),
            None
        );
    }

    #[test]
    fn tab_detects_expanded_languages_and_syntax() {
        let cases = [
            ("main.rs", true, Some(LspLanguage::Rust)),
            ("script.py", true, Some(LspLanguage::Python)),
            ("readme.md", true, None),
            ("hello.c", true, Some(LspLanguage::C)),
            ("header.h", true, Some(LspLanguage::C)),
            ("app.cpp", true, Some(LspLanguage::C)),
            ("index.js", true, Some(LspLanguage::TypeScript)),
            ("component.jsx", true, Some(LspLanguage::TypeScript)),
            ("main.ts", true, Some(LspLanguage::TypeScript)),
            ("page.tsx", true, Some(LspLanguage::TypeScript)),
            ("config.json", true, None),
            ("service.go", false, Some(LspLanguage::Go)),
            ("plain.txt", false, None),
        ];

        for (filename, has_syntax, expected_lsp) in cases {
            let mut doc = Document::new();
            doc.path = Some(PathBuf::from(filename));
            let tab = Tab::new(doc);
            assert_eq!(
                tab.syntax.is_some(),
                has_syntax,
                "Syntax check failed for {filename}"
            );
            assert_eq!(
                tab.lsp_language(),
                expected_lsp,
                "LSP check failed for {filename}"
            );
        }
    }
}
