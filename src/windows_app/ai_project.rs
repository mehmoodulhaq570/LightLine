//! Letting the AI Assistant's model look through the project
//! (design/ai-project-access-design.html, part 2). The tools themselves are
//! in lightline::ai_tools and the calling loop in lightline::ai; this file
//! takes the snapshot a question works from, asks the user once per chat,
//! and turns each tool call into a line in the answer.
//!
//! The question's worker thread waits on the user's answer to the
//! permission card; the card's buttons send it (`ai_answer_permission`).

use super::*;
use lightline::ai;
use lightline::ai_tools::{Problem, Project};
use lightline::settings::AiProjectAccess;

/// An open file with unsaved edits bigger than this is read from disk.
const MAX_EDITED_BYTES: usize = 4 * 1024 * 1024;

/// The user's answer to "Let … look through the project?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Permission {
    ForChat,
    Once,
    Deny,
}

/// What a step did, for its icon and the folded line's count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepKind {
    Search,
    Read,
    List,
    Problems,
    Change,
    Other,
}

impl StepKind {
    /// How a kept chat names it (lightline::chat_store).
    pub(super) fn key(self) -> &'static str {
        match self {
            StepKind::Search => "search",
            StepKind::Read => "read",
            StepKind::List => "list",
            StepKind::Problems => "problems",
            StepKind::Change => "change",
            StepKind::Other => "other",
        }
    }

    pub(super) fn from_key(key: &str) -> Self {
        match key {
            "search" => StepKind::Search,
            "read" => StepKind::Read,
            "list" => StepKind::List,
            "problems" => StepKind::Problems,
            "change" => StepKind::Change,
            _ => StepKind::Other,
        }
    }

    pub(super) fn of(tool: &str) -> Self {
        match tool {
            "search" => StepKind::Search,
            "read_file" => StepKind::Read,
            "list_files" => StepKind::List,
            "problems" => StepKind::Problems,
            "propose_edit" | "propose_new_file" => StepKind::Change,
            _ => StepKind::Other,
        }
    }
}

/// One tool call, as a line in the answer.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct AiStep {
    pub(super) summary: String,
    pub(super) error: bool,
    pub(super) kind: StepKind,
    /// For a read: the file and line clicking the line opens.
    pub(super) opened: Option<(PathBuf, usize)>,
    /// Where in the answer's text it came: the text's length then.
    pub(super) at: usize,
    /// Claude Code's steps are drawn as tool lines; the other providers'
    /// steps as the summary.
    pub(super) tool: Option<ToolLine>,
}

/// A Claude Code step as a line (design/claude-code-next-design.html,
/// part 2): a dot, the tool and what it was given, then what came of it,
/// and for an edit its first changed lines, for a command its last output.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ToolLine {
    /// "Read", "Search", "Edit", "Run"…
    pub(super) name: String,
    /// The file, pattern or command.
    pub(super) arg: String,
    /// "4 lines", "+1 −1", the reason it failed…
    pub(super) result: String,
    /// An edit's file, for Open diff.
    pub(super) path: Option<PathBuf>,
    pub(super) added: usize,
    pub(super) removed: usize,
    pub(super) diff: Vec<DiffLine>,
    /// A command's last lines of output.
    pub(super) output: Vec<String>,
}

/// A changed line under an edit: removed or added, with its number in the
/// file before or after; or "… N more lines" (`More`, no number).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DiffLine {
    pub(super) mark: super::claude_code_ask::CodeMark,
    pub(super) number: Option<usize>,
    pub(super) text: String,
}

/// An edit shows at most this many changed lines; Open diff shows all.
pub(super) const TOOL_DIFF_LINES: usize = 4;
/// A command shows at most this many of its last lines.
pub(super) const TOOL_OUTPUT_LINES: usize = 5;

/// The changed lines of `before` → `after` for an edit's tool line, and
/// how many lines were added and removed.
pub(super) fn tool_diff(before: &str, after: &str) -> (Vec<DiffLine>, usize, usize) {
    use super::claude_code_ask::CodeMark;
    let mut lines = Vec::new();
    let (mut added, mut removed) = (0, 0);
    // Removed then added, per block, as the diff view pairs them.
    let mut block: (Vec<DiffLine>, Vec<DiffLine>) = Default::default();
    let flush = |lines: &mut Vec<DiffLine>, block: &mut (Vec<DiffLine>, Vec<DiffLine>)| {
        lines.append(&mut block.0);
        lines.append(&mut block.1);
    };
    for row in workflow::text_diff_rows(before, after) {
        if !row.changed {
            flush(&mut lines, &mut block);
            continue;
        }
        if let Some(number) = row.before_number {
            removed += 1;
            block.0.push(DiffLine {
                mark: CodeMark::Removed,
                number: Some(number),
                text: row.before,
            });
        }
        if let Some(number) = row.after_number {
            added += 1;
            block.1.push(DiffLine {
                mark: CodeMark::Added,
                number: Some(number),
                text: row.after,
            });
        }
    }
    flush(&mut lines, &mut block);
    if lines.len() > TOOL_DIFF_LINES {
        let more = lines.len() - (TOOL_DIFF_LINES - 1);
        lines.truncate(TOOL_DIFF_LINES - 1);
        lines.push(DiffLine {
            mark: CodeMark::More,
            number: None,
            text: format!("\u{2026} {more} more lines"),
        });
    }
    (lines, added, removed)
}

/// The last lines a command printed, blank ones at the end left out, each
/// cut to a sensible length.
pub(super) fn tool_output(output: &str) -> Vec<String> {
    let lines: Vec<&str> = output.trim_end().lines().collect();
    lines[lines.len().saturating_sub(TOOL_OUTPUT_LINES)..]
        .iter()
        .map(|line| {
            let line = line.trim_end_matches('\r');
            if line.chars().count() > 200 {
                format!("{}\u{2026}", line.chars().take(200).collect::<String>())
            } else {
                line.to_string()
            }
        })
        .collect()
}

/// A task in Claude Code's task list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TaskState {
    Pending,
    Doing,
    Done,
}

impl TaskState {
    /// Claude Code's name for it, which kept chats use too.
    pub(super) fn key(self) -> &'static str {
        match self {
            TaskState::Pending => "pending",
            TaskState::Doing => "in_progress",
            TaskState::Done => "completed",
        }
    }

    pub(super) fn from_key(key: &str) -> Self {
        match key {
            "in_progress" => TaskState::Doing,
            "completed" => TaskState::Done,
            _ => TaskState::Pending,
        }
    }
}

/// Claude Code's task list from a TodoWrite call's input: each task's
/// state and text. At most 30 tasks.
pub(super) fn todo_tasks(input: &serde_json::Value) -> Vec<(TaskState, String)> {
    let Some(todos) = input.get("todos").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    todos
        .iter()
        .take(30)
        .filter_map(|todo| {
            let field = |key: &str| {
                todo.get(key)
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
            };
            let state = TaskState::from_key(field("status").unwrap_or_default());
            let text = field("content")?.lines().next().unwrap_or_default();
            Some((state, text.chars().take(160).collect()))
        })
        .collect()
}

/// "Looked at 3 places · 2 searches, 1 file": the line a finished answer's
/// steps fold into.
pub(super) fn folded_steps_label(steps: &[AiStep]) -> (String, String) {
    let count = |kind: StepKind| steps.iter().filter(|step| step.kind == kind).count();
    let plural = |count: usize, one: &str, many: &str| {
        format!("{count} {}", if count == 1 { one } else { many })
    };
    let mut parts = Vec::new();
    for (kind, one, many) in [
        (StepKind::Search, "search", "searches"),
        (StepKind::Read, "file", "files"),
        (StepKind::List, "folder", "folders"),
        (StepKind::Problems, "problems check", "problems checks"),
        (StepKind::Change, "change", "changes"),
    ] {
        let count = count(kind);
        if count > 0 {
            parts.push(plural(count, one, many));
        }
    }
    let title = if steps.len() == 1 {
        "Looked at 1 place".to_string()
    } else {
        format!("Looked at {} places", steps.len())
    };
    (title, parts.join(", "))
}

/// What a question with project access starts with.
pub(super) struct ProjectAccess {
    pub(super) project: Project,
    /// Allowed already: for this chat, or by the setting.
    pub(super) allowed: bool,
    /// Said to the model alongside the system prompt.
    pub(super) instructions: &'static str,
}

const TOOL_INSTRUCTIONS: &str = "You can look through the user's project with the tools \
search, list_files, read_file and problems. Use them when the question is about the project \
and you haven't been shown the code it needs; don't guess what a file contains. Paths are \
relative to the project's folder. Say which files your answer is based on. To change \
code, use propose_edit or propose_new_file rather than showing the whole changed file: the \
user reviews each proposal before anything changes, so say briefly what you proposed.";

impl App {
    /// The project as a question sees it, when the model may look through
    /// it: the setting allows it, a folder is open, and the model hasn't
    /// refused tools before. Unsaved edits are copied here, on the UI
    /// thread, once per question.
    pub(super) fn ai_project_access(&self, model: &str) -> Option<ProjectAccess> {
        let access = self.settings.ai_project_access;
        if access == AiProjectAccess::Off || self.ai.tools_refused.contains(model) {
            return None;
        }
        let root = self.workspace_root.clone()?;
        let mut edited = Vec::new();
        let mut problems = Vec::new();
        for tab in &self.tabs {
            let Some(path) = tab.document.path.clone() else {
                continue;
            };
            if !tab.unloaded
                && tab.document.is_dirty()
                && tab.document.byte_len() <= MAX_EDITED_BYTES
            {
                edited.push((path.clone(), tab.document.text()));
            }
            for diagnostic in &tab.diagnostics {
                let severity = match diagnostic.severity {
                    1 => "error",
                    2 => "warning",
                    _ => continue,
                };
                problems.push(Problem {
                    path: path.clone(),
                    line: diagnostic.range.start.line as usize + 1,
                    severity,
                    message: diagnostic.message.clone(),
                });
            }
        }
        Some(ProjectAccess {
            project: Project::new(root, edited, problems),
            allowed: access == AiProjectAccess::Always || self.ai.chat_allowed,
            instructions: TOOL_INSTRUCTIONS,
        })
    }

    /// The card's title and text, naming who receives what's read.
    pub(super) fn ai_permission_text(&self) -> (String, String) {
        let folder = self
            .workspace_root
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "the project".into());
        let endpoint = &self.settings.ai_endpoint;
        let (who, goes) = if ai::is_anthropic(endpoint) {
            ("Claude".to_string(), "is sent to Anthropic".to_string())
        } else if ai::is_local(endpoint) {
            let model = self.settings.ai_model.clone().unwrap_or_default();
            if ai::is_cloud_model(&model) {
                (model, "is sent to ollama.com".to_string())
            } else {
                (model, "stays on this PC".to_string())
            }
        } else {
            let model = self.settings.ai_model.clone().unwrap_or_default();
            (model, format!("is sent to {}", ai::host(endpoint)))
        };
        (
            format!("Let {who} look through {folder}?"),
            format!(
                "It wants to search and read files to answer. What it reads {goes}. It can't \
                 change anything, and each step is listed here."
            ),
        )
    }

    /// A button on the permission card.
    pub(super) fn ai_answer_permission(&mut self, hwnd: Win, answer: Permission) {
        if let Some((_, reply)) = self.ai.permission.take() {
            let _ = reply.send(answer);
        }
        if answer == Permission::ForChat {
            self.ai.chat_allowed = true;
        }
        for entry in &mut self.ai.entries {
            entry.asking = false;
        }
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    /// Clicking a "Read" line: the file, at the line it was read from.
    pub(super) fn ai_open_step(&mut self, hwnd: Win, path: PathBuf, line: usize) {
        self.open(hwnd, Some(path));
        let doc = self.doc();
        let line = line
            .saturating_sub(1)
            .min(doc.line_count().saturating_sub(1));
        self.doc_mut().unfold_to_reveal(line);
        self.move_cursor(Pos { line, byte: 0 }, false);
        self.keep_cursor_visible(hwnd);
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: StepKind) -> AiStep {
        AiStep {
            summary: String::new(),
            error: false,
            kind,
            opened: None,
            at: 0,
            tool: None,
        }
    }

    #[test]
    fn folded_steps_count_what_they_did() {
        let steps = [
            step(StepKind::Search),
            step(StepKind::Read),
            step(StepKind::Search),
        ];
        assert_eq!(
            folded_steps_label(&steps),
            ("Looked at 3 places".into(), "2 searches, 1 file".into())
        );
        assert_eq!(
            folded_steps_label(&[step(StepKind::Change)]),
            ("Looked at 1 place".into(), "1 change".into())
        );
    }

    #[test]
    fn an_edit_shows_its_first_changed_lines_with_their_numbers() {
        use super::super::claude_code_ask::CodeMark;
        let (lines, added, removed) = tool_diff(
            "fn add(a, b) {\n    return a - b;\n}\n",
            "fn add(a, b) {\n    return a + b;\n}\n",
        );
        assert_eq!((added, removed), (1, 1));
        let shown: Vec<_> = lines
            .iter()
            .map(|line| (line.mark, line.number, line.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (CodeMark::Removed, Some(2), "    return a - b;"),
                (CodeMark::Added, Some(2), "    return a + b;"),
            ]
        );
        // A long edit: three lines, then how many more.
        let after: String = (0..10).map(|n| format!("line {n}\n")).collect();
        let (lines, added, removed) = tool_diff("", &after);
        assert_eq!((added, removed), (10, 0));
        assert_eq!(lines.len(), TOOL_DIFF_LINES);
        assert_eq!(lines[3].mark, CodeMark::More);
        assert_eq!(lines[3].text, "\u{2026} 7 more lines");
    }

    #[test]
    fn a_command_shows_its_last_lines() {
        let output = "one\ntwo\nthree\nfour\nfive\nsix\n\n\n";
        assert_eq!(tool_output(output), ["two", "three", "four", "five", "six"]);
        assert!(tool_output("  \n").is_empty());
        assert_eq!(tool_output(&"x".repeat(300))[0].chars().count(), 201);
    }

    #[test]
    fn todo_write_gives_the_task_list() {
        let input = serde_json::json!({"todos": [
            {"content": "Read calc.js", "status": "completed", "activeForm": "Reading calc.js"},
            {"content": "Fix add", "status": "in_progress", "activeForm": "Fixing add"},
            {"content": "Run node calc.js", "status": "pending", "activeForm": "Running it"},
            {"content": "  ", "status": "pending"},
        ]});
        assert_eq!(
            todo_tasks(&input),
            [
                (TaskState::Done, "Read calc.js".into()),
                (TaskState::Doing, "Fix add".into()),
                (TaskState::Pending, "Run node calc.js".into()),
            ]
        );
        assert!(todo_tasks(&serde_json::json!({})).is_empty());
    }
}
