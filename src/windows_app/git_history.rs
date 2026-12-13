// Source Control History beyond the list of subjects
// (design/scm-history-design.html): click a commit to list its files, click
// a file for its change in the diff view, hover a commit for a card with its
// whole message, right-click to copy its hash or message, Load more, and one
// file's history. Everything is read from Git on a worker when it's asked
// for, and kept for the last few commits.

use super::*;
use lightline::workflow::{CommitDetails, CommitFile, HISTORY_MAX, HISTORY_PAGE};

/// Shows the hover card when the mouse stays on a commit.
pub(super) const GIT_CARD_TIMER: usize = 35;
const CARD_DELAY_MS: u32 = 450;
/// How many commits' files and details are kept.
const CACHED_COMMITS: usize = 32;
const CARD_WIDTH: i32 = 380;
const CARD_LINES: usize = 12;

type FilesResult = Result<(Vec<CommitFile>, usize), String>;

/// What Git said about commits History was asked about, the most recent
/// last, at most `CACHED_COMMITS` of each.
#[derive(Default)]
pub(super) struct CommitCache {
    root: Option<PathBuf>,
    files: Vec<(String, FilesResult)>,
    details: Vec<(String, Result<CommitDetails, String>)>,
    // Asked for and not answered yet, so a second hover doesn't ask again.
    asked: Vec<String>,
}

fn remember<T>(list: &mut Vec<(String, T)>, oid: String, value: T) {
    list.retain(|(known, _)| *known != oid);
    list.push((oid, value));
    if list.len() > CACHED_COMMITS {
        list.remove(0);
    }
}

impl CommitCache {
    pub(super) fn files(&self, oid: &str) -> Option<&FilesResult> {
        self.files
            .iter()
            .find(|(known, _)| known == oid)
            .map(|(_, files)| files)
    }

    pub(super) fn details(&self, oid: &str) -> Option<&Result<CommitDetails, String>> {
        self.details
            .iter()
            .find(|(known, _)| known == oid)
            .map(|(_, details)| details)
    }

    /// Hashes are short, so another repository's answers don't apply.
    fn for_root(&mut self, root: &Path) {
        if self.root.as_deref() != Some(root) {
            *self = Self {
                root: Some(root.to_path_buf()),
                ..Self::default()
            };
        }
    }
}

/// "Today 03:42", "Yesterday 18:10" or "13 Dec 2026 03:42", in local time.
pub(super) fn commit_when(time: i64) -> String {
    if time <= 0 {
        return String::new();
    }
    super::local_history::when_saved(time as u64 * 1000, super::local_history::history_now_ms())
}

impl App {
    fn history_root(&self) -> Option<PathBuf> {
        self.git_root.clone().or(self.workspace_root.clone())
    }

    /// Another folder opened: History starts over, on the whole branch.
    pub(super) fn reset_git_history(&mut self) {
        self.git_history_query = workflow::HistoryQuery::default();
        self.git_open_commit = None;
        self.git_card = None;
        self.git_outgoing.clear();
        self.git_incoming.clear();
    }

    /// A commit row was clicked, or Enter pressed on it: list its files
    /// under it, or fold them away.
    pub(super) fn git_toggle_commit(&mut self, hwnd: HWND, oid: String) {
        if self.git_open_commit.as_deref() == Some(oid.as_str()) {
            self.git_open_commit = None;
        } else {
            self.request_commit_files(&oid);
            self.git_open_commit = Some(oid);
        }
        let rows = self.git_rows().len();
        self.panel_first = self.panel_first.min(rows.saturating_sub(1));
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    fn request_commit_files(&mut self, oid: &str) {
        let Some(root) = self.history_root() else {
            return;
        };
        self.git_commits.for_root(&root);
        let key = format!("files {oid}");
        if self.git_commits.files(oid).is_some() || self.git_commits.asked.contains(&key) {
            return;
        }
        self.git_commits.asked.push(key);
        let oid = oid.to_owned();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = workflow::commit_files(&root, &oid);
            tx.send(WorkerMessage::CommitFiles(root, oid, result));
        });
    }

    pub(super) fn request_commit_details(&mut self, oid: &str) {
        let Some(root) = self.history_root() else {
            return;
        };
        self.git_commits.for_root(&root);
        let key = format!("details {oid}");
        if self.git_commits.details(oid).is_some() || self.git_commits.asked.contains(&key) {
            return;
        }
        self.git_commits.asked.push(key);
        let oid = oid.to_owned();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = workflow::commit_details(&root, &oid);
            tx.send(WorkerMessage::CommitDetails(root, oid, result));
        });
    }

    pub(super) fn commit_files_arrived(
        &mut self,
        hwnd: HWND,
        root: PathBuf,
        oid: String,
        result: FilesResult,
    ) {
        if self.git_commits.root.as_ref() != Some(&root) {
            return;
        }
        self.git_commits
            .asked
            .retain(|key| *key != format!("files {oid}"));
        remember(&mut self.git_commits.files, oid, result);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    pub(super) fn commit_details_arrived(
        &mut self,
        hwnd: HWND,
        root: PathBuf,
        oid: String,
        result: Result<CommitDetails, String>,
    ) {
        if self.git_commits.root.as_ref() != Some(&root) {
            return;
        }
        self.git_commits
            .asked
            .retain(|key| *key != format!("details {oid}"));
        let shown = self.git_card.as_deref() == Some(oid.as_str());
        remember(&mut self.git_commits.details, oid, result);
        if shown {
            self.invalidate_git_card(hwnd);
        }
    }

    /// A file under an opened commit was clicked: what the commit changed
    /// in it, in the diff view.
    pub(super) fn git_open_commit_file(&mut self, hwnd: HWND, oid: String, path: PathBuf) {
        let Some(root) = self.history_root() else {
            return;
        };
        self.review_staged = false;
        self.review_file = Some(path.clone());
        self.review_commit = Some(oid.clone());
        self.diff_rows.clear();
        self.diff_first = 0;
        self.status = format!("{oid}: {}", display_path(&path));
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = workflow::commit_diff(&root, &oid, &path);
            tx.send(WorkerMessage::CommitDiff(root, oid, path, result));
        });
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// The diff header's labels while a commit's change is shown.
    pub(super) fn commit_diff_labels(&self) -> Option<(String, String)> {
        let oid = self.review_commit.as_ref()?;
        let name = self
            .review_file
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some((
            format!("BEFORE {oid}  ·  {name}"),
            format!("{oid}  ·  {name}"),
        ))
    }

    /// Load more: 50 more commits, up to `HISTORY_MAX`.
    pub(super) fn git_load_more(&mut self) {
        let query = &mut self.git_history_query;
        query.limit = (query.limit + 50).min(HISTORY_MAX);
        self.refresh_git();
    }

    /// Whether History has more to load.
    pub(super) fn git_history_has_more(&self) -> bool {
        self.history.len() >= self.git_history_query.limit
            && self.git_history_query.limit < HISTORY_MAX
    }

    /// The History header's file button: only the commits that touched the
    /// file being edited, or the whole branch again.
    pub(super) fn git_toggle_file_history(&mut self, hwnd: HWND) {
        if self.git_history_query.path.take().is_none() {
            match self.doc().path.clone() {
                Some(path) if !self.tab().is_placeholder() => {
                    self.git_history_query.path = Some(path);
                }
                _ => {
                    self.status = "Open a file to see its history".into();
                    unsafe { InvalidateRect(hwnd, null(), 0) };
                    return;
                }
            }
        }
        self.git_history_query.limit = HISTORY_PAGE;
        self.git_open_commit = None;
        self.panel_first = 0;
        self.refresh_git();
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Another tab came to the front: a file's history follows it.
    pub(super) fn git_history_follow_tab(&mut self) {
        if self.git_history_query.path.is_none() || self.side_view != SideView::Review {
            return;
        }
        let Some(path) = self.doc().path.clone() else {
            return;
        };
        if self.git_history_query.path.as_ref() != Some(&path) {
            self.git_history_query.path = Some(path);
            self.git_history_query.limit = HISTORY_PAGE;
            self.git_open_commit = None;
            self.refresh_git();
        }
    }

    /// The name History's title shows while it lists one file's commits.
    pub(super) fn git_history_file_name(&self) -> Option<String> {
        self.git_history_query
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
    }

    // ---- The hover card ----

    /// The mouse moved to another row or button: a commit row arms the
    /// card, anything else takes it away.
    pub(super) fn git_card_follow_hot(&mut self, hwnd: HWND) {
        let oid = self.hot_commit();
        if self.git_card.is_some() && self.git_card != oid {
            self.hide_git_card(hwnd);
        }
        unsafe { KillTimer(hwnd, GIT_CARD_TIMER) };
        if oid.is_some() && self.git_card.is_none() {
            unsafe { SetTimer(hwnd, GIT_CARD_TIMER, CARD_DELAY_MS, None) };
        }
    }

    /// The commit of the row under the mouse.
    fn hot_commit(&self) -> Option<String> {
        if self.side_view != SideView::Review || !self.explorer_visible {
            return None;
        }
        match self.git_rows().into_iter().nth(self.git_hot_row()?) {
            Some(git::GitRow::Commit { entry, .. }) => Some(entry.oid),
            _ => None,
        }
    }

    pub(super) fn git_card_timer(&mut self, hwnd: HWND) {
        unsafe { KillTimer(hwnd, GIT_CARD_TIMER) };
        if let Some(oid) = self.hot_commit() {
            self.request_commit_details(&oid);
            self.git_card = Some(oid);
            self.invalidate_git_card(hwnd);
        }
    }

    pub(super) fn hide_git_card(&mut self, hwnd: HWND) {
        if self.git_card.is_some() {
            // Its rectangle while it's still set.
            self.invalidate_git_card(hwnd);
            self.git_card = None;
            // The editor under it.
            unsafe { InvalidateRect(hwnd, null(), 0) };
        }
    }

    fn invalidate_git_card(&self, hwnd: HWND) {
        if let Some((card, _)) = self.git_card_layout(hwnd) {
            unsafe { InvalidateRect(hwnd, &card, 0) };
        }
    }

    /// The card's rectangle in the window, beside the commit's row, and
    /// its lines with their colors.
    pub(super) fn git_card_layout(&self, hwnd: HWND) -> Option<(RECT, Vec<(String, u32)>)> {
        let oid = self.git_card.as_ref()?;
        let rows = self.git_rows();
        let (index, entry) = rows.iter().enumerate().find_map(|(index, row)| match row {
            git::GitRow::Commit { entry, .. } if entry.oid == *oid => Some((index, entry)),
            _ => None,
        })?;
        let row = self.git_hot_rect(git::GitHot::Row(index))?;
        let s = |value: i32| self.scale(value);
        let mut lines: Vec<(String, u32)> = Vec::new();
        match self.git_commits.details(oid) {
            Some(Ok(details)) => {
                lines.push((
                    format!("{}  ·  {}", details.author, commit_when(details.time)),
                    self.theme.muted,
                ));
                let mut message = details.message.lines();
                if let Some(subject) = message.next() {
                    lines.push((subject.to_owned(), self.theme.text));
                }
                let body: Vec<&str> = message.skip_while(|line| line.trim().is_empty()).collect();
                let shown = body.len().min(CARD_LINES);
                lines.extend(
                    body[..shown]
                        .iter()
                        .map(|line| ((*line).to_owned(), self.theme.text)),
                );
                if body.len() > shown {
                    lines.push(("…".into(), self.theme.muted));
                }
                let stat = if details.stat.is_empty() {
                    oid.clone()
                } else {
                    format!("{oid}  ·  {}", details.stat)
                };
                lines.push((stat, self.theme.muted));
            }
            Some(Err(error)) => lines.push((error.clone(), self.theme.muted)),
            None => {
                lines.push((entry.author.clone(), self.theme.muted));
                lines.push((entry.subject.clone(), self.theme.text));
                lines.push((oid.clone(), self.theme.muted));
            }
        }
        let height = s(16) + s(18) * lines.len() as i32;
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd, &mut client) };
        let left = self.sidebar_right() + s(6);
        let width = s(CARD_WIDTH).min(client.right - left - s(8));
        if width < s(160) {
            return None;
        }
        let top = (row.top + self.side_origin() - s(4))
            .min(client.bottom - s(STATUS) - height - s(4))
            .max(s(4));
        Some((
            RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            lines,
        ))
    }

    /// Copies the commit's hash, or its message (the whole message once
    /// the card or menu has read it, else the subject).
    pub(super) fn git_copy_commit(&mut self, hwnd: HWND, oid: &str, message: bool) {
        let text = if message {
            match self.git_commits.details(oid) {
                Some(Ok(details)) => details.message.clone(),
                _ => self
                    .history
                    .iter()
                    .chain(&self.git_incoming)
                    .find(|entry| entry.oid == oid)
                    .map(|entry| entry.subject.clone())
                    .unwrap_or_default(),
            }
        } else {
            oid.to_owned()
        };
        self.status = match lightline::clipboard::copy(hwnd, &text) {
            Ok(()) if message => "Copied the commit message".into(),
            Ok(()) => format!("Copied {oid}"),
            Err(error) => format!("Could not copy: {error}"),
        };
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_keeps_the_latest_commits() {
        let mut list = Vec::new();
        for index in 0..CACHED_COMMITS + 5 {
            remember(&mut list, format!("c{index}"), index);
        }
        assert_eq!(list.len(), CACHED_COMMITS);
        assert_eq!(list[0].0, "c5");
        // Remembering one again moves it to the end, not twice.
        remember(&mut list, "c5".into(), 0);
        assert_eq!(list.len(), CACHED_COMMITS);
        assert_eq!(list.last().unwrap().0, "c5");
    }

    #[test]
    fn unknown_times_have_no_date() {
        assert_eq!(commit_when(0), "");
    }
}
