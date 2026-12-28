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
const CARD_WIDTH: i32 = 360;
const CARD_SUBJECT_LINES: usize = 3;
const CARD_BODY_LINES: usize = 6;
// The card's measures (design/scm-refs-card-design.html), in logical px.
pub(super) const CARD_PAD: i32 = 12;
pub(super) const CARD_TOP: i32 = 10;
pub(super) const CARD_HEADER: i32 = 30;
pub(super) const CARD_SUBJECT_LINE: i32 = 19;
pub(super) const CARD_BODY_LINE: i32 = 17;
pub(super) const CARD_PILL: i32 = 18;
pub(super) const CARD_FOOTER: i32 = 30;
pub(super) const CARD_HINT: i32 = 20;

/// A commit's hover card, laid out: wrapped text and what goes in its
/// footer.
pub(super) struct GitCard {
    pub rect: RECT,
    pub author: String,
    pub when: String,
    pub subject: Vec<String>,
    pub body: Vec<String>,
    pub refs: Vec<lightline::workflow::GitRef>,
    pub hash: String,
    /// Files changed, lines added, lines removed.
    pub stat: Option<(usize, usize, usize)>,
}

impl GitCard {
    /// Its height; painting walks down the same steps.
    pub(super) fn height(&self, s: impl Fn(i32) -> i32) -> i32 {
        let mut height = s(CARD_TOP + CARD_HEADER + 4);
        height += s(CARD_SUBJECT_LINE) * self.subject.len().max(1) as i32;
        if !self.body.is_empty() {
            height += s(6) + s(CARD_BODY_LINE) * self.body.len() as i32;
        }
        if !self.refs.is_empty() {
            height += s(8) + s(CARD_PILL);
        }
        height + s(10) + s(CARD_FOOTER) + s(CARD_HINT)
    }
}

/// "4 hours ago", for the card; empty when the time is unknown.
fn long_age(time: i64, now: i64) -> String {
    if time <= 0 {
        return String::new();
    }
    let seconds = (now - time).max(0);
    let (count, unit) = match seconds {
        s if s < 60 => return "just now".into(),
        s if s < 3_600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3_600, "hour"),
        s if s < 14 * 86_400 => (s / 86_400, "day"),
        s if s < 60 * 86_400 => (s / (7 * 86_400), "week"),
        s if s < 365 * 86_400 => (s / (30 * 86_400), "month"),
        s => (s / (365 * 86_400), "year"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

/// "20 files changed, 1879 insertions(+), 83 deletions(-)" as numbers.
fn parse_stat(stat: &str) -> Option<(usize, usize, usize)> {
    if stat.trim().is_empty() {
        return None;
    }
    let mut counts = (0, 0, 0);
    for part in stat.split(',') {
        let mut words = part.split_whitespace();
        let Some(Ok(count)) = words.next().map(str::parse::<usize>) else {
            continue;
        };
        match words.next() {
            Some(word) if word.starts_with("file") => counts.0 = count,
            Some(word) if word.starts_with("insertion") => counts.1 = count,
            Some(word) if word.starts_with("deletion") => counts.2 = count,
            _ => {}
        }
    }
    Some(counts)
}

/// A message body as paragraphs: hard-wrapped lines joined back together,
/// blank lines and list items kept as breaks, surrounding blank lines gone.
fn reflow<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in lines {
        let line = line.trim_end();
        // Trailers say who, which the card's header already does.
        if line.starts_with("Co-authored-by:") || line.starts_with("Signed-off-by:") {
            continue;
        }
        if line.trim().is_empty() {
            blank = !out.is_empty();
            continue;
        }
        let item = line.trim_start().starts_with(['-', '*']);
        if out.is_empty() {
        } else if blank {
            out.push_str("\n\n");
        } else if item {
            out.push('\n');
        } else {
            out.push(' ');
        }
        out.push_str(line.trim_start_matches(' '));
        blank = false;
    }
    out
}

/// At most `max` lines, the last ending in "…" when some were left out.
fn clamp_lines(mut lines: Vec<String>, max: usize) -> Vec<String> {
    if lines.len() > max {
        lines.truncate(max);
        if let Some(last) = lines.last_mut() {
            last.push('\u{2026}');
        }
    }
    lines
}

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
    pub(super) fn git_toggle_commit(&mut self, hwnd: Win, oid: String) {
        if self.git_open_commit.as_deref() == Some(oid.as_str()) {
            self.git_open_commit = None;
        } else {
            self.request_commit_files(&oid);
            self.git_open_commit = Some(oid);
        }
        let rows = self.git_rows().len();
        self.panel_first = self.panel_first.min(rows.saturating_sub(1));
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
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
        hwnd: Win,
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
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    pub(super) fn commit_details_arrived(
        &mut self,
        hwnd: Win,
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
    pub(super) fn git_open_commit_file(&mut self, hwnd: Win, oid: String, path: PathBuf) {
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
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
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
    pub(super) fn git_toggle_file_history(&mut self, hwnd: Win) {
        if self.git_history_query.path.take().is_none() {
            match self.doc().path.clone() {
                Some(path) if !self.tab().is_placeholder() => {
                    self.git_history_query.path = Some(path);
                }
                _ => {
                    self.status = "Open a file to see its history".into();
                    unsafe { InvalidateRect(hwnd.0, null(), 0) };
                    return;
                }
            }
        }
        self.git_history_query.limit = HISTORY_PAGE;
        self.git_open_commit = None;
        self.panel_first = 0;
        self.refresh_git();
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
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
    pub(super) fn git_card_follow_hot(&mut self, hwnd: Win) {
        let oid = self.hot_commit();
        if self.git_card.is_some() && self.git_card != oid {
            self.hide_git_card(hwnd);
        }
        unsafe { KillTimer(hwnd.0, GIT_CARD_TIMER) };
        if oid.is_some() && self.git_card.is_none() {
            unsafe { SetTimer(hwnd.0, GIT_CARD_TIMER, CARD_DELAY_MS, None) };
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

    pub(super) fn git_card_timer(&mut self, hwnd: Win) {
        unsafe { KillTimer(hwnd.0, GIT_CARD_TIMER) };
        if let Some(oid) = self.hot_commit() {
            self.request_commit_details(&oid);
            self.git_card = Some(oid);
            self.invalidate_git_card(hwnd);
        }
    }

    pub(super) fn hide_git_card(&mut self, hwnd: Win) {
        if self.git_card.is_some() {
            // Its rectangle while it's still set.
            self.invalidate_git_card(hwnd);
            self.git_card = None;
            // The editor under it.
            unsafe { InvalidateRect(hwnd.0, null(), 0) };
        }
    }

    fn invalidate_git_card(&self, hwnd: Win) {
        if let Some(card) = self.git_card_layout(hwnd) {
            unsafe { InvalidateRect(hwnd.0, &card.rect, 0) };
        }
    }

    /// The card beside the commit's row, in the window's coordinates, with
    /// its text already wrapped to its width.
    pub(super) fn git_card_layout(&self, hwnd: Win) -> Option<GitCard> {
        let oid = self.git_card.as_ref()?;
        let rows = self.git_rows();
        let (index, entry) = rows.iter().enumerate().find_map(|(index, row)| match row {
            git::GitRow::Commit { entry, .. } if entry.oid == *oid => Some((index, entry)),
            _ => None,
        })?;
        let row = self.git_hot_rect(git::GitHot::Row(index))?;
        let s = |value: i32| self.scale(value);
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut client) };
        let left = self.sidebar_right() + s(6);
        let width = s(CARD_WIDTH).min(client.right - left - s(8));
        if width < s(200) {
            return None;
        }
        let inner = width - s(2 * CARD_PAD);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);

        let (author, time, message, stat, note) = match self.git_commits.details(oid) {
            Some(Ok(details)) => (
                details.author.clone(),
                details.time,
                details.message.clone(),
                parse_stat(&details.stat),
                None,
            ),
            Some(Err(error)) => (
                entry.author.clone(),
                entry.time,
                entry.subject.clone(),
                None,
                Some(error.clone()),
            ),
            None => (
                entry.author.clone(),
                entry.time,
                entry.subject.clone(),
                None,
                None,
            ),
        };
        let mut lines = message.lines();
        let subject_text = lines.next().unwrap_or_default().to_owned();
        let body_text = reflow(lines);

        // Wrap with the fonts the card is drawn in.
        let (subject, body) = unsafe {
            let hdc = GetDC(hwnd.0);
            let old = GdiCanvas(hdc).swap_font(self.semibold_font);
            let subject = clamp_lines(
                self.wrapped(GdiCanvas(hdc), &subject_text, inner),
                CARD_SUBJECT_LINES,
            );
            GdiCanvas(hdc).use_font(self.small_font);
            let body = match &note {
                Some(error) => self.wrapped(GdiCanvas(hdc), error, inner),
                None => clamp_lines(
                    self.wrapped(GdiCanvas(hdc), &body_text, inner),
                    CARD_BODY_LINES,
                ),
            };
            GdiCanvas(hdc).use_font(old);
            ReleaseDC(hwnd.0, hdc);
            (subject, body)
        };
        let when = match (long_age(time, now), commit_when(time)) {
            (age, date) if age.is_empty() => date,
            (age, date) if date.is_empty() => age,
            (age, date) => format!("{age}  \u{b7}  {date}"),
        };
        let mut card = GitCard {
            rect: RECT::default(),
            author,
            when,
            subject,
            body,
            refs: entry.refs.clone(),
            hash: oid.clone(),
            stat,
        };
        let height = card.height(|value| self.scale(value));
        let top = (row.top + self.side_origin() - s(4))
            .min(client.bottom - s(STATUS) - height - s(4))
            .max(s(4));
        card.rect = RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        Some(card)
    }

    /// `text` wrapped to `width` in the font selected into `hdc`.
    fn wrapped(&self, hdc: Dc, text: &str, width: i32) -> Vec<String> {
        if text.trim().is_empty() {
            return Vec::new();
        }
        self.wrap_lines(hdc, text, width)
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    /// Copies the commit's hash, or its message (the whole message once
    /// the card or menu has read it, else the subject).
    pub(super) fn git_copy_commit(&mut self, hwnd: Win, oid: &str, message: bool) {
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
        self.status = match lightline::clipboard::copy(hwnd.0, &text) {
            Ok(()) if message => "Copied the commit message".into(),
            Ok(()) => format!("Copied {oid}"),
            Err(error) => format!("Could not copy: {error}"),
        };
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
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
    fn stats_and_ages_read_plainly() {
        assert_eq!(
            parse_stat("20 files changed, 1879 insertions(+), 83 deletions(-)"),
            Some((20, 1879, 83))
        );
        assert_eq!(
            parse_stat("1 file changed, 2 deletions(-)"),
            Some((1, 0, 2))
        );
        assert_eq!(parse_stat(""), None);
        assert_eq!(long_age(1_000, 1_030), "just now");
        assert_eq!(long_age(1_000, 1_000 + 3 * 3_600), "3 hours ago");
        assert_eq!(long_age(1_000, 1_000 + 86_400), "1 day ago");
    }

    #[test]
    fn bodies_are_reflowed_into_paragraphs() {
        let body = "\nFirst line\nwraps here.\n\n- one\n- two\n\nLast.\n";
        assert_eq!(
            reflow(body.lines()),
            "First line wraps here.\n\n- one\n- two\n\nLast."
        );
        assert_eq!(
            clamp_lines(vec!["a".into(), "b".into(), "c".into()], 2),
            vec!["a".to_owned(), "b\u{2026}".to_owned()]
        );
    }

    #[test]
    fn unknown_times_have_no_date() {
        assert_eq!(commit_when(0), "");
    }
}
