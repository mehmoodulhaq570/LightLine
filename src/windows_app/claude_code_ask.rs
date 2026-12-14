//! Claude Code's permission questions (design/claude-code-next-design.html,
//! part 3). When Claude Code wants to edit a file, run a command or use
//! another tool that needs a yes, the answer shows a card: the change as a
//! small diff, or the command in full, with buttons. An edit can also be
//! looked at in the diff view first. Nothing waits on the UI thread: the
//! program waits for the answer on its input.
//!
//! Every file Claude Code changes in an answer is copied first (on the
//! reader thread, when the tool is announced, before it runs), so "Undo
//! these changes" can put them all back in one step.

use super::ai_project::Permission;
use super::*;
use lightline::claude_code;
use serde_json::Value;

/// A file bigger than this isn't copied for undo.
pub(super) const MAX_UNDO_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many files are kept for undo in one answer.
const MAX_UNDO_FILES: usize = 50;
/// Lines of a change or command shown on the card.
const CARD_LINES: usize = 8;

const SAID_NO: &str = "The user said no to this. Don't try it another way: stop and ask \
                       them what they want instead.";
/// Claude Code is told this when LightLine made its edit in a tab with
/// unsaved edits; the step line shows it as done, not failed.
pub(super) const MADE_HERE: &str = "LightLine made this change itself and saved the file, \
                                    because the user had unsaved edits in it (saved first). \
                                    The file now has your change: don't make it again. Read \
                                    the file before you change it again.";
pub(super) const READ_AGAIN: &str = "Nothing was changed yet. The user had unsaved edits to this file in \
                          the part you want to change; LightLine saved them, so the file \
                          differs from what you read. Read it again and make your change on \
                          its new text.";

/// A file as it was before Claude Code changed it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Before {
    /// It didn't exist: undo deletes it.
    Missing,
    Bytes(Vec<u8>),
    /// Too big to keep: undo leaves it.
    TooLarge,
}

impl Before {
    /// The file at `path` now, read on the reader thread.
    pub(super) fn of(path: &Path) -> Before {
        match std::fs::metadata(path) {
            Err(_) => Before::Missing,
            Ok(meta) if meta.len() > MAX_UNDO_BYTES => Before::TooLarge,
            Ok(_) => std::fs::read(path).map_or(Before::TooLarge, Before::Bytes),
        }
    }
}

/// One file Claude Code changed in an answer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ClaudeChange {
    pub(super) path: PathBuf,
    pub(super) before: Before,
}

/// What Claude Code asks about.
#[derive(Clone, Debug)]
pub(super) enum AskKind {
    /// An edit: the file, its text now and after (Err when the change
    /// doesn't fit the file as it is), and whether a tab has unsaved edits
    /// to it. With those, the change is shown on the tab's text when it
    /// fits there (`fits_tab`; LightLine then makes it in the tab), else on
    /// the saved file's.
    Change {
        path: PathBuf,
        name: String,
        before: String,
        after: Result<String, String>,
        exists: bool,
        unsaved: bool,
        fits_tab: bool,
    },
    Command(String),
    Other(String),
}

/// Claude Code's open question.
#[derive(Clone, Debug)]
pub(super) struct ClaudeAsk {
    pub(super) request_id: String,
    pub(super) tool: String,
    pub(super) input: Value,
    pub(super) kind: AskKind,
}

/// A button on Claude Code's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClaudeChoice {
    Yes,
    /// Yes, and edits need no question for the rest of the chat.
    AcceptEdits,
    /// Yes, and this exact command needs no question in this chat.
    CommandInChat,
    Review,
    No,
}

/// A button on the card above the question box: the project-access card
/// (other providers) or Claude Code's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardButton {
    Project(Permission),
    Claude(ClaudeChoice),
}

/// How a line of the card's code area is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CodeMark {
    Removed,
    Added,
    Plain,
    /// "… N more lines".
    More,
}

/// What the card shows.
pub(super) struct CardContent {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) code: Vec<(CodeMark, String)>,
    pub(super) buttons: Vec<(&'static str, CardButton, bool)>,
}

/// The changed lines of `before` → `after`, removed then added per block,
/// at most CARD_LINES of them.
pub(super) fn diff_lines(before: &str, after: &str) -> Vec<(CodeMark, String)> {
    let mut lines = Vec::new();
    let mut removed = Vec::new();
    let mut added = Vec::new();
    let mut flush = |removed: &mut Vec<String>, added: &mut Vec<String>| {
        lines.extend(removed.drain(..).map(|line| (CodeMark::Removed, line)));
        lines.extend(added.drain(..).map(|line| (CodeMark::Added, line)));
    };
    for row in workflow::text_diff_rows(before, after) {
        if !row.changed {
            flush(&mut removed, &mut added);
            continue;
        }
        if row.before_number.is_some() {
            removed.push(row.before);
        }
        if row.after_number.is_some() {
            added.push(row.after);
        }
    }
    flush(&mut removed, &mut added);
    cap(lines)
}

fn cap(mut lines: Vec<(CodeMark, String)>) -> Vec<(CodeMark, String)> {
    if lines.len() > CARD_LINES {
        let more = lines.len() - (CARD_LINES - 1);
        lines.truncate(CARD_LINES - 1);
        lines.push((CodeMark::More, format!("\u{2026} {more} more lines")));
    }
    lines
}

/// The part of `before` that `after` replaces, as byte offsets on char
/// boundaries: (start, end in `before`, end in `after`).
fn changed_span(before: &str, after: &str) -> (usize, usize, usize) {
    let mut start = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(start) {
        start -= 1;
    }
    let room = before.len().min(after.len()) - start;
    let mut tail = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(before.len() - tail)
        || !after.is_char_boundary(after.len() - tail)
    {
        tail -= 1;
    }
    (start, before.len() - tail, after.len() - tail)
}

/// A tool's input in a line, for tools the card has no own words for.
fn summary(input: &Value) -> String {
    let text = match input {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| match value {
                Value::String(text) => format!("{key}: {text}"),
                other => format!("{key}: {other}"),
            })
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    };
    let line: String = text.chars().filter(|ch| *ch != '\n').take(200).collect();
    line
}

impl App {
    /// The open tab showing `path`, read and with unsaved edits.
    fn unsaved_tab(&self, path: &Path) -> Option<usize> {
        self.tabs.iter().position(|tab| {
            !tab.unloaded
                && tab.document.is_dirty()
                && tab
                    .document
                    .path
                    .as_deref()
                    .is_some_and(|open| Self::same_path(open, path))
        })
    }

    /// Claude Code asks to use `tool`: answered at once when this chat
    /// already allows it, else shown on a card in the answer.
    pub(super) fn claude_ask(
        &mut self,
        hwnd: HWND,
        request_id: String,
        tool: String,
        input: Value,
    ) {
        let command = matches!(tool.as_str(), "Bash" | "PowerShell").then(|| {
            input
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        });
        let edit = claude_code::changed_file(&tool, &input);
        let allowed = command
            .as_ref()
            .is_some_and(|command| self.ai.claude_allowed.contains(command))
            || (edit.is_some() && self.ai.claude_accept_chat);
        if allowed
            && edit
                .as_ref()
                .is_none_or(|path| self.unsaved_tab(path).is_none())
        {
            if let Some(run) = &self.ai.claude {
                let _ = run.session.answer(&request_id, true, &input, "");
            }
            return;
        }
        let kind = if let Some(path) = edit {
            let unsaved = self.unsaved_tab(&path).is_some();
            let current = self.current_text(&path);
            let exists = current.is_some();
            let mut before = current;
            let mut after = claude_code::proposed_text(&tool, &input, before.as_deref());
            let fits_tab = after.is_ok();
            if unsaved && !fits_tab {
                // Claude Code read the saved file: show its change there.
                let saved = std::fs::read_to_string(&path)
                    .ok()
                    .map(|text| text.replace("\r\n", "\n"));
                let on_disk = claude_code::proposed_text(&tool, &input, saved.as_deref());
                if on_disk.is_ok() {
                    before = saved;
                    after = on_disk;
                }
            }
            AskKind::Change {
                name: self.ai_file_name(&path),
                unsaved,
                fits_tab,
                exists,
                before: before.unwrap_or_default(),
                after,
                path,
            }
        } else if let Some(command) = command {
            AskKind::Command(command)
        } else {
            AskKind::Other(summary(&input))
        };
        self.ai.claude_ask = Some(ClaudeAsk {
            request_id,
            tool,
            input,
            kind,
        });
        if let Some(entry) = self.ai.entries.last_mut() {
            entry.asking = true;
        }
        self.ai.follow.set(true);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// The card's title, text, code lines and buttons.
    pub(super) fn ai_card_content(&self) -> CardContent {
        let Some(ask) = &self.ai.claude_ask else {
            let (title, text) = self.ai_permission_text();
            return CardContent {
                title,
                text,
                code: Vec::new(),
                buttons: vec![
                    (
                        "Allow in This Chat",
                        CardButton::Project(Permission::ForChat),
                        true,
                    ),
                    ("Just Once", CardButton::Project(Permission::Once), false),
                    ("Don't Allow", CardButton::Project(Permission::Deny), false),
                ],
            };
        };
        let claude = CardButton::Claude;
        match &ask.kind {
            AskKind::Change {
                name,
                before,
                after,
                exists,
                unsaved,
                fits_tab,
                ..
            } => {
                let title = match (ask.tool.as_str(), exists) {
                    ("Write", false) => format!("Create {name}?"),
                    ("Write", true) => format!("Replace {name}?"),
                    _ => format!("Change {name}?"),
                };
                let text = if *unsaved && *fits_tab {
                    format!(
                        "{name} has unsaved changes. LightLine saves them, then makes this \
                         change in the tab and saves it."
                    )
                } else if *unsaved {
                    format!(
                        "{name} has unsaved changes in the part Claude Code wants to change. \
                         LightLine saves them, then Claude Code reads the file again and asks \
                         once more."
                    )
                } else {
                    "Claude Code changes the file on disk; an open tab shows it at once. Undo \
                     these changes, under the answer, puts it back."
                        .to_string()
                };
                let code = match after {
                    Ok(after) => diff_lines(before, after),
                    Err(why) => vec![(CodeMark::More, format!("Can't show the change: {why}"))],
                };
                let yes = match (unsaved, fits_tab) {
                    (false, _) => "Yes",
                    (true, true) => "Save and Allow",
                    (true, false) => "Save and Ask Again",
                };
                let mut buttons = vec![
                    (yes, claude(ClaudeChoice::Yes), true),
                    (
                        "Yes, Allow Edits in This Chat",
                        claude(ClaudeChoice::AcceptEdits),
                        false,
                    ),
                ];
                if after.is_ok() {
                    buttons.push(("Open in Diff View", claude(ClaudeChoice::Review), false));
                }
                buttons.push(("No", claude(ClaudeChoice::No), false));
                CardContent {
                    title,
                    text,
                    code,
                    buttons,
                }
            }
            AskKind::Command(command) => {
                let folder = self
                    .ai
                    .claude
                    .as_ref()
                    .and_then(|_| self.claude_folder())
                    .and_then(|folder| folder.file_name().map(|name| name.to_owned()))
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "the folder".into());
                CardContent {
                    title: "Run this command?".into(),
                    text: format!(
                        "In {folder}. Its output goes to Anthropic with the conversation."
                    ),
                    code: cap(command
                        .lines()
                        .map(|line| (CodeMark::Plain, line.to_string()))
                        .collect()),
                    buttons: vec![
                        ("Yes", claude(ClaudeChoice::Yes), true),
                        (
                            "Yes, This Command in This Chat",
                            claude(ClaudeChoice::CommandInChat),
                            false,
                        ),
                        ("No", claude(ClaudeChoice::No), false),
                    ],
                }
            }
            AskKind::Other(summary) => CardContent {
                title: format!("Let Claude Code use {}?", ask.tool),
                text: summary.clone(),
                code: Vec::new(),
                buttons: vec![
                    ("Yes", claude(ClaudeChoice::Yes), true),
                    ("No", claude(ClaudeChoice::No), false),
                ],
            },
        }
    }

    /// A button on the card.
    pub(super) fn ai_card_button(&mut self, hwnd: HWND, button: CardButton) {
        match button {
            CardButton::Project(answer) => self.ai_answer_permission(hwnd, answer),
            CardButton::Claude(choice) => self.claude_answer(hwnd, choice),
        }
    }

    /// Answers Claude Code's open question.
    pub(super) fn claude_answer(&mut self, hwnd: HWND, choice: ClaudeChoice) {
        if choice == ClaudeChoice::Review {
            self.claude_review_ask(hwnd);
            return;
        }
        let Some(ask) = self.ai.claude_ask.take() else {
            return;
        };
        if self.claude_review {
            self.close_diff();
        }
        let allow = choice != ClaudeChoice::No;
        if choice == ClaudeChoice::AcceptEdits {
            self.ai.claude_accept_chat = true;
        }
        if allow
            && let AskKind::Change { ref path, .. } = ask.kind
            && let Some(index) = self.unsaved_tab(path)
        {
            // Claude Code read the saved file, so saving the tab would make
            // its edit fail: the change is made here, or it reads again.
            let message = self.claude_save_and_apply(index, path, &ask);
            if let Some(run) = &self.ai.claude {
                let _ = run
                    .session
                    .answer(&ask.request_id, false, &ask.input, &message);
            }
            self.claude_card_closed(hwnd);
            return;
        }
        if choice == ClaudeChoice::CommandInChat
            && let AskKind::Command(command) = &ask.kind
            && !self.ai.claude_allowed.contains(command)
        {
            self.ai.claude_allowed.push(command.clone());
        }
        if let Some(run) = &self.ai.claude {
            let _ = run
                .session
                .answer(&ask.request_id, allow, &ask.input, SAID_NO);
        }
        if !allow {
            self.focus_ai_input();
        }
        self.claude_card_closed(hwnd);
    }

    /// Save and Allow for a file with unsaved edits in tab `index`: saves
    /// them, then, when Claude Code's change fits the tab's text, makes it
    /// there (one Ctrl+Z) and saves again. Returns what Claude Code is told:
    /// its own edit is refused either way, since the file is no longer what
    /// it read.
    fn claude_save_and_apply(&mut self, index: usize, path: &Path, ask: &ClaudeAsk) -> String {
        let text = self.tabs[index].document.text();
        let after = claude_code::proposed_text(&ask.tool, &ask.input, Some(&text));
        if let Err(error) = self.save_tab_quietly(index) {
            // Not saved: say no rather than lose either version.
            return format!(
                "The user's unsaved edits to this file couldn't be saved ({error}), so the \
                 change was refused. Tell the user."
            );
        }
        let Ok(after) = after else {
            return READ_AGAIN.into();
        };
        self.claude_changed(path.to_path_buf(), Before::of(path));
        let (start, old_end, new_end) = changed_span(&text, &after);
        if old_end > start || new_end > start {
            let document = &self.tabs[index].document;
            let edit = (
                document.pos_at(start),
                document.pos_at(old_end),
                after[start..new_end].to_string(),
            );
            self.apply_edits_to_tab(index, vec![edit]);
            if let Err(error) = self.save_tab_quietly(index) {
                return format!(
                    "LightLine made your change in the user's open tab but couldn't save it \
                     ({error}). Don't make it again; tell the user to save the file."
                );
            }
        }
        self.refresh(self.hwnd);
        MADE_HERE.into()
    }

    // The card is answered: the answer goes on.
    fn claude_card_closed(&mut self, hwnd: HWND) {
        if let Some(entry) = self.ai.entries.last_mut() {
            entry.asking = false;
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Says no to an open question without asking: the answer was stopped,
    /// the chat ended.
    pub(super) fn claude_drop_ask(&mut self) {
        if let Some(ask) = self.ai.claude_ask.take() {
            if let Some(run) = &self.ai.claude {
                let _ = run
                    .session
                    .answer(&ask.request_id, false, &ask.input, SAID_NO);
            }
            if self.claude_review {
                self.close_diff();
            }
        }
    }

    /// The asked-about edit beside the file, in the diff view.
    fn claude_review_ask(&mut self, hwnd: HWND) {
        let Some(ClaudeAsk {
            kind:
                AskKind::Change {
                    before,
                    after: Ok(after),
                    ..
                },
            ..
        }) = &self.ai.claude_ask
        else {
            return;
        };
        let rows = workflow::text_diff_rows(before, after);
        self.close_diff();
        self.backbuffer = None;
        self.diff_rows = rows;
        self.diff_first = 0;
        self.claude_review = true;
        self.panel_focus = false;
        self.terminal_focus = false;
        self.ai.focused = false;
        self.status = "Allow lets Claude Code make this change  \u{00b7}  Don't Allow refuses it  \
                       \u{00b7}  Esc goes back to the card"
            .into();
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// An edit's lines clicked in answer `entry`: what the answer changed
    /// in `path`, from the copy kept for Undo these changes to the file now
    /// (its tab's text when that has unsaved edits).
    pub(super) fn claude_show_answer_diff(&mut self, hwnd: HWND, entry: usize, path: PathBuf) {
        let before = self.ai.entries.get(entry).and_then(|entry| {
            entry
                .claude_changes
                .iter()
                .find(|change| Self::same_path(&change.path, &path))
                .map(|change| change.before.clone())
        });
        let before = match before {
            Some(Before::Bytes(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
            Some(Before::Missing) => String::new(),
            Some(Before::TooLarge) => {
                self.status = "This file is too big to have kept a copy, so its change can't be \
                               shown"
                    .into();
                unsafe { InvalidateRect(hwnd, null(), 0) };
                return;
            }
            None => {
                self.status = "No copy of this file from before the answer was kept".into();
                unsafe { InvalidateRect(hwnd, null(), 0) };
                return;
            }
        };
        let after = match self.unsaved_tab(&path) {
            Some(tab) => self.tabs[tab].document.text(),
            None => std::fs::read(&path)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default(),
        };
        let rows = workflow::text_diff_rows(&before, &after);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.close_diff();
        self.backbuffer = None;
        self.status = if rows.is_empty() {
            "The file is the same as before this answer  \u{00b7}  Esc closes".into()
        } else {
            "What this answer changed in the file  \u{00b7}  Esc closes".into()
        };
        self.diff_rows = rows;
        self.diff_first = 0;
        self.claude_answer_diff = Some(name);
        self.panel_focus = false;
        self.terminal_focus = false;
        self.ai.focused = false;
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// The diff view's header while Claude Code's edit is shown.
    pub(super) fn claude_review_header(
        &self,
        right: i32,
    ) -> Option<super::ai_edits::CompareHeader> {
        use super::ai_edits::{CompareAction, CompareHeader};
        if !self.claude_review {
            return None;
        }
        let Some(ClaudeAsk {
            kind: AskKind::Change { name, exists, .. },
            ..
        }) = &self.ai.claude_ask
        else {
            return None;
        };
        let before = if *exists {
            format!("NOW  \u{00b7}  {name}")
        } else {
            format!("NEW FILE  \u{00b7}  {name}")
        };
        Some(CompareHeader {
            before,
            after: "CLAUDE CODE WANTS".into(),
            buttons: self.header_buttons(
                right,
                &[
                    ("Allow", 76, true, CompareAction::Apply),
                    ("Don't Allow", 104, false, CompareAction::Skip),
                ],
            ),
        })
    }

    /// A button in that header.
    pub(super) fn claude_review_action(
        &mut self,
        hwnd: HWND,
        action: super::ai_edits::CompareAction,
    ) {
        use super::ai_edits::CompareAction;
        match action {
            CompareAction::Apply => self.claude_answer(hwnd, ClaudeChoice::Yes),
            CompareAction::Skip => self.claude_answer(hwnd, ClaudeChoice::No),
            _ => {
                self.close_diff();
                unsafe { InvalidateRect(hwnd, null(), 0) };
            }
        }
    }

    /// Keys while Claude Code's card waits and the question box is empty:
    /// Enter is the first button, Esc is No, 1–4 pick a button.
    pub(super) fn claude_card_key(&mut self, hwnd: HWND, key: u32) -> bool {
        if self.ai.claude_ask.is_none() || !self.ai.input.is_empty() {
            return false;
        }
        let buttons = self.ai_card_content().buttons;
        let pick = match key {
            k if k == VK_RETURN as u32 => buttons.first().map(|(_, button, _)| *button),
            k if k == VK_ESCAPE as u32 => Some(CardButton::Claude(ClaudeChoice::No)),
            k @ 0x31..=0x34 => buttons
                .get((k - 0x31) as usize)
                .map(|(_, button, _)| *button),
            _ => None,
        };
        match pick {
            Some(button) => {
                self.ai_card_button(hwnd, button);
                true
            }
            None => false,
        }
    }

    /// A file Claude Code changed in the answer being received, as it was
    /// before; the first copy of each file is kept.
    pub(super) fn claude_changed(&mut self, path: PathBuf, before: Before) {
        let Some(entry) = self.ai.entries.last_mut() else {
            return;
        };
        if entry.claude_changes.len() >= MAX_UNDO_FILES
            || entry
                .claude_changes
                .iter()
                .any(|known| Self::same_path(&known.path, &path))
        {
            return;
        }
        entry.claude_changes.push(ClaudeChange { path, before });
    }

    /// Undo these changes: every file answer `index` changed goes back to
    /// how it was. A file with unsaved edits in a tab, or too big to have
    /// been kept, is left and named.
    pub(super) fn claude_undo_changes(&mut self, hwnd: HWND, index: usize) {
        let Some(changes) = self
            .ai
            .entries
            .get(index)
            .filter(|entry| !entry.changes_undone)
            .map(|entry| entry.claude_changes.clone())
        else {
            return;
        };
        let mut left = Vec::new();
        let mut restored = 0;
        for change in &changes {
            let name = self.ai_file_name(&change.path);
            if self.unsaved_tab(&change.path).is_some() {
                left.push(format!("{name} (unsaved edits)"));
                continue;
            }
            let result = match &change.before {
                Before::TooLarge => {
                    left.push(format!("{name} (too big to keep)"));
                    continue;
                }
                Before::Missing => match std::fs::remove_file(&change.path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                    _ => Ok(()),
                },
                Before::Bytes(bytes) => {
                    lightline::local_history::before_save(&change.path);
                    let written = std::fs::write(&change.path, bytes);
                    if written.is_ok() {
                        lightline::local_history::after_save(&change.path);
                    }
                    written
                }
            };
            match result {
                Ok(()) => restored += 1,
                Err(error) => left.push(format!("{name} ({error})")),
            }
        }
        if let Some(entry) = self.ai.entries.get_mut(index) {
            entry.changes_undone = left.is_empty();
        }
        let files = |count: usize| if count == 1 { "file" } else { "files" };
        self.status = if left.is_empty() {
            format!("Put back {restored} {}", files(restored))
        } else {
            format!(
                "Put back {restored} {}; left as they are: {}",
                files(restored),
                left.join(", ")
            )
        };
        self.refresh(hwnd);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lines_show_removed_then_added_and_cap() {
        let lines = diff_lines("a\nb\nc\n", "a\nB\nc\n");
        assert_eq!(
            lines,
            vec![
                (CodeMark::Removed, "b".to_string()),
                (CodeMark::Added, "B".to_string())
            ]
        );
        let before: String = (0..20).map(|n| format!("{n}\n")).collect();
        let lines = diff_lines(&before, "");
        assert_eq!(lines.len(), CARD_LINES);
        assert_eq!(lines.last().unwrap().0, CodeMark::More);
    }

    #[test]
    fn changed_span_is_the_smallest_replacement() {
        assert_eq!(changed_span("abc", "aXc"), (1, 2, 2));
        assert_eq!(changed_span("abc", "abc"), (3, 3, 3));
        assert_eq!(changed_span("ab", "abab"), (2, 2, 4));
        assert_eq!(changed_span("x\ny\n", "x\n"), (2, 4, 2));
        // é and è share their first byte: the span starts at the char.
        assert_eq!(changed_span("aé", "aè"), (1, 3, 3));
        // Same last byte, different chars: the span ends after them.
        assert_eq!(changed_span("\u{e9}", "\u{1e9}"), (0, 2, 2));
    }

    #[test]
    fn summary_is_one_short_line() {
        let input = serde_json::json!({"url": "https://example.com", "prompt": "a\nb"});
        let line = summary(&input);
        assert!(!line.contains('\n'));
        assert!(line.contains("url: https://example.com"));
    }

    #[test]
    fn before_reads_missing_and_present_files() {
        let dir = std::env::temp_dir().join(format!("ll-ask-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("a.txt");
        let _ = std::fs::remove_file(&file);
        assert_eq!(Before::of(&file), Before::Missing);
        std::fs::write(&file, b"x\r\n").unwrap();
        assert_eq!(Before::of(&file), Before::Bytes(b"x\r\n".to_vec()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
