use crate::text_search::{Matcher, SearchOptions};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

fn background_command(program: &str) -> Command {
    let mut command = Command::new(program_named(program));
    crate::jobs::background(&mut command);
    command
}

// Bounds on the Quick Open / project search file walk. They exist to stop a
// runaway walk, not to trim ordinary projects: at 3,000 files and 10 levels,
// files in medium-sized repositories were silently missing from both.
pub const MAX_FILES: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_RESULTS: usize = 200;

fn recent_path() -> Option<PathBuf> {
    Some(crate::settings::Settings::settings_dir()?.join("recent-workspaces.txt"))
}

/// Where locally-installed extensions live, e.g.
/// `extensions_dir().join("material-icon-theme")` for a Zed icon-theme
/// extension a user has placed there. No installer/registry writes here yet —
/// this is only ever read from.
pub fn extensions_dir() -> Option<PathBuf> {
    Some(crate::settings::Settings::settings_dir()?.join("extensions"))
}

/// How many recent folders are kept (the Welcome page and File > Open
/// Recent show them).
pub const RECENT_KEPT: usize = 10;

pub fn recent_workspaces() -> Vec<PathBuf> {
    let Some(path) = recent_path() else {
        return Vec::new();
    };
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .take(RECENT_KEPT)
        .collect()
}

pub fn remember_workspace(root: &Path) {
    let mut recent = recent_workspaces();
    recent.retain(|other| other != root);
    recent.insert(0, root.to_path_buf());
    write_recent(&recent);
}

/// Takes `root` off the recent folders (the Welcome page's ×).
pub fn forget_workspace(root: &Path) {
    let mut recent = recent_workspaces();
    recent.retain(|other| other != root);
    write_recent(&recent);
}

fn write_recent(recent: &[PathBuf]) {
    let Some(path) = recent_path() else { return };
    if let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_ok()
    {
        let _ = fs::write(
            path,
            recent
                .iter()
                .take(RECENT_KEPT)
                .map(|path| path.to_string_lossy())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}

// A snapshot of the last editing session, stored as JSON beside the recent
// workspace list, so reopening LightLine restores the workspace, the open
// tabs, and each tab's cursor/scroll position rather than starting blank.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
    pub cursor: (usize, usize),
    pub anchor: Option<(usize, usize)>,
    pub first_line: usize,
}

/// Unsaved text kept for recovery, as pieces that join into it: a large
/// buffer is copied a piece at a time (`Document::start_text_copy`), and the
/// pieces are joined only when the snapshot is written, off the UI thread.
#[derive(Clone, Debug)]
pub struct RecoveryText(std::sync::Arc<Vec<String>>);

impl RecoveryText {
    pub fn from_parts(parts: Vec<String>) -> Self {
        Self(std::sync::Arc::new(parts))
    }

    /// The whole text.
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        match self.0.as_slice() {
            [one] => std::borrow::Cow::Borrowed(one),
            parts => std::borrow::Cow::Owned(parts.concat()),
        }
    }

    /// Whether both are the same copy, not just the same text.
    pub fn same_copy(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<&str> for RecoveryText {
    fn from(text: &str) -> Self {
        Self::from_parts(vec![text.to_owned()])
    }
}

impl From<String> for RecoveryText {
    fn from(text: String) -> Self {
        Self::from_parts(vec![text])
    }
}

impl PartialEq for RecoveryText {
    fn eq(&self, other: &Self) -> bool {
        self.same_copy(other) || self.text() == other.text()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionTab {
    pub path: Option<PathBuf>,
    // Shared with the tab that produced it, so an unchanged buffer isn't
    // copied again for every snapshot.
    pub recovery: Option<RecoveryText>,
    pub stamp: Option<(u64, u32, u64)>,
    pub views: [SessionView; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub root: Option<PathBuf>,
    pub active: usize,
    pub tabs: Vec<SessionTab>,
    /// The AI Assistant panel's width, in 96-dpi pixels, once dragged.
    pub ai_width: Option<u32>,
}

fn session_path() -> Option<PathBuf> {
    Some(crate::settings::Settings::settings_dir()?.join("session.json"))
}

fn session_view_from(value: &Value) -> SessionView {
    let pair = |value: &Value| {
        value.as_array().and_then(|items| {
            Some((
                items.first()?.as_u64()? as usize,
                items.get(1)?.as_u64()? as usize,
            ))
        })
    };
    SessionView {
        cursor: value.get("cursor").and_then(pair).unwrap_or((0, 0)),
        anchor: value.get("anchor").and_then(pair),
        first_line: value.get("first").and_then(Value::as_u64).unwrap_or(0) as usize,
    }
}

fn session_view_to_json(view: &SessionView) -> Value {
    serde_json::json!({
        "cursor": [view.cursor.0, view.cursor.1],
        "anchor": view.anchor.map(|(line, byte)| serde_json::json!([line, byte])),
        "first": view.first_line,
    })
}

pub fn load_session() -> Session {
    let text = session_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Session::default();
    };
    session_from_value(&value)
}

fn session_from_value(value: &Value) -> Session {
    let root = value
        .get("root")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|path| path.is_dir());
    let active = value.get("active").and_then(Value::as_u64).unwrap_or(0) as usize;
    let tabs = value
        .get("tabs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let path = item.get("path").and_then(Value::as_str).map(PathBuf::from);
                    let recovery = item
                        .get("recovery")
                        .and_then(Value::as_str)
                        .map(RecoveryText::from);
                    if recovery.is_none() && !path.as_ref().is_some_and(|p| p.is_file()) {
                        return None;
                    }
                    let views = item.get("views").and_then(Value::as_array);
                    let default = SessionView {
                        cursor: (0, 0),
                        anchor: None,
                        first_line: 0,
                    };
                    let views = match views {
                        Some(views) => [
                            views
                                .first()
                                .map(session_view_from)
                                .unwrap_or_else(|| default.clone()),
                            views
                                .get(1)
                                .map(session_view_from)
                                .unwrap_or_else(|| default.clone()),
                        ],
                        None => [default.clone(), default],
                    };
                    Some(SessionTab {
                        path,
                        recovery,
                        stamp: item
                            .get("stamp")
                            .and_then(|v| serde_json::from_value(v.clone()).ok()),
                        views,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let ai_width = value
        .get("aiWidth")
        .and_then(Value::as_u64)
        .map(|width| width.min(4000) as u32);
    Session {
        root,
        active,
        tabs,
        ai_width,
    }
}

type SessionCompletion = std::sync::mpsc::Sender<Result<(), String>>;
#[derive(Default)]
struct SessionMailbox {
    pending: Option<Session>,
    completions: Vec<SessionCompletion>,
    error: Option<String>,
}
type SessionWriter = std::sync::Arc<(std::sync::Mutex<SessionMailbox>, std::sync::Condvar)>;

fn session_writer() -> &'static SessionWriter {
    static WRITER: std::sync::OnceLock<SessionWriter> = std::sync::OnceLock::new();
    WRITER.get_or_init(|| {
        let state = std::sync::Arc::new((
            std::sync::Mutex::new(SessionMailbox::default()),
            std::sync::Condvar::new(),
        ));
        let worker = state.clone();
        std::thread::spawn(move || {
            loop {
                let (lock, wake) = &*worker;
                let mut mailbox = lock.lock().unwrap();
                while mailbox.pending.is_none() {
                    mailbox = wake.wait(mailbox).unwrap();
                }
                let session = mailbox.pending.take().unwrap();
                let completions = std::mem::take(&mut mailbox.completions);
                drop(mailbox);
                let result = save_session(&session);
                lock.lock().unwrap().error = result.as_ref().err().cloned();
                for done in completions {
                    let _ = done.send(result.clone());
                }
            }
        });
        state
    })
}

pub fn queue_session(session: Session, flush: bool) -> Result<(), String> {
    let (lock, wake) = &**session_writer();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut mailbox = lock.lock().map_err(|e| e.to_string())?;
    mailbox.pending = Some(session);
    if flush {
        mailbox.completions.push(tx);
    }
    drop(mailbox);
    wake.notify_one();
    if flush {
        rx.recv().map_err(|e| e.to_string())?
    } else {
        Ok(())
    }
}

pub fn take_session_error() -> Option<String> {
    session_writer().0.lock().ok()?.error.take()
}

pub fn save_session(session: &Session) -> Result<(), String> {
    let path = session_path().ok_or("Could not determine session recovery directory")?;
    save_session_at(&path, session).map_err(|e| e.to_string())
}

fn session_to_value(session: &Session) -> Value {
    serde_json::json!({
        "root": session.root.as_ref().map(|root| root.to_string_lossy().to_string()),
        "active": session.active,
        "tabs": session.tabs.iter().map(|tab| serde_json::json!({
            "path": tab.path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "recovery": tab.recovery.as_ref().map(RecoveryText::text),
            "stamp": tab.stamp,
            "views": tab.views.iter().map(session_view_to_json).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "aiWidth": session.ai_width,
    })
}

fn save_session_at(path: &Path, session: &Session) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Session path has no parent"))?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(session_to_value(session).to_string().as_bytes())?;
        file.sync_all()?;
        drop(file);
        // Another program (a virus scanner, the search indexer) can hold the
        // old file open for a moment; that passes, so try again shortly.
        let mut attempt = 0;
        loop {
            match crate::document::replace_file(&temporary, path) {
                Err(error) if attempt < 5 && matches!(error.raw_os_error(), Some(5 | 32)) => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => break result,
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub path: PathBuf,
    pub line: usize,
    pub byte: usize,
    pub preview: String,
    pub context: Vec<(usize, String)>,
    /// The function, in a call hierarchy list; empty otherwise.
    pub caller: String,
}

/// One changed file, as reported by `git status --porcelain=v2`.
#[derive(Clone, Debug)]
pub struct Change {
    pub path: PathBuf,
    /// Raw Git XY status code, e.g. `".M"` or `"A."`.
    pub status: String,
    /// Previous path, present for renames and copies.
    pub old_path: Option<PathBuf>,
    /// The index differs from HEAD, so the change is staged.
    pub staged: bool,
    /// The working tree differs from the index (or the file is untracked).
    pub unstaged: bool,
    pub untracked: bool,
    /// A merge or rebase conflict is pending on this path.
    pub unmerged: bool,
}

impl Change {
    /// One-word label for the source-control list.
    pub fn label(&self) -> &'static str {
        if self.unmerged {
            return "Conflicted";
        }
        let mut code = self.status.chars();
        let index = code.next().unwrap_or('.');
        let worktree = code.next().unwrap_or('.');
        // Prefer the staged letter; fall back to the working-tree one.
        let marker = if index == '.' { worktree } else { index };
        match marker {
            'A' => "Added",
            'M' => "Modified",
            'D' => "Deleted",
            'R' => "Renamed",
            'C' => "Copied",
            'T' => "Type change",
            'U' => "Conflicted",
            '?' => "Untracked",
            _ => "Changed",
        }
    }
}

/// Which side of the index a diff should be computed against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffScope {
    /// Working tree against HEAD: everything not yet committed.
    Head,
    /// Index against HEAD: the staged changes only.
    Staged,
    /// Working tree against the index: the unstaged changes only.
    Unstaged,
}

/// Everything one `git status` call tells the source-control panel.
#[derive(Clone, Debug, Default)]
pub struct RepoState {
    /// Repository root, which can be above the opened workspace folder.
    pub root: PathBuf,
    /// Current branch, or `None` when HEAD is detached or unborn.
    pub branch: Option<String>,
    /// Short commit hash, used as the label when HEAD is detached.
    pub detached: Option<String>,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub changes: Vec<Change>,
    /// True when at least one path is in a conflict state.
    pub conflicted: bool,
    /// Recent commits, newest first.
    pub history: Vec<CommitEntry>,
    /// The absolute Git directory (`.git`, or a worktree's own directory).
    pub git_dir: Option<PathBuf>,
    /// The repository's remotes by name (`origin`...); empty when it has none.
    pub remotes: Vec<String>,
    /// Short hashes of the commits on HEAD that its upstream doesn't have.
    pub outgoing: Vec<String>,
    /// Commits on the upstream that HEAD doesn't have yet (up to 50), newest
    /// first. Known only after a fetch: LightLine never fetches by itself.
    pub incoming: Vec<CommitEntry>,
    /// Work set aside with `git stash`, newest first.
    pub stashes: Vec<Stash>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub oid: String,
    pub time: i64,
    pub message: String,
    pub files: usize,
}

impl RepoState {
    /// What the branch chip shows: branch name, or `@abcd1234` when detached.
    pub fn head_label(&self) -> String {
        if let Some(branch) = &self.branch {
            return branch.clone();
        }
        if let Some(oid) = &self.detached {
            return format!("@{oid}");
        }
        String::new()
    }

    pub fn staged(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|change| change.staged)
    }

    /// Files with work-tree changes. A partially staged file appears in both
    /// lists, which is what the two review sections mean.
    pub fn unstaged(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|change| change.unstaged)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffHunk {
    pub buffer_start: usize,
    pub buffer_len: usize,
    pub head_start: usize,
    pub head_len: usize,
    pub head_lines: Vec<String>,
    pub buffer_lines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GutterDiff {
    pub added: HashSet<usize>,
    pub modified: HashSet<usize>,
    pub deleted: HashSet<usize>,
    pub hunks: Vec<DiffHunk>,
}

impl GutterDiff {
    pub fn hunk_at_line(&self, line: usize) -> Option<&DiffHunk> {
        self.hunks.iter().find(|hunk| {
            if hunk.buffer_len == 0 {
                line == hunk.buffer_start
                    || (hunk.buffer_start > 0 && line == hunk.buffer_start - 1)
            } else {
                line >= hunk.buffer_start && line < hunk.buffer_start + hunk.buffer_len
            }
        })
    }
}

#[derive(Clone, Debug)]
pub struct DiffRow {
    pub changed: bool,
    pub before_number: Option<usize>,
    pub before: String,
    pub after_number: Option<usize>,
    pub after: String,
    pub deleted_at: Option<usize>,
}

pub fn workspace_files(root: &Path) -> Vec<PathBuf> {
    workspace_files_inner(root, None)
}

/// The files under `root` for Quick Open and search: not in `.git`, build
/// and dependency folders, or anything the `.gitignore` files leave out.
fn workspace_files_inner(root: &Path, cancel: Option<&AtomicBool>) -> Vec<PathBuf> {
    let mut pending = vec![(
        root.to_path_buf(),
        0,
        String::new(),
        crate::gitignore::Rules::for_root(root),
    )];
    let mut files = Vec::new();
    while let Some((directory, depth, relative, rules)) = pending.pop() {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            break;
        }
        if depth > MAX_DEPTH || files.len() >= MAX_FILES {
            break;
        }
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                break;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if matches!(
                name.as_ref(),
                ".git" | "target" | "node_modules" | ".venv" | "__pycache__"
            ) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = format!("{relative}{name}");
            if rules.ignores(&path, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    let path = format!("{path}/");
                    let inner = rules.within(&entry.path(), &path);
                    pending.push((entry.path(), depth + 1, path, inner));
                }
            } else if kind.is_file() {
                files.push(entry.path());
                if files.len() >= MAX_FILES {
                    break;
                }
            }
        }
    }
    files.sort();
    files
}

/// `query` as plain text, matching case.
pub fn search_workspace(root: &Path, query: &str) -> Vec<SearchHit> {
    match Matcher::new(query, SearchOptions::default()) {
        Ok(matcher) => search_workspace_with_cancel(root, &matcher, &AtomicBool::new(false)),
        Err(_) => Vec::new(),
    }
}

/// The first `MAX_RESULTS` lines with a match, in file order. Files
/// are read on several threads; each takes the next file in order, and none
/// starts a new one once enough lines are found, so the files read are
/// always a leading run of the list.
pub fn search_workspace_with_cancel(
    root: &Path,
    matcher: &Matcher,
    cancel: &AtomicBool,
) -> Vec<SearchHit> {
    search_workspace_where(root, matcher, cancel, &|_, _| true)
}

/// Like `search_workspace_with_cancel`, keeping only the matches `keep`
/// accepts, given the line and the match's byte in it (each line's first
/// accepted match is the hit).
pub fn search_workspace_where(
    root: &Path,
    matcher: &Matcher,
    cancel: &AtomicBool,
    keep: &(dyn Fn(&str, usize) -> bool + Sync),
) -> Vec<SearchHit> {
    let files = workspace_files_inner(root, Some(cancel));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get().min(8));
    let mut per_file: Vec<(usize, Vec<SearchHit>)> = std::thread::scope(|scope| {
        let searches: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut hits = Vec::new();
                    while !cancel.load(Ordering::Relaxed)
                        && found.load(Ordering::Relaxed) < MAX_RESULTS
                    {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = files.get(index) else {
                            break;
                        };
                        let file_hits = search_file(path, matcher, cancel, keep);
                        if !file_hits.is_empty() {
                            found.fetch_add(file_hits.len(), Ordering::Relaxed);
                            hits.push((index, file_hits));
                        }
                    }
                    hits
                })
            })
            .collect();
        searches
            .into_iter()
            .flat_map(|search| search.join().unwrap_or_default())
            .collect()
    });
    per_file.sort_by_key(|(index, _)| *index);
    per_file
        .into_iter()
        .flat_map(|(_, hits)| hits)
        .take(MAX_RESULTS)
        .collect()
}

/// What Replace All in the Search panel changes: every workspace file whose
/// text on disk has a match (no result limit, unlike the search), with
/// how many times, plus those of `open` that are workspace files whatever
/// they hold, since their unsaved text is what gets replaced. Files the
/// search skips (too large, not UTF-8) are skipped here too. In workspace
/// order; empty if cancelled.
pub fn replace_targets(
    root: &Path,
    matcher: &Matcher,
    open: &[PathBuf],
    cancel: &AtomicBool,
) -> Vec<(PathBuf, usize)> {
    let files = workspace_files_inner(root, Some(cancel));
    // Open tabs' paths can be in another form (`\\?\`, `/`, case).
    let open: Vec<String> = open.iter().map(|path| crate::paths::key(path)).collect();
    let is_open = |path: &Path| open.contains(&crate::paths::key(path));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get().min(8));
    let mut found: Vec<(usize, usize)> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut found = Vec::new();
                    while !cancel.load(Ordering::Relaxed) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = files.get(index) else {
                            break;
                        };
                        let count =
                            if fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES) {
                                fs::read_to_string(path).map_or(0, |content| {
                                    if matcher.may_match(&content) {
                                        content
                                            .lines()
                                            .map(|line| matcher.matches(line).count())
                                            .sum()
                                    } else {
                                        0
                                    }
                                })
                            } else {
                                0
                            };
                        if count > 0 || is_open(path) {
                            found.push((index, count));
                        }
                    }
                    found
                })
            })
            .collect();
        readers
            .into_iter()
            .flat_map(|reader| reader.join().unwrap_or_default())
            .collect()
    });
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    found.sort_unstable();
    found
        .into_iter()
        .map(|(index, count)| (files[index].clone(), count))
        .collect()
}

fn search_file(
    path: &Path,
    matcher: &Matcher,
    cancel: &AtomicBool,
    keep: &(dyn Fn(&str, usize) -> bool + Sync),
) -> Vec<SearchHit> {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.len() <= MAX_FILE_BYTES) {
        return Vec::new();
    }
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    // Most files have no match; one scan of the whole text rules them out.
    if !matcher.may_match(&content) {
        return Vec::new();
    }
    let lines: Vec<&str> = content.lines().collect();
    let mut hits = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        if line_index % 128 == 0 && cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Some((byte, _)) = matcher.matches(line).find(|&(byte, _)| keep(line, byte)) {
            hits.push(SearchHit {
                caller: String::new(),
                path: path.to_path_buf(),
                line: line_index,
                byte,
                preview: line.trim().chars().take(110).collect(),
                context: lines[line_index.saturating_sub(2)..(line_index + 3).min(lines.len())]
                    .iter()
                    .enumerate()
                    .map(|(offset, text)| {
                        (
                            line_index.saturating_sub(2) + offset + 1,
                            text.chars().take(130).collect(),
                        )
                    })
                    .collect(),
            });
            if hits.len() >= MAX_RESULTS {
                break;
            }
        }
    }
    hits
}
pub fn run_tests_stream(
    root: &Path,
    lines: Sender<String>,
    cancel: &AtomicBool,
    pid: &AtomicU32,
) -> Result<(), String> {
    if !root.join("Cargo.toml").is_file() {
        return Err("This workspace has no Cargo.toml. Run is available for Rust projects.".into());
    }
    let mut child = background_command("cargo")
        .args(["test", "--offline"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start cargo: {error}"))?;
    let tree = crate::jobs::ProcessTree::new(&child);
    pid.store(child.id(), Ordering::Relaxed);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out_tx = lines.clone();
    let out_reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = out_tx.send(format!("{line}\n"));
        }
    });
    let err_tx = lines.clone();
    let err_reader = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = err_tx.send(format!("{line}\n"));
        }
    });
    let status = wait_for_child(&mut child, &tree, "cargo", cancel)?;
    let _ = out_reader.join();
    let _ = err_reader.join();
    pid.store(0, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        Err("Stopped by user".into())
    } else if status.success() {
        Ok(())
    } else {
        Err(format!("Test command exited with {status}"))
    }
}

pub fn run_python_file_stream(
    interpreter: &Path,
    file: &Path,
    root: &Path,
    output: Sender<String>,
    input: Receiver<String>,
    cancel: &AtomicBool,
    pid: &AtomicU32,
) -> Result<(), String> {
    if !interpreter.is_file() {
        return Err(format!(
            "Python interpreter does not exist: {}",
            interpreter.display()
        ));
    }
    if !file.is_file() {
        return Err(format!("Python file does not exist: {}", file.display()));
    }
    let mut child = background_command(&interpreter.to_string_lossy())
        .arg("-u")
        .arg(file)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start Python: {error}"))?;
    let tree = crate::jobs::ProcessTree::new(&child);
    pid.store(child.id(), Ordering::Relaxed);
    let mut stdin = child.stdin.take().unwrap();
    let stdin_writer = std::thread::spawn(move || {
        for text in input {
            if stdin.write_all(text.as_bytes()).is_err() || stdin.flush().is_err() {
                break;
            }
        }
    });
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out_reader = stream_reader(stdout, output.clone());
    let err_reader = stream_reader(stderr, output);
    let status = wait_for_child(&mut child, &tree, "Python", cancel)?;
    let _ = out_reader.join();
    let _ = err_reader.join();
    drop(stdin_writer);
    pid.store(0, Ordering::Relaxed);
    if cancel.load(Ordering::Relaxed) {
        Err("Python run stopped by user".into())
    } else if status.success() {
        Ok(())
    } else {
        Err(format!("Python exited with {status}"))
    }
}

fn stream_reader(
    mut reader: impl Read + Send + 'static,
    output: Sender<String>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = [0; 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let text = String::from_utf8_lossy(&buffer[..count]).into_owned();
                    let _ = output.send(text);
                }
                Err(_) => break,
            }
        }
    })
}

fn wait_for_child(
    child: &mut std::process::Child,
    tree: &crate::jobs::ProcessTree,
    name: &str,
    cancel: &AtomicBool,
) -> Result<std::process::ExitStatus, String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            // Everything the run started, not just the program itself.
            tree.kill();
            return child
                .wait()
                .map_err(|error| format!("Could not stop {name}: {error}"));
        }
        match child
            .try_wait()
            .map_err(|error| format!("Could not wait for {name}: {error}"))?
        {
            Some(status) => return Ok(status),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

pub fn python_project_root(file: &Path, workspace_root: Option<&Path>) -> PathBuf {
    file.ancestors()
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
        .or(workspace_root)
        .or_else(|| file.parent())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

pub fn detect_python_interpreter(root: Option<&Path>) -> Option<PathBuf> {
    if let Some(root) = root {
        for folder in root.ancestors().take(10) {
            for candidate in [
                folder.join(".venv").join("Scripts").join("python.exe"),
                folder.join(".venv").join("bin").join("python"),
            ] {
                if candidate.is_file() && crate::paths::may_run_from(folder, ".venv") {
                    return Some(candidate);
                }
            }
        }
    }
    python_on_path()
}

/// `python` can still be Python 2, so it is the second choice.
#[cfg(not(windows))]
fn python_on_path() -> Option<PathBuf> {
    resolve_command("python3").or_else(|| resolve_command("python"))
}

#[cfg(windows)]
fn python_on_path() -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&paths) {
        let display = directory.to_string_lossy();
        if display.contains("WindowsApps") {
            continue;
        }
        for name in ["python.exe", "python3.exe"] {
            let candidate = directory.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Returns true when `name` (e.g. "cargo", "g++") resolves to a file on PATH,
/// so callers can surface a clear "not installed" message instead of letting
/// the child process spawn fail (or, worse, run and crash midway through).
pub fn command_available(name: &str) -> bool {
    resolve_command(name).is_some()
}

/// The full path `name` runs from, searched on PATH the way a Windows shell
/// does: `.exe`, then the `.cmd`/`.bat` launchers npm installs for tools such
/// as `prettier` and `npx`. `Command::new("prettier")` alone never finds
/// those, because it only tries `.exe`. On Linux and macOS, a file that may
/// be run. Looked up in the PATH known so far (`user_path`), so a worker that
/// can wait calls `user_path::complete` first.
pub fn resolve_command(name: &str) -> Option<PathBuf> {
    resolve_command_in(&crate::user_path::path()?, name)
}

/// What to start for the program `name`, by its full path where it is found:
/// npm's `.cmd` launchers aren't by name. A missing one fails to start, as
/// "not found".
pub fn tool(name: &str) -> PathBuf {
    resolve_command(name).unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            // By its bare name, macOS would start its stand-in for a program
            // that isn't installed (`is_stand_in`). Nothing is ever here.
            Path::new("/var/empty").join(name)
        } else {
            name.into()
        }
    })
}

/// The same, but left to the system to find where it does that well.
#[cfg(not(target_os = "macos"))]
pub(crate) fn program_named(name: &str) -> PathBuf {
    name.into()
}

/// The same, but left to the system to find where it does that well.
#[cfg(target_os = "macos")]
pub(crate) fn program_named(name: &str) -> PathBuf {
    if name.contains('/') {
        name.into()
    } else {
        tool(name)
    }
}

/// Whether `path` is one of the programs macOS has in /usr/bin that only
/// pass a call on to Apple's developer tools. Without those, each opens a
/// window that offers to install them, at every start.
#[cfg(target_os = "macos")]
fn is_stand_in(path: &Path) -> bool {
    const PASSED_ON: [&str; 15] = [
        "c++",
        "cc",
        "clang",
        "clang++",
        "clangd",
        "g++",
        "gcc",
        "git",
        "lldb",
        "lldb-dap",
        "make",
        "pip3",
        "python3",
        "sourcekit-lsp",
        "swift",
    ];
    // Where `xcode-select` keeps its choice, and the two it makes itself.
    const TOOLS: [&str; 3] = [
        "/var/db/xcode_select_link",
        "/Library/Developer/CommandLineTools",
        "/Applications/Xcode.app",
    ];
    path.parent() == Some(Path::new("/usr/bin"))
        && path
            .file_name()
            .is_some_and(|name| PASSED_ON.iter().any(|passed| name == *passed))
        && !TOOLS.iter().any(|tools| Path::new(tools).exists())
}

/// Whether `path` is a program that can be started.
#[cfg(windows)]
pub fn is_program(path: &Path) -> bool {
    path.is_file()
}

/// Whether `path` is a program that can be started.
#[cfg(not(windows))]
pub fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    #[cfg(target_os = "macos")]
    if is_stand_in(path) {
        return false;
    }
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

fn resolve_command_in(path_var: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    let candidates: Vec<String> = if !cfg!(windows) || Path::new(name).extension().is_some() {
        vec![name.to_string()]
    } else {
        // An extensionless file next to a .cmd (npm's shell script for Git
        // Bash) isn't runnable on Windows, so it is never a candidate.
        [".exe", ".cmd", ".bat", ".com"]
            .iter()
            .map(|extension| format!("{name}{extension}"))
            .collect()
    };
    std::env::split_paths(path_var).find_map(|directory| {
        candidates
            .iter()
            .map(|candidate| directory.join(candidate))
            .find(|candidate| is_program(candidate))
    })
}

/// Finds a C or C++ compiler on PATH, preferring the one that matches the
/// source language. Returns `None` when no usable toolchain is installed, so
/// the caller can tell the user instead of spawning a command that can't run.
// MSVC's cl.exe is deliberately not offered here: it takes /Fe: instead of
// -o and only works from inside a Developer Command Prompt environment, so
// detecting it on PATH doesn't mean the -o command line below would work.
pub fn detect_c_compiler(is_cpp: bool) -> Option<&'static str> {
    let ordered = if is_cpp {
        ["g++", "clang++"]
    } else {
        ["gcc", "clang"]
    };
    ordered.into_iter().find(|name| command_available(name))
}

/// Runs a syntax-only compile of a single C/C++ file (no object file or
/// binary produced) and turns gcc/clang's diagnostics into the same
/// `Diagnostic` type LSP servers report, so the existing squiggly-underline
/// rendering can show C/C++ errors too without a persistent language server.
pub fn c_syntax_diagnostics(
    file: &Path,
    compiler: &str,
    is_cpp: bool,
) -> Vec<crate::lsp::Diagnostic> {
    let mut command = background_command(compiler);
    command.arg("-fsyntax-only").arg("-Wall");
    if is_cpp {
        command.arg("-std=c++17");
    }
    // The language is said, not left to the file's extension: a file can be
    // run as C or C++ whatever its name (the status bar's language picker).
    command.arg("-x").arg(if is_cpp { "c++" } else { "c" });
    command.arg(file);
    let Ok(output) = command.output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(parse_gcc_diagnostic)
        .collect()
}

// Parses a gcc/clang diagnostic line: "<path>:<line>:<col>: <severity>: <message>".
// The path is split off from the right (not the left) because a Windows path
// carries its own drive-letter colon (e.g. "C:\src\main.cpp:5:10: error: ...").
fn parse_gcc_diagnostic(line: &str) -> Option<crate::lsp::Diagnostic> {
    use crate::lsp::{Diagnostic, Position, Range};
    let (marker, severity) = if line.contains(" error: ") {
        (" error: ", 1u8)
    } else if line.contains(" warning: ") {
        (" warning: ", 2u8)
    } else {
        return None;
    };
    let index = line.find(marker)?;
    let prefix = &line[..index];
    let message = &line[index + marker.len()..];
    let mut parts = prefix.rsplitn(3, ':');
    let column: u32 = parts.next()?.trim().parse().ok()?;
    let line_number: u32 = parts.next()?.trim().parse().ok()?;
    if line_number == 0 {
        return None;
    }
    let character = column.saturating_sub(1);
    let line_index = line_number - 1;
    Some(Diagnostic {
        range: Range {
            start: Position {
                line: line_index,
                character,
            },
            end: Position {
                line: line_index,
                character: character + 1,
            },
        },
        severity,
        message: message.trim().to_string(),
        raw: serde_json::Value::Null,
        origin: None,
    })
}

/// Run Git in `root` and return its standard output.
pub fn git_output(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(root, args)
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err(git_failure(&output));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

// GIT_OPTIONAL_LOCKS=0 stops read-only commands such as `git status` from
// rewriting .git/index to refresh its stat cache. LightLine watches that file
// to notice commits made in a terminal, so its own reads must not touch it.
fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = background_command("git");
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(root)
        .args(["--no-pager", "-c", "core.quotePath=false"])
        .args(args);
    command
}

/// Run a Git command whose path arguments follow the options.
fn git_paths(root: &Path, args: &[&str], paths: &[PathBuf]) -> Result<(), String> {
    let mut command = git_command(root, args);
    for path in paths {
        command.arg(path);
    }
    let output = command
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err(git_failure(&output));
    }
    Ok(())
}

/// Apply a unified diff patch to the Git index or working tree.
pub fn git_apply_patch(root: &Path, patch: &str, cached: bool) -> Result<(), String> {
    let mut args = vec!["apply", "--unidiff-zero", "--whitespace=nowarn"];
    if cached {
        args.push("--cached");
    }
    args.push("-");
    let mut command = git_command(root, &args);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start Git: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| format!("Failed to send patch to Git: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Git apply failed: {e}"))?;
    if !output.status.success() {
        return Err(git_failure(&output));
    }
    Ok(())
}

/// Synthesize a unidiff-zero patch representation for a single hunk.
pub fn hunk_unified_diff(path: &Path, hunk: &DiffHunk) -> String {
    let path_str = crate::paths::with_slashes(path);
    let mut patch = format!("--- a/{path_str}\n+++ b/{path_str}\n");
    let (head_start, head_len) = (hunk.head_start, hunk.head_len);
    let (buf_start, buf_len) = (hunk.buffer_start, hunk.buffer_len);
    let old_range = if head_len == 0 {
        format!("{head_start},0")
    } else {
        format!("{},{head_len}", head_start + 1)
    };
    let new_range = if buf_len == 0 {
        format!("{buf_start},0")
    } else {
        format!("{},{buf_len}", buf_start + 1)
    };
    patch.push_str(&format!("@@ -{old_range} +{new_range} @@\n"));
    for line in &hunk.head_lines {
        patch.push('-');
        patch.push_str(line);
        patch.push('\n');
    }
    for line in &hunk.buffer_lines {
        patch.push('+');
        patch.push_str(line);
        patch.push('\n');
    }
    patch
}

/// What `git diff` says is unstaged in `path`: the patch's header, and its
/// hunks without lines around them.
fn unstaged_hunks(root: &Path, path: &Path) -> Result<(String, Vec<String>), String> {
    let output = git_command(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--unified=0",
            "--",
        ],
    )
    .arg(path)
    .output()
    .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err(git_failure(&output));
    }
    let diff = String::from_utf8(output.stdout)
        .map_err(|_| "Only UTF-8 files can be staged in parts".to_owned())?;
    let mut header = String::new();
    let mut hunks: Vec<String> = Vec::new();
    for line in diff.split_inclusive('\n') {
        if line.starts_with("@@ ") {
            hunks.push(line.to_owned());
        } else if let Some(hunk) = hunks.last_mut() {
            hunk.push_str(line);
        } else {
            header.push_str(line);
        }
    }
    Ok((header, hunks))
}

/// One of several hunks, to be applied without the others. `git diff` counts
/// its new lines as if those above it were applied as well, and that is where
/// `git apply` starts to look when a hunk has no lines around it: the change
/// could land lines away, without an error.
fn alone(hunk: &str) -> Option<String> {
    let (ranges, rest) = hunk.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let count = |range: &str| match range.split_once(',') {
        Some((_, count)) => count.parse::<usize>().ok(),
        None => Some(1),
    };
    let start: usize = old.split(',').next()?.parse().ok()?;
    let (removed, added) = (count(old)?, count(new)?);
    // Without lines on one side, Git names the line before them there.
    let start = match (removed, added) {
        (0, _) => start + 1,
        (_, 0) => start.saturating_sub(1),
        _ => start,
    };
    Some(format!("@@ -{old} +{start},{added} @@{rest}"))
}

/// The lines a hunk takes away (`-`) or adds (`+`).
fn hunk_side(hunk: &str, sign: char) -> Vec<String> {
    hunk.lines()
        .filter_map(|line| line.strip_prefix(sign).map(str::to_owned))
        .collect()
}

/// Stages the `index`th changed block of `path`, as the unstaged diff view
/// shows them. `before` and `after` are that block's lines on screen: a file
/// that changed since is refused. Git's own hunk is applied, so line endings
/// stay as they are.
pub fn stage_block(
    root: &Path,
    path: &Path,
    index: usize,
    before: &[&str],
    after: &[&str],
) -> Result<(), String> {
    let (header, hunks) = unstaged_hunks(root, path)?;
    let hunk = hunks
        .get(index)
        .filter(|hunk| hunk_side(hunk, '-') == before && hunk_side(hunk, '+') == after)
        .ok_or("The file changed since this diff. Open it again.")?;
    let hunk = alone(hunk).ok_or("Git's answer couldn't be read")?;
    git_apply_patch(root, &format!("{header}{hunk}"), true)
}

/// Stages one hunk of the saved file `relative_path`. Git's own hunk is
/// applied, so line endings stay as they are and the lines are the index's.
pub fn stage_hunk(root: &Path, relative_path: &Path, hunk: &DiffHunk) -> Result<(), String> {
    let (header, hunks) = unstaged_hunks(root, relative_path)?;
    // Where the hunk is in the file as it is now, as Git counts.
    let start = hunk.buffer_start + usize::from(hunk.buffer_len > 0);
    let starts_there = |text: &str| {
        text.split('+')
            .nth(1)
            .and_then(|new| new.split([',', ' ']).next())
            .and_then(|line| line.parse().ok())
            == Some(start)
    };
    let same = hunks.iter().find(|text| {
        starts_there(text)
            && hunk_side(text, '-') == hunk.head_lines
            && hunk_side(text, '+') == hunk.buffer_lines
    });
    let Some(text) = same.and_then(|text| alone(text)) else {
        return Err(if hunks.is_empty() {
            "There is nothing unstaged in this file.".into()
        } else {
            // Part of it is staged, say.
            "Git sees this change differently. Stage it from Source Control.".into()
        });
    };
    git_apply_patch(root, &format!("{header}{text}"), true)
}

/// Unstages an individual diff hunk from Git's index by reverse-applying its unified diff.
pub fn unstage_hunk(root: &Path, relative_path: &Path, hunk: &DiffHunk) -> Result<(), String> {
    let patch = hunk_unified_diff(relative_path, hunk);
    let args = [
        "apply",
        "--reverse",
        "--cached",
        "--unidiff-zero",
        "--whitespace=nowarn",
        "-",
    ];
    let mut command = git_command(root, &args);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start Git: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| format!("Failed to send patch to Git: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Git apply reverse failed: {e}"))?;
    if !output.status.success() {
        return Err(git_failure(&output));
    }
    Ok(())
}

fn git_failure(output: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return format!("Git failed ({}).", output.status);
    }
    git_reason(trimmed)
}

/// Git's error text in a few plain words where the cause is common, else
/// its first lines without the blank and decoration ones.
fn git_reason(text: &str) -> String {
    if text.contains("not a git repository") {
        return "This folder isn't a Git repository.".into();
    }
    if text.contains("Author identity unknown") || text.contains("Please tell me who you are") {
        return "Git doesn't know your name and email yet, and puts them in every commit. \
                Set them once in a terminal: git config --global user.name \"Your Name\" \
                and git config --global user.email \"you@example.com\". Then commit again."
            .into();
    }
    if text.contains("unmerged files") || text.contains("unresolved conflict") {
        return "Some files still have merge conflicts. Resolve them, stage the files, then \
                commit."
            .into();
    }
    // A rejected commit or a conflicted merge spreads the reason over several
    // lines; keep enough of them to act on without flooding the status bar.
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("***"))
        .take(4)
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Makes `root` a Git repository (`git init`).
pub fn init_repository(root: &Path) -> Result<(), String> {
    git_output(root, &["init"]).map(|_| ())
}

/// Top level of the repository containing `path`. Opening a subfolder of a
/// repository still needs this, because Git reports paths from the root.
pub fn repo_root(path: &Path) -> Option<PathBuf> {
    let text = git_output(path, &["rev-parse", "--show-toplevel"]).ok()?;
    let line = text.lines().next()?;
    (!line.is_empty()).then(|| PathBuf::from(line))
}

/// Branch, sync state, changed files and recent commits. Paths in `changes`
/// are relative to `state.root`, which can sit above `root` when a subfolder
/// was opened as the workspace.
/// What History lists: how many commits, and only those touching `path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery {
    pub limit: usize,
    pub path: Option<PathBuf>,
}

impl Default for HistoryQuery {
    fn default() -> Self {
        Self {
            limit: HISTORY_PAGE,
            path: None,
        }
    }
}

/// How many commits History shows at first, and adds with Load more.
pub const HISTORY_PAGE: usize = 30;
/// The most commits Load more reaches.
pub const HISTORY_MAX: usize = 1_000;

pub fn repo_state(root: &Path, history: &HistoryQuery) -> Result<RepoState, String> {
    let text = git_output(
        root,
        &[
            "status",
            "--branch",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let mut state = parse_porcelain_v2(&text);
    state.root = repo_root(root).unwrap_or_else(|| root.to_path_buf());
    state.history = log_query(root, history).unwrap_or_default();
    if state.upstream.is_some() {
        if state.ahead > 0 {
            state.outgoing = git_output(root, &["log", "--format=%h", "@{u}..HEAD"])
                .map(|text| text.lines().map(str::to_owned).collect())
                .unwrap_or_default();
        }
        if state.behind > 0 && history.path.is_none() {
            state.incoming = git_output(
                root,
                &[
                    "log",
                    "--max-count=50",
                    "--decorate=full",
                    LOG_FORMAT,
                    "HEAD..@{u}",
                ],
            )
            .map(|text| parse_log(&text))
            .unwrap_or_default();
        }
    }
    state.git_dir = git_output(root, &["rev-parse", "--absolute-git-dir"])
        .ok()
        .and_then(|text| text.lines().next().map(PathBuf::from));
    state.remotes = git_output(root, &["remote"])
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default();
    state.stashes = stashes(root);
    Ok(state)
}

// The newest 20: each one's files take a Git call of their own.
fn stashes(root: &Path) -> Vec<Stash> {
    let list = git_output(
        root,
        &["stash", "list", "-n", "20", "--format=%H%x00%ct%x00%gs"],
    )
    .unwrap_or_default();
    list.lines()
        .filter_map(|line| {
            let mut fields = line.split('\0');
            let (oid, time, subject) = (fields.next()?, fields.next()?, fields.next()?);
            let files = git_output(
                root,
                &["stash", "show", "--include-untracked", "--name-only", oid],
            )
            .map_or(0, |names| names.lines().count());
            // "On main: message" or "WIP on main: 1a2b3c4 last commit".
            let message = match subject.split_once(": ") {
                Some((branch, message)) if branch.starts_with("On ") => message,
                _ => subject,
            };
            Some(Stash {
                oid: oid.to_owned(),
                time: time.parse().unwrap_or(0),
                message: message.to_owned(),
                files,
            })
        })
        .collect()
}

/// Sets every change aside, new files included.
pub fn stash_push(root: &Path, message: &str) -> Result<(), String> {
    let mut args = vec!["stash", "push", "--include-untracked"];
    if !message.trim().is_empty() {
        args.extend(["-m", message.trim()]);
    }
    git_output(root, &args).map(|_| ())
}

/// Puts a stash's changes back and drops it. Git keeps it on a conflict.
/// Found by its commit: `stash@{n}` shifts when another is made elsewhere.
pub fn stash_pop(root: &Path, oid: &str) -> Result<(), String> {
    let list = git_output(root, &["stash", "list", "--format=%H"])?;
    let index = list
        .lines()
        .position(|line| line == oid)
        .ok_or("That stash is gone. Refresh Source Control.")?;
    git_output(root, &["stash", "pop", &format!("stash@{{{index}}}")]).map(|_| ())
}

/// Parse `git status --branch --porcelain=v2 -z`. Records are NUL separated,
/// and a rename carries its original path in the record that follows it.
pub fn parse_porcelain_v2(text: &str) -> RepoState {
    fn field(record: &str, index: usize) -> Option<&str> {
        record.splitn(index + 1, ' ').nth(index).map(str::trim)
    }
    fn change(path: &str, status: &str) -> Change {
        let mut chars = status.chars();
        let index_code = chars.next().unwrap_or('.');
        let work_code = chars.next().unwrap_or('.');
        Change {
            path: PathBuf::from(path),
            status: status.to_owned(),
            old_path: None,
            staged: index_code != '.' && index_code != '?',
            unstaged: (work_code != '.' && work_code != '?') || status.starts_with('?'),
            untracked: status.starts_with('?'),
            unmerged: false,
        }
    }

    let records: Vec<&str> = text
        .split('\0')
        .filter(|record| !record.is_empty())
        .collect();
    let mut state = RepoState::default();
    let mut oid = String::new();
    let mut index = 0;
    while index < records.len() {
        let record = records[index];
        index += 1;
        if let Some(header) = record.strip_prefix("# ") {
            let (key, value) = header.split_once(' ').unwrap_or((header, ""));
            match key {
                "branch.oid" => oid = value.to_owned(),
                "branch.head" => {
                    if value != "(detached)" && value != "(initial)" && !value.is_empty() {
                        state.branch = Some(value.to_owned());
                    }
                }
                "branch.upstream" => state.upstream = Some(value.to_owned()),
                "branch.ab" => {
                    for token in value.split(' ') {
                        if let Some(count) = token.strip_prefix('+') {
                            state.ahead = count.parse().unwrap_or(0);
                        } else if let Some(count) = token.strip_prefix('-') {
                            state.behind = count.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = record.chars().next().unwrap_or_default();
        if kind == '?' {
            if let Some(path) = record.get(2..) {
                state.changes.push(change(path, "??"));
            }
            continue;
        }
        // Each entry lists its fixed fields first, so the path is whatever is
        // left after them and may itself contain spaces. An unmerged entry
        // has four modes and three hashes: `u XY sub m1 m2 m3 mW h1 h2 h3 path`.
        let path_index = match kind {
            '1' => 8,
            '2' => 9,
            'u' => 10,
            _ => continue,
        };
        let Some(status) = record.get(2..4) else {
            continue;
        };
        let Some(path) = field(record, path_index) else {
            continue;
        };
        let mut item = change(path, status);
        item.unmerged = kind == 'u';
        if kind == '2' {
            item.old_path = records.get(index).map(|path| PathBuf::from(*path));
            index += 1;
        }
        state.changes.push(item);
    }
    if state.branch.is_none() && oid.len() >= 8 && !oid.starts_with('(') {
        state.detached = Some(oid[..8].to_owned());
    }
    state.conflicted = state.changes.iter().any(|change| change.unmerged);
    state
}

/// Add files to the index, or everything when `paths` is empty.
pub fn stage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return git_output(root, &["add", "-A"]).map(|_| ());
    }
    git_paths(root, &["add", "--"], paths)
}

/// Drop files from the index without touching the working tree.
pub fn unstage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return git_output(root, &["reset"]).map(|_| ());
    }
    git_paths(root, &["restore", "--staged", "--"], paths)
}

/// Throw away working-tree changes. Untracked files are deleted rather than
/// restored, so callers must confirm first: neither kind is recoverable.
pub fn discard(root: &Path, paths: &[PathBuf], untracked: &[PathBuf]) -> Result<(), String> {
    if !paths.is_empty() {
        git_paths(root, &["restore", "--"], paths)?;
    }
    if !untracked.is_empty() {
        git_paths(root, &["clean", "-f", "--"], untracked)?;
    }
    Ok(())
}

pub fn commit(root: &Path, message: &str) -> Result<(), String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Type a commit message first.".into());
    }
    git_output(root, &["commit", &format!("--message={message}")]).map(|_| ())
}

/// Local branch names with the checked-out one flagged.
pub fn branches(root: &Path) -> Result<Vec<(String, bool)>, String> {
    let text = git_output(root, &["branch", "--format=%(refname:short)\u{1f}%(HEAD)"])?;
    Ok(text
        .lines()
        .filter_map(|line| {
            let (name, head) = line.split_once('\u{1f}')?;
            (!name.is_empty()).then(|| (name.to_owned(), head == "*"))
        })
        .collect())
}

pub fn checkout(root: &Path, branch: &str, create: bool) -> Result<(), String> {
    if create {
        git_output(root, &["switch", "-c", branch]).map(|_| ())
    } else {
        git_output(root, &["switch", "--", branch]).map(|_| ())
    }
}

/// Sync commands run in the terminal panel instead of a hidden child process,
/// so Git's own output and its credential prompt stay visible to the user.
pub fn remote_command(action: RemoteAction) -> &'static str {
    match action {
        RemoteAction::Push => "git push",
        RemoteAction::Pull => "git pull --ff-only",
        RemoteAction::Fetch => "git fetch --all",
    }
}

/// Pushes a branch that has no upstream yet and makes `remote` its upstream,
/// as a PowerShell line (names quoted, since a branch may hold any of `&;$`).
pub fn publish_command(remote: &str, branch: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "''"));
    format!("git push -u {} {}", quote(remote), quote(branch))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteAction {
    Push,
    Pull,
    Fetch,
}

/// `git log`'s format for History: hash, author, time, parents, labels
/// (with `--decorate=full`) and subject, which comes last as it may hold
/// anything.
const LOG_FORMAT: &str = "--pretty=format:%h\u{1f}%an\u{1f}%ct\u{1f}%P\u{1f}%D\u{1f}%s";

/// Short history, newest first.
pub fn log(root: &Path, limit: usize) -> Result<Vec<CommitEntry>, String> {
    log_query(root, &HistoryQuery { limit, path: None })
}

/// History as `query` asks: the branch's last commits, or a file's
/// (following renames).
pub fn log_query(root: &Path, query: &HistoryQuery) -> Result<Vec<CommitEntry>, String> {
    let limit = format!("--max-count={}", query.limit.min(HISTORY_MAX));
    let mut command = git_command(root, &["log", &limit, "--decorate=full", LOG_FORMAT]);
    if let Some(path) = &query.path {
        command.args(["--follow", "--"]).arg(path);
    }
    let output = command
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err("Could not read the history.".into());
    }
    Ok(parse_log(&String::from_utf8_lossy(&output.stdout)))
}

/// Parse `LOG_FORMAT` records, one per line. A time that isn't a number
/// reads as 0, which `short_age` shows as no age at all.
pub fn parse_log(text: &str) -> Vec<CommitEntry> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(6, '\u{1f}');
            let (oid, author, time, parents, refs, subject) = (
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next()?,
                fields.next()?,
            );
            (!oid.is_empty()).then(|| CommitEntry {
                oid: oid.to_owned(),
                author: author.to_owned(),
                time: time.trim().parse().unwrap_or(0),
                subject: subject.to_owned(),
                merge: parents.split_whitespace().count() > 1,
                refs: parse_refs(refs),
            })
        })
        .collect()
}

/// A branch or tag pointing at a commit, as History labels it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRef {
    pub name: String,
    pub kind: RefKind,
    /// A local branch whose remote-tracking branch (`origin/<name>`) points
    /// at the same commit: one label, with a cloud mark.
    pub synced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    /// The checked-out branch.
    Head,
    Local,
    Remote,
    Tag,
}

/// The labels in `%D` with `--decorate=full`: `HEAD -> refs/heads/main,
/// refs/remotes/origin/main, tag: refs/tags/v1`. A local branch and its
/// remote twin become one label; `origin/HEAD` and a bare `HEAD` are left out.
pub fn parse_refs(text: &str) -> Vec<GitRef> {
    let mut refs: Vec<GitRef> = Vec::new();
    let mut remotes: Vec<String> = Vec::new();
    for part in text
        .split(", ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if let Some(name) = part.strip_prefix("HEAD -> refs/heads/") {
            refs.push(GitRef {
                name: name.to_owned(),
                kind: RefKind::Head,
                synced: false,
            });
        } else if let Some(name) = part.strip_prefix("refs/heads/") {
            refs.push(GitRef {
                name: name.to_owned(),
                kind: RefKind::Local,
                synced: false,
            });
        } else if let Some(name) = part.strip_prefix("tag: refs/tags/") {
            refs.push(GitRef {
                name: name.to_owned(),
                kind: RefKind::Tag,
                synced: false,
            });
        } else if let Some(name) = part.strip_prefix("refs/remotes/")
            && !name.ends_with("/HEAD")
        {
            remotes.push(name.to_owned());
        }
    }
    for remote in remotes {
        let twin = remote.split_once('/').and_then(|(_, branch)| {
            refs.iter_mut().find(|git_ref| {
                matches!(git_ref.kind, RefKind::Head | RefKind::Local) && git_ref.name == branch
            })
        });
        match twin {
            Some(local) => local.synced = true,
            None => refs.push(GitRef {
                name: remote,
                kind: RefKind::Remote,
                synced: false,
            }),
        }
    }
    // The checked-out branch first, then other branches, remotes, tags.
    refs.sort_by_key(|git_ref| git_ref.kind as u8);
    refs
}

/// A file a commit changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitFile {
    /// The path after the commit (for a rename, the new one).
    pub path: PathBuf,
    /// `M`, `A`, `D`, `R` (renamed), `C` (copied), `T` (type changed).
    pub status: char,
    /// Lines added and removed; None for a binary file.
    pub added: Option<usize>,
    pub removed: Option<usize>,
}

/// The most files listed under an opened commit.
pub const COMMIT_FILES_SHOWN: usize = 500;

/// The files `oid` changed against its first parent, and how many there
/// are in all (only the first `COMMIT_FILES_SHOWN` are returned).
pub fn commit_files(root: &Path, oid: &str) -> Result<(Vec<CommitFile>, usize), String> {
    let show = |what: &str| {
        git_output(
            root,
            &[
                "-c",
                "core.quotepath=off",
                "show",
                "-m",
                "--first-parent",
                "--format=",
                what,
                oid,
            ],
        )
    };
    let statuses = show("--name-status")?;
    let counts = show("--numstat")?;
    Ok(parse_commit_files(&statuses, &counts))
}

/// `--name-status` and `--numstat` of one commit: the same files in the
/// same order.
pub fn parse_commit_files(statuses: &str, counts: &str) -> (Vec<CommitFile>, usize) {
    let mut counts = counts.lines().filter(|line| !line.trim().is_empty());
    let mut files = Vec::new();
    let mut total = 0;
    for line in statuses.lines().filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split('\t');
        let Some(status) = fields.next().and_then(|code| code.chars().next()) else {
            continue;
        };
        // A rename or copy lists the old path, then the new.
        let Some(path) = fields.next_back() else {
            continue;
        };
        let (added, removed) = counts
            .next()
            .map(|line| {
                let mut numbers = line.split('\t').map(|value| value.parse::<usize>().ok());
                (numbers.next().flatten(), numbers.next().flatten())
            })
            .unwrap_or((None, None));
        total += 1;
        if files.len() < COMMIT_FILES_SHOWN {
            files.push(CommitFile {
                path: PathBuf::from(path),
                status,
                added,
                removed,
            });
        }
    }
    (files, total)
}

/// What the hover card shows about a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitDetails {
    pub author: String,
    pub time: i64,
    /// The whole message, subject and body.
    pub message: String,
    /// "8 files changed, 324 insertions(+), 22 deletions(-)", or empty.
    pub stat: String,
}

pub fn commit_details(root: &Path, oid: &str) -> Result<CommitDetails, String> {
    let text = git_output(
        root,
        &[
            "show",
            "-s",
            "--shortstat",
            "-m",
            "--first-parent",
            "--format=%an%x1f%ct%x1f%B%x1e",
            oid,
        ],
    )?;
    Ok(parse_commit_details(&text))
}

/// `%an<US>%ct<US>%B<RS>`, then `--shortstat`'s line.
pub fn parse_commit_details(text: &str) -> CommitDetails {
    let (head, stat) = text.split_once('\u{1e}').unwrap_or((text, ""));
    let mut fields = head.splitn(3, '\u{1f}');
    CommitDetails {
        author: fields.next().unwrap_or_default().trim().to_owned(),
        time: fields
            .next()
            .and_then(|time| time.trim().parse().ok())
            .unwrap_or(0),
        message: fields.next().unwrap_or_default().trim().to_owned(),
        stat: stat
            .lines()
            .map(str::trim)
            .find(|line| line.contains("changed"))
            .unwrap_or_default()
            .to_owned(),
    }
}

/// What `oid` changed in `path`, against its first parent.
pub fn commit_diff(root: &Path, oid: &str, path: &Path) -> Result<Vec<DiffRow>, String> {
    let output = git_command(
        root,
        &[
            "show",
            "-m",
            "--first-parent",
            "--no-ext-diff",
            "--format=",
            "--unified=2",
            oid,
            "--",
        ],
    )
    .arg(path)
    .output()
    .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err("Could not read the commit's change.".into());
    }
    Ok(parse_diff(&String::from_utf8_lossy(&output.stdout)))
}

/// How long ago `time` was, in one short unit: "now", "5m", "9h", "3d",
/// "2w", "4mo", "1y". Empty when the time is unknown (0).
pub fn short_age(time: i64, now: i64) -> String {
    if time <= 0 {
        return String::new();
    }
    let seconds = (now - time).max(0);
    let (minute, hour, day) = (60, 3_600, 86_400);
    match seconds {
        s if s < minute => "now".into(),
        s if s < hour => format!("{}m", s / minute),
        s if s < day => format!("{}h", s / hour),
        s if s < 14 * day => format!("{}d", s / day),
        s if s < 60 * day => format!("{}w", s / (7 * day)),
        s if s < 365 * day => format!("{}mo", s / (30 * day)),
        s => format!("{}y", s / (365 * day)),
    }
}

#[derive(Clone, Debug)]
pub struct CommitEntry {
    pub oid: String,
    pub author: String,
    /// Committer time, seconds since the Unix epoch (0 when unknown).
    pub time: i64,
    pub subject: String,
    /// More than one parent.
    pub merge: bool,
    /// Branches and tags pointing at it.
    pub refs: Vec<GitRef>,
}

pub fn git_diff(root: &Path, path: &Path, scope: DiffScope) -> Result<Vec<DiffRow>, String> {
    let tracked = git_command(root, &["ls-files", "--error-unmatch", "--"])
        .arg(path)
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?
        .status
        .success();
    if !tracked {
        let text = fs::read_to_string(root.join(path))
            .map_err(|error| format!("Cannot preview this new file: {error}"))?;
        return Ok(text
            .lines()
            .take(2_000)
            .enumerate()
            .map(|(index, line)| DiffRow {
                changed: true,
                before_number: None,
                before: String::new(),
                after_number: Some(index + 1),
                after: line.to_owned(),
                deleted_at: None,
            })
            .collect());
    }
    let mut output = match scope {
        DiffScope::Head => git_command(
            root,
            &["diff", "--no-ext-diff", "--unified=2", "HEAD", "--"],
        ),
        DiffScope::Staged => git_command(
            root,
            &["diff", "--no-ext-diff", "--cached", "--unified=2", "--"],
        ),
        DiffScope::Unstaged => git_command(root, &["diff", "--no-ext-diff", "--unified=2", "--"]),
    };
    let output = output
        .arg(path)
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err("Could not read the Git diff.".into());
    }
    Ok(parse_diff(&String::from_utf8_lossy(&output.stdout)))
}

fn parse_diff(text: &str) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    let (mut old_number, mut new_number) = (0, 0);
    let (mut removed, mut added): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let flush = |rows: &mut Vec<DiffRow>,
                 removed: &mut Vec<String>,
                 added: &mut Vec<String>,
                 old_number: &mut usize,
                 new_number: &mut usize| {
        let count = removed.len().max(added.len());
        for index in 0..count {
            let is_del = removed.get(index).is_some() && added.is_empty();
            rows.push(DiffRow {
                changed: true,
                before_number: removed.get(index).map(|_| *old_number + index),
                before: removed.get(index).cloned().unwrap_or_default(),
                after_number: added.get(index).map(|_| *new_number + index),
                after: added.get(index).cloned().unwrap_or_default(),
                deleted_at: if is_del { Some(*new_number) } else { None },
            });
        }
        *old_number += removed.len();
        *new_number += added.len();
        removed.clear();
        added.clear();
    };
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("@@ -") {
            flush(
                &mut rows,
                &mut removed,
                &mut added,
                &mut old_number,
                &mut new_number,
            );
            let Some((old, rest)) = header.split_once(" +") else {
                continue;
            };
            let Some((new, _)) = rest.split_once(" @@") else {
                continue;
            };
            old_number = old.split(',').next().unwrap_or("0").parse().unwrap_or(0);
            new_number = new.split(',').next().unwrap_or("0").parse().unwrap_or(0);
        } else if let Some(value) = line.strip_prefix('-') {
            if old_number > 0 {
                removed.push(value.to_owned());
            }
        } else if let Some(value) = line.strip_prefix('+')
            && new_number > 0
        {
            added.push(value.to_owned());
        } else if let Some(value) = line.strip_prefix(' ')
            && old_number > 0
            && new_number > 0
        {
            flush(
                &mut rows,
                &mut removed,
                &mut added,
                &mut old_number,
                &mut new_number,
            );
            rows.push(DiffRow {
                changed: false,
                before_number: Some(old_number),
                before: value.to_owned(),
                after_number: Some(new_number),
                after: value.to_owned(),
                deleted_at: None,
            });
            old_number += 1;
            new_number += 1;
        }
        if rows.len() > 2_000 {
            break;
        }
    }
    flush(
        &mut rows,
        &mut removed,
        &mut added,
        &mut old_number,
        &mut new_number,
    );
    rows.truncate(2_000);
    rows
}

/// Rows for the side-by-side diff of two texts, laid out like Git's (two
/// unchanged lines around each change): for comparing a file with one of
/// its Local History versions, without running Git.
pub fn text_diff_rows(before: &str, after: &str) -> Vec<DiffRow> {
    const CONTEXT: usize = 2;
    const MAX_ROWS: usize = 5_000;
    let split = |text: &'_ str| -> Vec<String> {
        text.split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
            .collect()
    };
    let (old, new) = (split(before), split(after));
    let (n, m) = (old.len(), new.len());
    let mut prefix = 0;
    while prefix < n && prefix < m && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < n - prefix && suffix < m - prefix && old[n - 1 - suffix] == new[m - 1 - suffix] {
        suffix += 1;
    }
    let old_mid: Vec<&str> = old[prefix..n - suffix].iter().map(String::as_str).collect();
    let new_mid: Vec<&str> = new[prefix..m - suffix].iter().map(String::as_str).collect();
    let max_d = (GUTTER_DIFF_BUDGET / (old_mid.len() + new_mid.len()).max(1)).max(8);
    let middle = myers_line_ops(&old_mid, &new_mid, max_d).unwrap_or_else(|| {
        // Too different to line up: everything between reads as replaced.
        let mut ops = vec![LineOp::Delete; old_mid.len()];
        ops.resize(old_mid.len() + new_mid.len(), LineOp::Insert);
        ops
    });
    let mut ops = vec![LineOp::Equal; prefix];
    ops.extend(middle);
    ops.extend(std::iter::repeat_n(LineOp::Equal, suffix));

    // An unchanged line is shown when a change is within CONTEXT lines.
    let near_change: Vec<bool> = {
        let changed: Vec<bool> = ops.iter().map(|op| *op != LineOp::Equal).collect();
        (0..ops.len())
            .map(|i| {
                let from = i.saturating_sub(CONTEXT);
                let to = (i + CONTEXT + 1).min(ops.len());
                changed[from..to].iter().any(|c| *c)
            })
            .collect()
    };
    let mut rows = Vec::new();
    let (mut old_at, mut new_at) = (0, 0);
    let (mut removed, mut added): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    // `next_new` is the after side's next line, where a pure deletion sits.
    let flush = |rows: &mut Vec<DiffRow>,
                 removed: &mut Vec<usize>,
                 added: &mut Vec<usize>,
                 next_new: usize| {
        for index in 0..removed.len().max(added.len()) {
            let before = removed.get(index).copied();
            let after = added.get(index).copied();
            rows.push(DiffRow {
                changed: true,
                before_number: before.map(|line| line + 1),
                before: before.map(|line| old[line].clone()).unwrap_or_default(),
                after_number: after.map(|line| line + 1),
                after: after.map(|line| new[line].clone()).unwrap_or_default(),
                deleted_at: added.is_empty().then_some(next_new + 1),
            });
        }
        removed.clear();
        added.clear();
    };
    for (index, op) in ops.iter().enumerate() {
        match op {
            LineOp::Delete => {
                removed.push(old_at);
                old_at += 1;
            }
            LineOp::Insert => {
                added.push(new_at);
                new_at += 1;
            }
            LineOp::Equal => {
                if !removed.is_empty() || !added.is_empty() {
                    flush(&mut rows, &mut removed, &mut added, new_at);
                }
                if near_change[index] {
                    rows.push(DiffRow {
                        changed: false,
                        before_number: Some(old_at + 1),
                        before: old[old_at].clone(),
                        after_number: Some(new_at + 1),
                        after: new[new_at].clone(),
                        deleted_at: None,
                    });
                }
                old_at += 1;
                new_at += 1;
            }
        }
        if rows.len() >= MAX_ROWS {
            break;
        }
    }
    flush(&mut rows, &mut removed, &mut added, new_at);
    rows.truncate(MAX_ROWS);
    rows
}

/// Reads the HEAD content of `path` from git in `root`.
pub fn git_head_text(root: &Path, path: &Path) -> Result<String, String> {
    let spec = format!("HEAD:{}", crate::paths::with_slashes(path));
    let output = git_command(root, &["show", &spec])
        .output()
        .map_err(|error| format!("Could not start Git: {error}"))?;
    if !output.status.success() {
        return Err("File not found in HEAD".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// One commit in a blame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameCommit {
    pub sha: String,
    pub author: String,
    /// Seconds since 1970.
    pub time: i64,
    pub summary: String,
}

impl BlameCommit {
    /// Git's name for lines not committed yet: all zeros.
    pub fn uncommitted(&self) -> bool {
        self.sha.bytes().all(|byte| byte == b'0')
    }
}

/// Who last changed each line of a file as of HEAD.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blame {
    pub commits: Vec<BlameCommit>,
    /// Per HEAD line (0-based), an index into `commits`.
    pub lines: Vec<Option<u32>>,
}

impl Blame {
    pub fn line(&self, line: usize) -> Option<&BlameCommit> {
        let index = (*self.lines.get(line)?)?;
        self.commits.get(index as usize)
    }
}

/// `git blame` of `path` (relative to `root`) as of HEAD.
pub fn git_blame(root: &Path, path: &Path) -> Result<Blame, String> {
    let relative = crate::paths::with_slashes(path);
    let text = git_output(root, &["blame", "--incremental", "HEAD", "--", &relative])?;
    Ok(parse_blame_incremental(&text))
}

/// Parses `git blame --incremental`: groups of "<sha> <source line> <line>
/// <count>", then the commit's headers the first time it appears, ending in
/// "filename".
pub fn parse_blame_incremental(text: &str) -> Blame {
    let mut blame = Blame::default();
    let mut index_of: std::collections::HashMap<String, u32> = Default::default();
    let mut current: Option<u32> = None;
    for line in text.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key.len() == 40 && key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            let numbers: Vec<usize> = value
                .split(' ')
                .filter_map(|part| part.parse().ok())
                .collect();
            let [_, first, count] = numbers[..] else {
                current = None;
                continue;
            };
            let next = blame.commits.len() as u32;
            let index = *index_of.entry(key.to_string()).or_insert_with(|| {
                blame.commits.push(BlameCommit {
                    sha: key.to_string(),
                    ..BlameCommit::default()
                });
                next
            });
            current = Some(index);
            let (from, to) = (first.saturating_sub(1), first.saturating_sub(1) + count);
            if blame.lines.len() < to {
                blame.lines.resize(to, None);
            }
            blame.lines[from..to].fill(Some(index));
            continue;
        }
        let Some(commit) = current.and_then(|index| blame.commits.get_mut(index as usize)) else {
            continue;
        };
        match key {
            "author" => commit.author = value.to_string(),
            "author-time" => commit.time = value.parse().unwrap_or(0),
            "summary" => commit.summary = value.to_string(),
            _ => {}
        }
    }
    blame
}

/// Upper bound on Myers diff work per call (edit distance x trimmed lines),
/// so a live recompute after a keystroke stays within a few milliseconds
/// even on a large file. Past it, the changed region is marked as a whole.
const GUTTER_DIFF_BUDGET: usize = 2_000_000;

#[derive(Clone, Copy, PartialEq)]
enum LineOp {
    Equal,
    Delete,
    Insert,
}

// Myers' O((N+M)D) shortest edit script. Returns None when the edit
// distance exceeds `max_d`.
fn myers_line_ops(a: &[&str], b: &[&str], max_d: usize) -> Option<Vec<LineOp>> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let max = (n + m) as usize;
    let offset = max as isize + 1;
    let mut v = vec![0isize; 2 * max + 3];
    // trace[d] holds V for diagonals -d..=d after step d.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut end_d = None;
    'search: for d in 0..=max.min(max_d) as isize {
        let mut k = -d;
        while k <= d {
            let index = (offset + k) as usize;
            let mut x = if k == -d || (k != d && v[index - 1] < v[index + 1]) {
                v[index + 1]
            } else {
                v[index - 1] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x >= n && y >= m {
                trace.push(v[(offset - d) as usize..=(offset + d) as usize].to_vec());
                end_d = Some(d);
                break 'search;
            }
            k += 2;
        }
        trace.push(v[(offset - d) as usize..=(offset + d) as usize].to_vec());
    }
    let end_d = end_d?;

    let mut ops = Vec::with_capacity((n + m) as usize);
    let (mut x, mut y) = (n, m);
    for d in (1..=end_d).rev() {
        let previous = &trace[(d - 1) as usize];
        let at = |k: isize| previous[(k + d - 1) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            ops.push(LineOp::Equal);
            x -= 1;
            y -= 1;
        }
        ops.push(if x == prev_x {
            LineOp::Insert
        } else {
            LineOp::Delete
        });
        x = prev_x;
        y = prev_y;
    }
    while x > 0 && y > 0 {
        ops.push(LineOp::Equal);
        x -= 1;
        y -= 1;
    }
    ops.reverse();
    Some(ops)
}

// Marks one changed region: `inserted` buffer lines starting at buffer line
// `at`, replacing `removed` HEAD lines. Pure insertions are added, pure
// removals leave a deletion marker on the following line, and anything
// mixed is modified.
fn mark_gutter_hunk(
    diff: &mut GutterDiff,
    at: usize,
    removed: usize,
    inserted: usize,
    buffer_len: usize,
) {
    if inserted == 0 {
        if removed > 0 && buffer_len > 0 {
            diff.deleted.insert(at.min(buffer_len - 1));
        }
        return;
    }
    let target = if removed == 0 {
        &mut diff.added
    } else {
        &mut diff.modified
    };
    target.extend(at..at + inserted);
}

/// Compares the buffer against its HEAD text for the editor gutter: lines
/// added, lines modified, and lines that follow a deletion. Each changed
/// region is classified on its own, so unchanged lines between two edits are
/// never marked.
pub fn compute_gutter_diff(head_text: &str, buf_lines: &[String]) -> GutterDiff {
    match gutter_work(head_text, buf_lines) {
        GutterWork::Done(diff) => diff,
        GutterWork::Job(job) => job.run(),
    }
}

/// A gutter diff split in two: the lines the buffer shares with its HEAD text
/// at the start and the end are compared in place, without copying, which is
/// cheap enough for the UI thread; what differs in between is copied into a
/// job that can run on another thread. While typing that's a line or two:
/// copying every line of the file for each diff was the costly part.
pub enum GutterWork {
    Done(GutterDiff),
    Job(GutterJob),
}

pub struct GutterJob {
    prefix: usize,
    buffer_len: usize,
    old: Vec<String>,
    new: Vec<String>,
}

impl GutterJob {
    /// How many lines differ, HEAD's and the buffer's together.
    pub fn lines(&self) -> usize {
        self.old.len() + self.new.len()
    }

    pub fn run(self) -> GutterDiff {
        let old: Vec<&str> = self.old.iter().map(String::as_str).collect();
        let new: Vec<&str> = self.new.iter().map(String::as_str).collect();
        diff_between(self.prefix, &old, &new, self.buffer_len)
    }
}

pub fn gutter_work(head_text: &str, buf_lines: &[String]) -> GutterWork {
    // Split exactly the way Document does ("a\n" is two lines, "a" and ""),
    // so a file's final newline never reads as an added line.
    let head_lines: Vec<&str> = head_text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let (n, m) = (head_lines.len(), buf_lines.len());

    let mut prefix = 0;
    while prefix < n && prefix < m && head_lines[prefix] == buf_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < n - prefix
        && suffix < m - prefix
        && head_lines[n - 1 - suffix] == buf_lines[m - 1 - suffix]
    {
        suffix += 1;
    }
    let old = &head_lines[prefix..n - suffix];
    let new = &buf_lines[prefix..m - suffix];
    if old.is_empty() && new.is_empty() {
        return GutterWork::Done(GutterDiff::default());
    }
    GutterWork::Job(GutterJob {
        prefix,
        buffer_len: m,
        old: old.iter().map(|line| (*line).to_owned()).collect(),
        new: new.to_vec(),
    })
}

// Classifies the lines between the shared start (`prefix` lines) and end.
fn diff_between(prefix: usize, old: &[&str], new: &[&str], m: usize) -> GutterDiff {
    let mut diff = GutterDiff::default();
    let max_d = (GUTTER_DIFF_BUDGET / (old.len() + new.len()).max(1)).max(8);
    let Some(ops) = myers_line_ops(old, new, max_d) else {
        mark_gutter_hunk(&mut diff, prefix, old.len(), new.len(), m);
        diff.hunks.push(DiffHunk {
            buffer_start: prefix,
            buffer_len: new.len(),
            head_start: prefix,
            head_len: old.len(),
            head_lines: old.iter().map(|s| s.to_string()).collect(),
            buffer_lines: new.iter().map(|s| s.to_string()).collect(),
        });
        return diff;
    };

    let mut line = prefix;
    let mut head_line = prefix;
    let (mut removed, mut inserted, mut hunk_start) = (0, 0, prefix);
    let mut hunk_head_start = prefix;
    for op in ops {
        match op {
            LineOp::Equal => {
                if removed + inserted > 0 {
                    mark_gutter_hunk(&mut diff, hunk_start, removed, inserted, m);
                    let head_slice =
                        &old[(hunk_head_start - prefix)..(hunk_head_start - prefix + removed)];
                    let buf_slice = &new[(hunk_start - prefix)..(hunk_start - prefix + inserted)];
                    diff.hunks.push(DiffHunk {
                        buffer_start: hunk_start,
                        buffer_len: inserted,
                        head_start: hunk_head_start,
                        head_len: removed,
                        head_lines: head_slice.iter().map(|s| s.to_string()).collect(),
                        buffer_lines: buf_slice.iter().map(|s| s.to_string()).collect(),
                    });
                    removed = 0;
                    inserted = 0;
                }
                line += 1;
                head_line += 1;
                hunk_start = line;
                hunk_head_start = head_line;
            }
            LineOp::Delete => {
                removed += 1;
                head_line += 1;
            }
            LineOp::Insert => {
                inserted += 1;
                line += 1;
            }
        }
    }
    if removed + inserted > 0 {
        mark_gutter_hunk(&mut diff, hunk_start, removed, inserted, m);
        let head_slice = &old[(hunk_head_start - prefix)..(hunk_head_start - prefix + removed)];
        let buf_slice = &new[(hunk_start - prefix)..(hunk_start - prefix + inserted)];
        diff.hunks.push(DiffHunk {
            buffer_start: hunk_start,
            buffer_len: inserted,
            head_start: hunk_head_start,
            head_len: removed,
            head_lines: head_slice.iter().map(|s| s.to_string()).collect(),
            buffer_lines: buf_slice.iter().map(|s| s.to_string()).collect(),
        });
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_snapshot_roundtrips_untitled_missing_and_existing_files() {
        let root = temp_dir("session-recovery");
        let file = root.join("existing.txt");
        fs::write(&file, "original").unwrap();
        let view = SessionView {
            cursor: (0, 3),
            anchor: None,
            first_line: 0,
        };
        let session = Session {
            root: Some(root.clone()),
            active: 2,
            tabs: vec![
                SessionTab {
                    path: Some(file.clone()),
                    recovery: None,
                    stamp: None,
                    views: [view.clone(), view.clone()],
                },
                SessionTab {
                    path: Some(root.join("deleted.txt")),
                    recovery: Some("recover deleted".into()),
                    stamp: Some((1, 2, 3)),
                    views: [view.clone(), view.clone()],
                },
                SessionTab {
                    path: None,
                    recovery: Some("untitled 👩‍💻\ntext".into()),
                    stamp: None,
                    views: [view.clone(), view],
                },
            ],
            ai_width: Some(512),
        };
        let path = root.join("session.json");
        save_session_at(&path, &session).unwrap();
        assert_eq!(
            session_from_value(&serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()),
            session
        );
        let mut newer = session.clone();
        newer.tabs[2].recovery = Some("newer text".into());
        save_session_at(&path, &newer).unwrap();
        assert_eq!(
            session_from_value(&serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()),
            newer
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "original");
        assert!(
            !path
                .with_extension(format!("{}.tmp", std::process::id()))
                .exists()
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn old_session_format_remains_readable() {
        let root = temp_dir("old-session");
        let file = root.join("existing.txt");
        fs::write(&file, "original").unwrap();
        let old = serde_json::json!({ "tabs": [{"path": file}], "active": 0 });
        let session = session_from_value(&old);
        assert_eq!(session.tabs.len(), 1);
        assert!(session.tabs[0].recovery.is_none());
        assert!(session.tabs[0].stamp.is_none());
        fs::remove_dir_all(root).unwrap();
    }

    use std::sync::Arc;
    use std::sync::mpsc;

    #[test]
    fn stash_sets_work_aside_and_brings_it_back() {
        let root = temp_dir("stash");
        let git = |args: &[&str]| git_output(&root, args).unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.com"]);
        fs::write(root.join("a.txt"), "1\n").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "--quiet", "-m", "x"]);
        fs::write(root.join("a.txt"), "2\n").unwrap();
        fs::write(root.join("new.txt"), "n\n").unwrap();
        stash_push(&root, "half done").unwrap();
        let list = stashes(&root);
        assert_eq!((list[0].message.as_str(), list[0].files), ("half done", 2));
        assert!(!root.join("new.txt").exists());
        stash_pop(&root, &list[0].oid).unwrap();
        assert!(root.join("new.txt").exists());
        assert!(stashes(&root).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stages_one_changed_block() {
        let root = temp_dir("stage-block");
        let git = |args: &[&str]| git_output(&root, args).unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.com"]);
        fs::write(root.join("a.txt"), "1\n2\n3\n").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "--quiet", "-m", "x"]);
        fs::write(root.join("a.txt"), "one\n2\nthree\n").unwrap();
        let path = Path::new("a.txt");
        assert!(stage_block(&root, path, 1, &["old"], &["three"]).is_err());
        stage_block(&root, path, 1, &["3"], &["three"]).unwrap();
        assert_eq!(git(&["show", ":a.txt"]), "1\n2\nthree\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stages_the_hunk_at_the_caret_with_its_line_endings() {
        let root = temp_dir("stage-hunk");
        let git = |args: &[&str]| git_output(&root, args).unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.com"]);
        fs::create_dir(root.join("src")).unwrap();
        let path = Path::new("src/a.txt");
        fs::write(root.join(path), "1\r\n2\r\n3\r\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "x"]);
        fs::write(root.join(path), "one\r\n2\r\nnew\r\n3\r\n").unwrap();
        let lines = |lines: &[&str]| lines.iter().map(|line| line.to_string()).collect();
        // A line added after the second, as the editor counts: from 0.
        let mut hunk = DiffHunk {
            buffer_start: 2,
            buffer_len: 1,
            head_start: 2,
            head_len: 0,
            head_lines: Vec::new(),
            buffer_lines: lines(&["new"]),
        };
        stage_hunk(&root, path, &hunk).unwrap();
        assert_eq!(git(&["show", ":src/a.txt"]), "1\r\n2\r\nnew\r\n3\r\n");
        hunk = DiffHunk {
            buffer_start: 0,
            buffer_len: 1,
            head_start: 0,
            head_len: 1,
            head_lines: lines(&["1"]),
            buffer_lines: lines(&["one"]),
        };
        stage_hunk(&root, path, &hunk).unwrap();
        assert_eq!(git(&["show", ":src/a.txt"]), "one\r\n2\r\nnew\r\n3\r\n");
        // Nothing is left to stage.
        assert!(stage_hunk(&root, path, &hunk).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_hunk_is_staged_where_it_belongs_whatever_is_above() {
        let root = temp_dir("stage-shifted");
        let git = |args: &[&str]| git_output(&root, args).unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.name", "t"]);
        git(&["config", "user.email", "t@example.com"]);
        let path = Path::new("a.txt");
        // Lines that are all alike, so nothing but the number says which.
        let before: Vec<String> = ["first", "second"]
            .into_iter()
            .map(String::from)
            .chain((0..20).map(|n| if n % 2 == 0 { "{" } else { "}" }.into()))
            .collect();
        let text = |lines: &[String]| lines.join("\n") + "\n";
        let changes: [(usize, usize, &[&str]); 3] =
            [(10, 0, &["new"]), (9, 1, &["changed"]), (9, 1, &[])];
        for (at, removed, added) in changes {
            // The one that changes is told apart, so Git sees one change there.
            let mut before = before.clone();
            before[9] = "ninth".into();
            fs::write(root.join(path), text(&before)).unwrap();
            git(&["add", "a.txt"]);
            let mut wanted = before.clone();
            wanted.splice(at..at + removed, added.iter().map(|line| line.to_string()));
            for above in [&["a", "b", "c"][..], &[]] {
                fs::write(root.join(path), text(&before)).unwrap();
                git(&["add", "a.txt"]);
                let mut now = wanted.clone();
                now.splice(0..1, above.iter().map(|line| line.to_string()));
                fs::write(root.join(path), text(&now)).unwrap();
                let taken: Vec<&str> = before[at..at + removed].iter().map(|l| &**l).collect();
                stage_block(&root, path, 1, &taken, added).unwrap();
                assert_eq!(git(&["show", ":a.txt"]), text(&wanted), "{at} {above:?}");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    fn temp_dir(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "lightline-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[cfg(not(windows))]
    fn find_python() -> Option<PathBuf> {
        python_on_path()
    }

    #[cfg(windows)]
    fn find_python() -> Option<PathBuf> {
        for name in ["python", "python3"] {
            let output = Command::new("where").arg(name).output().ok()?;
            if output.status.success() {
                let first = String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .map(PathBuf::from);
                if let Some(path) = first
                    && path.is_file()
                {
                    return Some(path);
                }
            }
        }
        None
    }

    fn drain(rx: Receiver<String>) -> String {
        rx.into_iter().collect()
    }

    #[cfg(not(windows))]
    #[test]
    fn resolve_command_finds_only_what_may_be_run() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_dir("resolve-program");
        let (notes, tools) = (root.join("notes"), root.join("tools"));
        for folder in [&notes, &tools] {
            fs::create_dir_all(folder.join("folder")).unwrap();
            fs::write(folder.join("prettier"), "").unwrap();
        }
        let program = tools.join("prettier");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let path_var = std::env::join_paths([&notes, &tools]).unwrap();
        assert_eq!(resolve_command_in(&path_var, "prettier"), Some(program));
        assert_eq!(resolve_command_in(&path_var, "folder"), None);
        assert_eq!(resolve_command_in(&path_var, "missing"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn resolve_command_finds_npm_cmd_launchers_but_not_their_shell_scripts() {
        let root = temp_dir("resolve-command");
        let (npm, tools) = (root.join("npm"), root.join("tools"));
        fs::create_dir_all(&npm).unwrap();
        fs::create_dir_all(&tools).unwrap();
        // What `npm install -g prettier` leaves: a shell script and a .cmd.
        fs::write(npm.join("prettier"), "").unwrap();
        fs::write(npm.join("prettier.cmd"), "").unwrap();
        fs::write(tools.join("git.exe"), "").unwrap();
        fs::write(tools.join("only-script"), "").unwrap();
        let path_var = std::env::join_paths([&npm, &tools]).unwrap();
        assert_eq!(
            resolve_command_in(&path_var, "prettier"),
            Some(npm.join("prettier.cmd"))
        );
        assert_eq!(
            resolve_command_in(&path_var, "git"),
            Some(tools.join("git.exe"))
        );
        assert_eq!(resolve_command_in(&path_var, "only-script"), None);
        assert_eq!(resolve_command_in(&path_var, "missing"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn python_project_root_prefers_the_nearest_project_marker() {
        let root = temp_dir("python-root");
        fs::create_dir_all(root.join("pkg/sub")).unwrap();
        fs::write(root.join("pyproject.toml"), "").unwrap();
        let file = root.join("pkg/sub/script.py");
        fs::write(&file, "print('hi')\n").unwrap();
        assert_eq!(python_project_root(&file, None), root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn python_project_root_detects_a_virtual_environment_marker() {
        let root = temp_dir("python-root-venv");
        fs::create_dir_all(root.join(".venv/Scripts")).unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        let file = root.join("app/script.py");
        fs::write(&file, "print('hi')\n").unwrap();
        assert_eq!(python_project_root(&file, None), root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn detect_python_interpreter_prefers_a_project_virtual_environment() {
        let root = temp_dir("python-detect-venv");
        fs::create_dir_all(root.join(".venv").join("Scripts")).unwrap();
        let venv_python = root.join(".venv").join("Scripts").join("python.exe");
        fs::write(&venv_python, "").unwrap();
        fs::create_dir_all(root.join("app")).unwrap();
        assert_eq!(
            detect_python_interpreter(Some(&root.join("app"))),
            Some(venv_python)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_python_file_stream_handles_paths_containing_spaces() {
        let Some(python) = find_python() else {
            return;
        };
        let root = temp_dir("python run with spaces");
        let file = root.join("my script.py");
        fs::write(&file, "print('spaces ok')\n").unwrap();
        let (output_tx, output_rx) = mpsc::channel();
        let (_input_tx, input_rx) = mpsc::channel();
        let result = run_python_file_stream(
            &python,
            &file,
            &root,
            output_tx,
            input_rx,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
        );
        assert!(result.is_ok(), "unexpected error: {result:?}");
        assert!(drain(output_rx).contains("spaces ok"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn python_project_root_falls_back_to_workspace_then_file_parent() {
        let root = temp_dir("python-root-fallback");
        let file = root.join("loose_script.py");
        fs::write(&file, "print('hi')\n").unwrap();
        let workspace = temp_dir("python-workspace");
        let enclosing_marker = file
            .ancestors()
            .skip(1)
            .take(10)
            .find(|dir| dir.join(".git").exists())
            .map(Path::to_owned);
        assert_eq!(
            python_project_root(&file, Some(&workspace)),
            enclosing_marker.clone().unwrap_or(workspace.clone())
        );
        assert_eq!(
            python_project_root(&file, None),
            enclosing_marker.unwrap_or(root.clone())
        );
        fs::remove_dir_all(&root).unwrap();
        fs::remove_dir_all(&workspace).unwrap();
    }

    #[test]
    fn run_python_file_stream_rejects_a_missing_interpreter_or_file() {
        let (output_tx, output_rx) = mpsc::channel();
        let (_input_tx, input_rx) = mpsc::channel();
        let missing_interpreter = Path::new("Z:/definitely/missing/python.exe");
        let root = temp_dir("python-missing-interpreter");
        let file = root.join("script.py");
        fs::write(&file, "print('hi')\n").unwrap();
        let result = run_python_file_stream(
            missing_interpreter,
            &file,
            &root,
            output_tx,
            input_rx,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
        );
        assert!(result.is_err());
        drop(output_rx);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_python_file_stream_streams_output_and_succeeds() {
        let Some(python) = find_python() else {
            return;
        };
        let root = temp_dir("python-run-success");
        let file = root.join("script.py");
        fs::write(
            &file,
            "print('line one')\nimport sys\nprint('line two', file=sys.stderr)\n",
        )
        .unwrap();
        let (output_tx, output_rx) = mpsc::channel();
        let (_input_tx, input_rx) = mpsc::channel();
        let pid = AtomicU32::new(0);
        let result = run_python_file_stream(
            &python,
            &file,
            &root,
            output_tx,
            input_rx,
            &AtomicBool::new(false),
            &pid,
        );
        assert!(result.is_ok(), "unexpected error: {result:?}");
        assert_eq!(pid.load(Ordering::Relaxed), 0);
        let text = drain(output_rx);
        assert!(text.contains("line one"));
        assert!(text.contains("line two"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_python_file_stream_reports_a_traceback_and_nonzero_exit() {
        let Some(python) = find_python() else {
            return;
        };
        let root = temp_dir("python-run-error");
        let file = root.join("script.py");
        fs::write(&file, "raise ValueError('boom')\n").unwrap();
        let (output_tx, output_rx) = mpsc::channel();
        let (_input_tx, input_rx) = mpsc::channel();
        let result = run_python_file_stream(
            &python,
            &file,
            &root,
            output_tx,
            input_rx,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
        );
        assert!(result.is_err());
        let text = drain(output_rx);
        assert!(text.contains("ValueError"));
        assert!(text.contains("boom"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_python_file_stream_reads_stdin_input() {
        let Some(python) = find_python() else {
            return;
        };
        let root = temp_dir("python-run-input");
        let file = root.join("script.py");
        fs::write(&file, "name = input('name? ')\nprint('hello ' + name)\n").unwrap();
        let (output_tx, output_rx) = mpsc::channel();
        let (input_tx, input_rx) = mpsc::channel();
        input_tx.send("LightLine\n".to_string()).unwrap();
        let result = run_python_file_stream(
            &python,
            &file,
            &root,
            output_tx,
            input_rx,
            &AtomicBool::new(false),
            &AtomicU32::new(0),
        );
        assert!(result.is_ok(), "unexpected error: {result:?}");
        let text = drain(output_rx);
        assert!(text.contains("hello LightLine"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn run_python_file_stream_can_be_cancelled_while_running() {
        let Some(python) = find_python() else {
            return;
        };
        let root = temp_dir("python-run-cancel");
        let file = root.join("script.py");
        fs::write(
            &file,
            "import time\nfor _ in range(600):\n    time.sleep(0.1)\n",
        )
        .unwrap();
        let (output_tx, output_rx) = mpsc::channel();
        let (_input_tx, input_rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let pid = Arc::new(AtomicU32::new(0));
        let run_cancel = cancel.clone();
        let run_pid = pid.clone();
        let run_root = root.clone();
        let handle = std::thread::spawn(move || {
            run_python_file_stream(
                &python,
                &file,
                &run_root,
                output_tx,
                input_rx,
                &run_cancel,
                &run_pid,
            )
        });
        while pid.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        cancel.store(true, Ordering::Relaxed);
        let result = handle.join().unwrap();
        assert!(result.is_err());
        assert_eq!(pid.load(Ordering::Relaxed), 0);
        drop(output_rx);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn text_diff_rows_show_changes_with_two_lines_around_them() {
        let before = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let after = "a\nb\nc\nd\nE\nf\ng\nh\nnew\n";
        let rows = text_diff_rows(before, after);
        let shown: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.before_number,
                    r.before.as_str(),
                    r.after_number,
                    r.after.as_str(),
                    r.changed,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (Some(3), "c", Some(3), "c", false),
                (Some(4), "d", Some(4), "d", false),
                (Some(5), "e", Some(5), "E", true),
                (Some(6), "f", Some(6), "f", false),
                (Some(7), "g", Some(7), "g", false),
                (Some(8), "h", Some(8), "h", false),
                (None, "", Some(9), "new", true),
                (Some(9), "", Some(10), "", false),
            ]
        );
    }

    #[test]
    fn text_diff_rows_mark_where_lines_were_deleted() {
        let rows = text_diff_rows("keep\ngone\nstay", "keep\nstay");
        let deleted: Vec<_> = rows.iter().filter(|r| r.changed).collect();
        assert_eq!(deleted.len(), 1);
        assert_eq!(deleted[0].before, "gone");
        assert_eq!(deleted[0].after_number, None);
        assert_eq!(deleted[0].deleted_at, Some(2));
        assert!(text_diff_rows("same\r\ntext", "same\ntext").is_empty());
    }

    #[test]
    fn parses_aligned_change_hunks() {
        let diff = "@@ -4,2 +4,3 @@\n-old one\n-old two\n+new one\n+new two\n+new three\n";
        let rows = parse_diff(diff);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].before_number, Some(4));
        assert_eq!(rows[0].after_number, Some(4));
        assert_eq!(rows[2].before_number, None);
        assert_eq!(rows[2].after_number, Some(6));
    }

    #[test]
    fn keeps_context_separate_from_changed_lines() {
        let rows = parse_diff("@@ -2,3 +2,3 @@\n keep\n-old\n+new\n after\n");
        assert_eq!(rows.len(), 3);
        assert!(!rows[0].changed);
        assert!(rows[1].changed);
        assert_eq!(rows[1].before_number, Some(3));
        assert_eq!(rows[1].after_number, Some(3));
        assert!(!rows[2].changed);
    }

    #[test]
    fn searches_project_files_without_generated_directories() {
        let root = std::env::temp_dir().join(format!(
            "lightline-workflow-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("src/main.rs"), "first\nfind this\n").unwrap();
        fs::write(root.join("target/generated.rs"), "find this\n").unwrap();
        let hits = search_workspace(&root, "find");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, 1);
        assert_eq!(hits[0].byte, 0);
        let find = Matcher::new("find", SearchOptions::default()).unwrap();
        assert!(search_workspace_with_cancel(&root, &find, &AtomicBool::new(true)).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn replace_targets_are_every_file_with_the_text_and_open_files() {
        let root = std::env::temp_dir().join(format!(
            "lightline-replace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        // More matching lines than the search lists: Replace All isn't capped.
        fs::write(root.join("src/a.rs"), "old\n".repeat(MAX_RESULTS + 5)).unwrap();
        fs::write(root.join("src/b.rs"), "nothing here\n").unwrap();
        fs::write(root.join("src/c.rs"), "x old y\n").unwrap();
        fs::write(root.join("target/gen.rs"), "old\n").unwrap();
        // An open tab's path as canonicalize() gives it.
        let verbatim = if cfg!(windows) {
            PathBuf::from(format!(r"\\?\{}", root.join(r"src\b.rs").display()))
        } else {
            root.join("src/b.rs")
        };
        let open = [verbatim, root.join("target/gen.rs")];
        let old = Matcher::new("old", SearchOptions::default()).unwrap();
        let targets = replace_targets(&root, &old, &open, &AtomicBool::new(false));
        assert_eq!(
            targets,
            vec![
                (root.join("src/a.rs"), MAX_RESULTS + 5),
                (root.join("src/b.rs"), 0),
                (root.join("src/c.rs"), 1)
            ]
        );
        assert!(replace_targets(&root, &old, &[], &AtomicBool::new(true)).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn quick_open_and_search_leave_out_what_gitignore_ignores() {
        let root = std::env::temp_dir().join(format!(
            "lightline-gitignore-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for dir in ["src", "dist", "web/build", "web/src", ".git/info"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".gitignore"), "dist/\n*.log\n").unwrap();
        fs::write(root.join("web/.gitignore"), "build/\n!keep.log\n").unwrap();
        fs::write(root.join(".git/info/exclude"), "secret.txt\n").unwrap();
        for file in [
            "src/main.rs",
            "dist/bundle.js",
            "debug.log",
            "web/keep.log",
            "web/other.log",
            "web/build/out.js",
            "web/src/app.js",
            "secret.txt",
        ] {
            fs::write(root.join(file), "find this\n").unwrap();
        }
        let listed: Vec<String> = workspace_files(&root)
            .iter()
            .map(|path| {
                path.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            listed,
            [
                ".gitignore",
                "src/main.rs",
                "web/.gitignore",
                "web/keep.log",
                "web/src/app.js"
            ]
        );
        assert_eq!(search_workspace(&root, "find this").len(), 3);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parallel_search_returns_the_first_matches_in_file_order() {
        let root = temp_dir("search-order");
        for index in 0..300 {
            fs::write(root.join(format!("{index:03}.txt")), "a\nhit\nb\nhit\n").unwrap();
        }
        let hits = search_workspace(&root, "hit");
        assert_eq!(hits.len(), MAX_RESULTS);
        // Two per file, from the first files on.
        for (number, hit) in hits.iter().enumerate() {
            assert_eq!(hit.path, root.join(format!("{:03}.txt", number / 2)));
            assert_eq!(hit.line, if number % 2 == 0 { 1 } else { 3 });
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reviews_tracked_and_new_files_in_a_real_repository() {
        if background_command("git").arg("--version").output().is_err() {
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "lightline-git-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        assert!(
            background_command("git")
                .args(["init", "--quiet"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join("a.txt"), "before\n").unwrap();
        assert!(
            background_command("git")
                .args(["add", "a.txt"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            background_command("git")
                .args([
                    "-c",
                    "user.name=LightLine Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "--quiet",
                    "-m",
                    "initial"
                ])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join("a.txt"), "after\n").unwrap();
        fs::write(root.join("new.txt"), "new file\n").unwrap();
        let state = repo_state(&root, &HistoryQuery::default()).unwrap();
        let changes = &state.changes;
        assert_eq!(state.branch.as_deref(), Some("master"));
        assert!(
            changes
                .iter()
                .any(|change| change.path == Path::new("a.txt") && change.unstaged)
        );
        assert!(
            changes
                .iter()
                .any(|change| change.path == Path::new("new.txt") && change.untracked)
        );
        let tracked = git_diff(&root, Path::new("a.txt"), DiffScope::Head).unwrap();
        assert!(
            tracked
                .iter()
                .any(|row| row.before == "before" && row.after == "after")
        );
        let new = git_diff(&root, Path::new("new.txt"), DiffScope::Head).unwrap();
        assert_eq!(new[0].after, "new file");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_porcelain_v2_branch_and_change_records() {
        let text = "# branch.oid 2a0b1c3d4e5f6a7b8c9d\0\
                    # branch.head main\0\
                    # branch.upstream origin/main\0\
                    # branch.ab +2 -3\0\
                    1 .M N... 100644 100644 100644 aaaa bbbb src/two words.rs\0\
                    2 R. N... 100644 100644 100644 cccc dddd R100 lib/new.rs\0lib/old.rs\0\
                    1 A. N... 000000 100644 100644 0000 eeee added.rs\0\
                    1 M. N... 100644 100644 100644 ffff 0000 staged.rs\0\
                    u UU N... 100644 100644 100644 100644 1111 2222 3333 conflicted file.rs\0\
                    ? free.txt\0";
        let state = parse_porcelain_v2(text);
        assert_eq!(state.branch.as_deref(), Some("main"));
        assert_eq!(state.upstream.as_deref(), Some("origin/main"));
        assert_eq!((state.ahead, state.behind), (2, 3));
        assert!(state.conflicted);
        assert_eq!(state.changes.len(), 6);

        // Paths may contain spaces because -z ends records at NUL, not space.
        let spaced = &state.changes[0];
        assert_eq!(spaced.path, Path::new("src/two words.rs"));
        assert!(!spaced.staged && spaced.unstaged);
        assert_eq!(spaced.label(), "Modified");

        let renamed = &state.changes[1];
        assert_eq!(renamed.path, Path::new("lib/new.rs"));
        assert_eq!(renamed.old_path.as_deref(), Some(Path::new("lib/old.rs")));
        assert!(renamed.staged && !renamed.unstaged);
        assert_eq!(renamed.label(), "Renamed");

        assert!(state.changes[2].staged);
        assert_eq!(state.changes[2].label(), "Added");
        assert_eq!(state.changes[3].label(), "Modified");
        assert!(state.changes[3].staged && !state.changes[3].unstaged);
        assert_eq!(state.changes[4].label(), "Conflicted");
        // Git's own record: four modes and three hashes before the path.
        assert_eq!(state.changes[4].path, Path::new("conflicted file.rs"));
        assert!(state.changes[4].unmerged && state.changes[4].staged && state.changes[4].unstaged);
        assert_eq!(state.changes[5].label(), "Untracked");
        // The conflicted path counts as staged because its index differs from
        // HEAD, and as unstaged because the working tree is not resolved.
        assert_eq!(state.staged().count(), 4);
        assert_eq!(state.unstaged().count(), 3);
    }

    #[test]
    fn detached_head_has_no_branch_name() {
        let text = "# branch.oid 0f1e2d3c4b5a6978\0# branch.head (detached)\0";
        let state = parse_porcelain_v2(text);
        assert_eq!(state.branch, None);
        assert_eq!(state.detached.as_deref(), Some("0f1e2d3c"));
        assert_eq!(state.head_label(), "@0f1e2d3c");
    }

    #[test]
    fn unborn_and_partially_staged_records_split_into_both_sections() {
        // `(initial)` is what Git reports before the first commit, when there
        // is no upstream and nothing to compare ahead/behind against.
        let text = "# branch.oid (initial)\0# branch.head main\0\
                    1 MM N... 100644 100644 100644 aaaa bbbb both.rs\0\
                    1 .D N... 100644 100644 000000 cccc dddd gone.rs\0";
        let state = parse_porcelain_v2(text);
        assert_eq!(state.branch.as_deref(), Some("main"));
        assert_eq!(state.head_label(), "main");
        assert_eq!(state.upstream, None);
        assert_eq!((state.ahead, state.behind), (0, 0));
        assert!(!state.conflicted);

        // A file staged and then edited again belongs to both lists, which is
        // what makes the two sections mean what they say.
        let both = &state.changes[0];
        assert!(both.staged && both.unstaged);
        assert_eq!(both.label(), "Modified");
        assert_eq!(state.staged().count(), 1);
        assert_eq!(state.unstaged().count(), 2);

        let deleted = &state.changes[1];
        assert!(!deleted.staged && deleted.unstaged);
        assert_eq!(deleted.label(), "Deleted");
    }

    #[test]
    fn parses_commit_log_records() {
        let rows = parse_log(
            "aaaa\u{1f}Ada\u{1f}1757660000\u{1f}p1\u{1f}\u{1f}Add terminal\n\
                              bbbb\u{1f}Ada\u{1f}Sep 13\u{1f}p1 p2\u{1f}tag: refs/tags/v1\u{1f}Fix: a bug, then another",
        );
        assert!(!rows[0].merge && rows[1].merge);
        assert_eq!(rows[1].refs[0].kind, RefKind::Tag);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].oid, "aaaa");
        assert_eq!(rows[0].author, "Ada");
        assert_eq!(rows[0].time, 1_757_660_000);
        assert_eq!(rows[1].time, 0);
        assert_eq!(rows[1].subject, "Fix: a bug, then another");
        assert!(parse_log("").is_empty());
    }

    #[test]
    fn short_age_uses_one_unit() {
        let now = 1_000_000_000;
        assert_eq!(short_age(0, now), "");
        assert_eq!(short_age(now - 20, now), "now");
        assert_eq!(short_age(now + 90, now), "now");
        assert_eq!(short_age(now - 5 * 60, now), "5m");
        assert_eq!(short_age(now - 9 * 3_600 - 59, now), "9h");
        assert_eq!(short_age(now - 3 * 86_400, now), "3d");
        assert_eq!(short_age(now - 20 * 86_400, now), "2w");
        assert_eq!(short_age(now - 100 * 86_400, now), "3mo");
        assert_eq!(short_age(now - 800 * 86_400, now), "2y");
    }

    fn buffer(text: &str) -> Vec<String> {
        text.split('\n').map(str::to_owned).collect()
    }

    fn sorted(set: &HashSet<usize>) -> Vec<usize> {
        let mut lines: Vec<usize> = set.iter().copied().collect();
        lines.sort_unstable();
        lines
    }

    #[test]
    fn test_compute_gutter_diff_added_modified_deleted() {
        let head = "line1\nline2\nline3\nline4\nline5\n";

        // Identical, including the final newline: no marks at all.
        assert_eq!(
            compute_gutter_diff(head, &buffer(head)),
            GutterDiff::default()
        );

        let added = compute_gutter_diff(
            head,
            &buffer("line1\nline2\nnew line\nline3\nline4\nline5\n"),
        );
        assert_eq!(sorted(&added.added), vec![2]);
        assert!(added.modified.is_empty() && added.deleted.is_empty());

        let modified = compute_gutter_diff(
            head,
            &buffer("line1\nline2 modified\nline3\nline4\nline5\n"),
        );
        assert_eq!(sorted(&modified.modified), vec![1]);
        assert!(modified.added.is_empty() && modified.deleted.is_empty());

        let deleted = compute_gutter_diff(head, &buffer("line1\nline3\nline4\nline5\n"));
        assert_eq!(sorted(&deleted.deleted), vec![1]);
        assert!(deleted.added.is_empty() && deleted.modified.is_empty());
    }

    #[test]
    fn gutter_diff_leaves_unchanged_lines_between_edits_unmarked() {
        let head = "a\nb\nc\nd\ne\n";
        // Two separate one-line edits with equal line counts.
        let diff = compute_gutter_diff(head, &buffer("A\nb\nc\nd\nE\n"));
        assert_eq!(sorted(&diff.modified), vec![0, 4]);
        assert!(diff.added.is_empty() && diff.deleted.is_empty());
    }

    #[test]
    fn gutter_diff_classifies_each_hunk_separately() {
        let head = "a\nb\nc\nd\ne\nf\n";
        // Delete "b" near the top, insert a new line near the bottom.
        let diff = compute_gutter_diff(head, &buffer("a\nc\nd\ne\nnew\nf\n"));
        assert_eq!(sorted(&diff.deleted), vec![1]);
        assert_eq!(sorted(&diff.added), vec![4]);
        assert!(diff.modified.is_empty());
    }

    #[test]
    fn gutter_diff_handles_empty_sides_and_large_rewrites() {
        assert_eq!(
            sorted(&compute_gutter_diff("a\n", &buffer("a\nx\ny\n")).added),
            vec![1, 2]
        );
        assert_eq!(
            sorted(&compute_gutter_diff("x\ny\n", &buffer("")).deleted),
            vec![0]
        );
        let head: String = (0..5000).map(|i| format!("old {i}\n")).collect();
        let new: String = (0..5000).map(|i| format!("new {i}\n")).collect();
        let diff = compute_gutter_diff(&head, &buffer(&new));
        assert_eq!(diff.modified.len(), 5000);
    }

    #[test]
    fn gutter_job_copies_only_the_lines_that_differ() {
        let head: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let edited = head.replacen("line 1000\n", "line 1000 typed\n", 1);
        let lines = buffer(&edited);
        match gutter_work(&head, &lines) {
            GutterWork::Job(job) => {
                // One line of HEAD against one of the buffer, not 4000.
                assert_eq!(job.lines(), 2);
                let diff = job.run();
                assert_eq!(sorted(&diff.modified), vec![1000]);
                assert_eq!(diff, compute_gutter_diff(&head, &lines));
            }
            GutterWork::Done(_) => panic!("the edited line should differ"),
        }
        assert!(matches!(
            gutter_work(&head, &buffer(&head)),
            GutterWork::Done(diff) if diff == GutterDiff::default()
        ));
    }

    #[test]
    fn hunk_unified_diff_formats_added_modified_deleted() {
        let path = Path::new("src/main.rs");

        // Added hunk
        let added_hunk = DiffHunk {
            buffer_start: 2,
            buffer_len: 1,
            head_start: 2,
            head_len: 0,
            head_lines: vec![],
            buffer_lines: vec!["println!(\"hello\");".into()],
        };
        let patch = hunk_unified_diff(path, &added_hunk);
        assert!(patch.contains("--- a/src/main.rs\n+++ b/src/main.rs\n"));
        assert!(patch.contains("@@ -2,0 +3,1 @@\n+println!(\"hello\");\n"));

        // Modified hunk
        let mod_hunk = DiffHunk {
            buffer_start: 4,
            buffer_len: 1,
            head_start: 4,
            head_len: 1,
            head_lines: vec!["let x = 1;".into()],
            buffer_lines: vec!["let x = 2;".into()],
        };
        let patch = hunk_unified_diff(path, &mod_hunk);
        assert!(patch.contains("@@ -5,1 +5,1 @@\n-let x = 1;\n+let x = 2;\n"));

        // Deleted hunk
        let del_hunk = DiffHunk {
            buffer_start: 3,
            buffer_len: 0,
            head_start: 3,
            head_len: 2,
            head_lines: vec!["old1".into(), "old2".into()],
            buffer_lines: vec![],
        };
        let patch = hunk_unified_diff(path, &del_hunk);
        assert!(patch.contains("@@ -4,2 +3,0 @@\n-old1\n-old2\n"));
    }

    #[test]
    fn blame_groups_name_their_commit_once() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let text = format!(
            "{a} 1 1 2\nauthor Ada\nauthor-mail <ada@example.com>\nauthor-time 1700000000\n\
             author-tz +0000\nsummary First commit\nfilename src/main.rs\n\
             {b} 3 3 1\nauthor Bob\nauthor-time 1710000000\nsummary Fix it\n\
             previous {a} src/main.rs\nfilename src/main.rs\n\
             {a} 4 4 1\nfilename src/main.rs\n"
        );
        let blame = parse_blame_incremental(&text);
        assert_eq!(blame.commits.len(), 2);
        assert_eq!(blame.line(0).unwrap().author, "Ada");
        assert_eq!(blame.line(1).unwrap().summary, "First commit");
        assert_eq!(blame.line(2).unwrap().author, "Bob");
        assert_eq!(blame.line(2).unwrap().time, 1_710_000_000);
        assert_eq!(blame.line(3).unwrap().sha, a);
        assert!(blame.line(4).is_none());
        let zero = BlameCommit {
            sha: "0".repeat(40),
            ..BlameCommit::default()
        };
        assert!(zero.uncommitted() && !blame.line(0).unwrap().uncommitted());
    }

    #[test]
    fn gutter_diff_extracts_hunks_with_line_lookup() {
        let head = "line1\nline2\nline3\nline4\nline5\n";
        let diff = compute_gutter_diff(
            head,
            &buffer("line1\nline2 modified\nnew line\nline3\nline5\n"),
        );
        assert!(!diff.hunks.is_empty());
        let hunk = diff.hunk_at_line(1);
        assert!(hunk.is_some());
        assert_eq!(hunk.unwrap().buffer_start, 1);
        assert_eq!(hunk.unwrap().head_lines, vec!["line2"]);
        assert_eq!(
            hunk.unwrap().buffer_lines,
            vec!["line2 modified", "new line"]
        );
    }

    #[test]
    fn remote_command_maps_each_action() {
        assert_eq!(remote_command(RemoteAction::Push), "git push");
        assert_eq!(remote_command(RemoteAction::Pull), "git pull --ff-only");
        assert_eq!(remote_command(RemoteAction::Fetch), "git fetch --all");
    }

    #[test]
    fn publish_command_quotes_the_names() {
        assert_eq!(
            publish_command("origin", "feat/it's"),
            "git push -u 'origin' 'feat/it''s'"
        );
    }

    #[test]
    fn git_errors_read_as_plain_words() {
        let identity = "Author identity unknown\n\n*** Please tell me who you are.\n\nRun\n\n  \
                        git config --global user.email \"you@example.com\"\n";
        let message = git_reason(identity);
        assert!(message.contains("name and email") && message.contains("user.email"));
        assert_eq!(
            git_reason("fatal: not a git repository (or any of the parent directories): .git"),
            "This folder isn't a Git repository."
        );
        assert_eq!(
            git_reason("error: first\n\n*** noise\n  hint: second\n"),
            "error: first / hint: second"
        );
    }

    #[test]
    fn change_label_covers_remaining_status_codes() {
        let make = |status: &str, unmerged: bool| Change {
            path: PathBuf::from("f"),
            status: status.to_owned(),
            old_path: None,
            staged: false,
            unstaged: false,
            untracked: false,
            unmerged,
        };
        assert_eq!(make("C.", false).label(), "Copied");
        assert_eq!(make(".T", false).label(), "Type change");
        assert_eq!(make("UU", false).label(), "Conflicted");
        assert_eq!(make("??", false).label(), "Untracked");
        assert_eq!(make("X.", false).label(), "Changed");
        assert_eq!(make("", false).label(), "Changed");
        assert_eq!(make(".M", true).label(), "Conflicted");
    }

    #[test]
    fn head_label_is_empty_without_branch_or_detached_oid() {
        assert_eq!(RepoState::default().head_label(), "");
    }

    #[test]
    fn parse_log_skips_malformed_and_empty_oid_lines() {
        let rows = parse_log(
            "aaaa\u{1f}Ada\u{1f}Sep 12\u{1f}\u{1f}\u{1f}ok\nnot a record\n\u{1f}Ada\u{1f}Sep 12\u{1f}\u{1f}\u{1f}no oid\n",
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].oid, "aaaa");
    }

    #[test]
    fn parse_refs_joins_a_branch_and_its_remote() {
        let refs = parse_refs(
            "HEAD -> refs/heads/feat/x, refs/remotes/origin/feat/x, refs/remotes/origin/main, \
             tag: refs/tags/v1.0, refs/heads/main, refs/remotes/origin/HEAD, refs/remotes/upstream/dev",
        );
        let names: Vec<(&str, RefKind, bool)> = refs
            .iter()
            .map(|r| (r.name.as_str(), r.kind, r.synced))
            .collect();
        assert_eq!(
            names,
            vec![
                ("feat/x", RefKind::Head, true),
                ("main", RefKind::Local, true),
                ("upstream/dev", RefKind::Remote, false),
                ("v1.0", RefKind::Tag, false),
            ]
        );
        assert!(parse_refs("").is_empty());
        // Detached: a bare HEAD isn't a label.
        assert!(parse_refs("HEAD").is_empty());
    }

    #[test]
    fn parse_commit_files_pairs_statuses_with_counts() {
        let (files, total) = parse_commit_files(
            "M\tsrc/a.rs\nA\tnew file.md\nR087\told.rs\tsrc/new.rs\nD\tgone.png\n",
            "92\t3\tsrc/a.rs\n3\t0\tnew file.md\n1\t1\t{old.rs => src/new.rs}\n-\t-\tgone.png\n",
        );
        assert_eq!(total, 4);
        assert_eq!(files[0].path, PathBuf::from("src/a.rs"));
        assert_eq!((files[0].added, files[0].removed), (Some(92), Some(3)));
        assert_eq!(files[1].path, PathBuf::from("new file.md"));
        assert_eq!(files[2].status, 'R');
        assert_eq!(files[2].path, PathBuf::from("src/new.rs"));
        // Binary: no line counts.
        assert_eq!((files[3].status, files[3].added), ('D', None));
        assert_eq!(parse_commit_files("", ""), (Vec::new(), 0));
    }

    #[test]
    fn parse_commit_details_splits_message_and_stat() {
        let details = parse_commit_details(
            "Ada\u{1f}1757660000\u{1f}fix: a thing\n\nWhy it was wrong.\n\u{1e}\n\n 2 files changed, 5 insertions(+), 1 deletion(-)\n",
        );
        assert_eq!(details.author, "Ada");
        assert_eq!(details.time, 1_757_660_000);
        assert_eq!(details.message, "fix: a thing\n\nWhy it was wrong.");
        assert_eq!(
            details.stat,
            "2 files changed, 5 insertions(+), 1 deletion(-)"
        );
    }

    #[test]
    fn parse_diff_marks_pure_deletions_and_additions() {
        let rows = parse_diff("@@ -1,2 +1,1 @@\n keep\n-gone\n");
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].changed);
        assert!(rows[1].changed);
        assert_eq!(rows[1].before, "gone");
        assert_eq!(rows[1].after_number, None);
        assert_eq!(rows[1].deleted_at, Some(2));

        let rows = parse_diff("@@ -1,1 +1,2 @@\n keep\n+new\n");
        assert_eq!(rows[1].after, "new");
        assert_eq!(rows[1].before_number, None);
        assert_eq!(rows[1].deleted_at, None);
    }

    #[test]
    fn parse_diff_ignores_text_before_the_first_hunk() {
        assert!(parse_diff("diff --git a/x b/x\n--- a/x\n+++ b/x\n").is_empty());
        assert!(parse_diff("").is_empty());
    }

    #[test]
    fn gutter_diff_ignores_crlf_in_head_text() {
        let diff = compute_gutter_diff("a\r\nb\r\n", &buffer("a\nb\n"));
        assert!(diff.added.is_empty() && diff.modified.is_empty() && diff.deleted.is_empty());
    }
}
