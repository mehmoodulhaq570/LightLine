//! The AI Assistant with Claude Code as its provider: one `claude` program
//! per conversation (lightline::claude_code), its events turned into the
//! panel's own (AiEvent) on the program's reader thread, so answers, steps
//! and errors show the way they do for the other providers.
//!
//! The program starts on the first question and stays for the next ones.
//! A new chat, another provider or another folder ends it; another model
//! starts it again with `--resume`, so the conversation carries on. So does
//! the next question after the program was stopped for being idle
//! (CLAUDE_IDLE_TIMER), or after a kept chat was opened again: the session
//! id is kept with the chat (chat_store).

use super::ai_chat::{ANSWER_FLUSH, AiEvent, ChatEntry};
use super::ai_project::{AiStep, StepKind, ToolLine};
use super::*;
use lightline::ai::Role;
use lightline::claude_code::{self, Event, Options, Session};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

/// One-shot: the program has been idle this long since its last answer,
/// so it's stopped; the conversation stays, for `--resume`.
pub(super) const CLAUDE_IDLE_TIMER: usize = 34;
const CLAUDE_IDLE_MS: u32 = 10 * 60 * 1000;

// Debug builds take LIGHTLINE_CLAUDE_IDLE_MS, so live checks needn't wait
// ten minutes.
fn idle_ms() -> u32 {
    if cfg!(debug_assertions)
        && let Some(ms) = std::env::var("LIGHTLINE_CLAUDE_IDLE_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
    {
        return ms;
    }
    CLAUDE_IDLE_MS
}

/// How many questions can wait while Claude Code answers.
const MAX_QUEUED: usize = 5;

// Debug builds take LIGHTLINE_CLAUDE_BILLED=1 to show costs on a
// subscription, so live checks can see the cost line.
fn billed_override() -> bool {
    cfg!(debug_assertions) && std::env::var("LIGHTLINE_CLAUDE_BILLED").is_ok_and(|v| v == "1")
}

const RESUME_LOST: &str = "Started a new Claude Code conversation: the earlier one wasn't found.";

/// The running program.
pub(super) struct ClaudeRun {
    pub(super) session: Session,
    /// Bumped by every start, so a stopped program's late events are
    /// ignored.
    generation: u64,
    model: String,
    effort: String,
    folder: PathBuf,
    /// The questions sent and not yet answered, oldest first: each event
    /// belongs to the oldest, and its `result` ends it. A stopped question
    /// stays until its `result` comes, so the next one's events aren't
    /// taken for it.
    turns: Arc<Mutex<VecDeque<u64>>>,
}

/// What the reader thread passes on besides the answer itself.
pub(super) enum ClaudeNews {
    /// The conversation's id, for `--resume`.
    Session(String),
    /// Claude asks to use a tool.
    Ask {
        request_id: String,
        tool: String,
        input: Value,
    },
    /// A file the answer changed, as it was before (for undo).
    Changed(PathBuf, super::claude_code_ask::Before),
    /// The program ended: its error output, if it had any.
    Exited(Option<String>),
    /// The slash commands it offers in this folder.
    Commands(Vec<claude_code::CommandInfo>),
    /// The conversation to resume is gone; the program is ending.
    ResumeLost,
    /// What answer `.0` cost, in US dollars (only when it's paid for).
    Cost(u64, f64),
    /// How much of the subscription's limits is used: session, week.
    Usage(Option<f64>, Option<f64>),
    /// Answer `.0`'s task list, from Claude Code's latest TodoWrite.
    Tasks(u64, Vec<(super::ai_project::TaskState, String)>),
}

/// Where a tool's path is shown from: relative to the folder when inside it.
fn shown_path(folder: &Path, path: &str) -> String {
    repo_relative(Path::new(path), folder)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| path.to_string())
}

fn input_text<'a>(input: &'a Value, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The step line for a Claude Code tool: its kind, the line while it runs,
/// and what it says once done.
fn describe(name: &str, input: &Value, folder: &Path) -> (StepKind, String, String) {
    let path = || shown_path(folder, input_text(input, "file_path"));
    let short = |text: &str| {
        let line = text.lines().next().unwrap_or_default();
        if line.chars().count() > 80 {
            format!("{}\u{2026}", line.chars().take(80).collect::<String>())
        } else {
            line.to_string()
        }
    };
    match name {
        "Read" => (
            StepKind::Read,
            format!("Reading {}", path()),
            format!("Read {}", path()),
        ),
        "Grep" => {
            let pattern = short(input_text(input, "pattern"));
            (
                StepKind::Search,
                format!("Searching for \u{201c}{pattern}\u{201d}"),
                format!("Searched for \u{201c}{pattern}\u{201d}"),
            )
        }
        "Glob" | "LS" => {
            let pattern = short(input_text(input, "pattern"));
            let shown = if pattern.is_empty() {
                shown_path(folder, input_text(input, "path"))
            } else {
                pattern
            };
            (
                StepKind::List,
                format!("Listing {shown}"),
                format!("Listed {shown}"),
            )
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => (
            StepKind::Change,
            format!("Changing {}", path()),
            format!("Changed {}", path()),
        ),
        "Bash" | "PowerShell" => {
            let command = short(input_text(input, "command"));
            (
                StepKind::Other,
                format!("Running {command}"),
                format!("Ran {command}"),
            )
        }
        other => (
            StepKind::Other,
            format!("Using {other}"),
            format!("Used {other}"),
        ),
    }
}

/// A tool's line as it starts: the tool as named there and what it was
/// given (design/claude-code-next-design.html, part 2).
fn tool_line(name: &str, input: &Value, folder: &Path) -> ToolLine {
    let path = || shown_path(folder, input_text(input, "file_path"));
    let first_line = |key: &str| {
        input_text(input, key)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    };
    let (shown, arg) = match name {
        "Read" => ("Read", path()),
        "Grep" => {
            let place = input_text(input, "glob");
            let place = if place.is_empty() {
                shown_path(folder, input_text(input, "path"))
            } else {
                place.to_string()
            };
            let pattern = format!("\u{201c}{}\u{201d}", first_line("pattern"));
            (
                "Search",
                if place.is_empty() {
                    pattern
                } else {
                    format!("{pattern} in {place}")
                },
            )
        }
        "Glob" | "LS" => {
            let pattern = first_line("pattern");
            (
                "List",
                if pattern.is_empty() {
                    shown_path(folder, input_text(input, "path"))
                } else {
                    pattern
                },
            )
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => ("Edit", path()),
        "Write" => ("Write", path()),
        "Bash" | "PowerShell" => ("Run", first_line("command")),
        "WebFetch" => ("Fetch", first_line("url")),
        "WebSearch" => ("Web search", first_line("query")),
        "Task" | "Agent" => ("Agent", first_line("description")),
        other => (other, String::new()),
    };
    ToolLine {
        name: shown.to_string(),
        arg,
        ..ToolLine::default()
    }
}

/// How many lines a Read gave: its output numbers each one ("    12→text"
/// or a tab after the number) and may end with a note that isn't the file.
fn read_lines(output: &str) -> usize {
    let numbered = output
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            let digits = line.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && matches!(line[digits..].chars().next(), Some('\u{2192}' | '\t'))
        })
        .count();
    if numbered > 0 {
        numbered
    } else {
        output.lines().count()
    }
}

/// An edit's lines from its input, when the file can't show them (it was
/// too big to copy, or LightLine made the edit in the open tab): the text
/// it replaced and the text it put there, without line numbers.
fn input_diff(name: &str, input: &Value) -> (String, String) {
    let pair = |edit: &Value| {
        (
            input_text(edit, "old_string").to_string(),
            input_text(edit, "new_string").to_string(),
        )
    };
    match name {
        "Edit" => pair(input),
        "MultiEdit" => {
            let edits: Vec<(String, String)> = input
                .get("edits")
                .and_then(Value::as_array)
                .map(|edits| edits.iter().map(pair).collect())
                .unwrap_or_default();
            let join = |part: fn(&(String, String)) -> &String| {
                edits
                    .iter()
                    .map(part)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            (join(|edit| &edit.0), join(|edit| &edit.1))
        }
        "Write" => (String::new(), input_text(input, "content").to_string()),
        _ => Default::default(),
    }
}

/// The step once the tool is done. `before` is the edited file as it was
/// before the tool ran, when it was copied.
fn finished_step(
    name: &str,
    input: &Value,
    folder: &Path,
    output: &str,
    error: bool,
    before: Option<&super::claude_code_ask::Before>,
) -> AiStep {
    use super::ai_project::{tool_diff, tool_output};
    use super::claude_code_ask::{Before, MADE_HERE, READ_AGAIN};
    let (kind, _, mut summary) = describe(name, input, folder);
    let mut tool = tool_line(name, input, folder);
    // Save and Allow: LightLine made the edit, or saved the tab first so
    // Claude Code reads the file again; its own edit was refused.
    let read_again = error && output.contains(READ_AGAIN);
    let error = error && !output.contains(MADE_HERE) && !read_again;
    if read_again {
        let path = summary.trim_start_matches("Changed ");
        summary = format!("Saved your edits to {path} first: Claude Code reads it again");
    } else if error {
        let reason = output.lines().next().unwrap_or_default().trim();
        summary = if reason.is_empty() {
            format!("{summary} (failed)")
        } else {
            format!("{summary}: {reason}")
        };
    } else if kind == StepKind::Search || kind == StepKind::List {
        let found = output
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        summary = format!("{summary} \u{00b7} {found} found");
    }
    let opened = (kind == StepKind::Read && !error).then(|| {
        let line = input
            .get("offset")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .max(1);
        (PathBuf::from(input_text(input, "file_path")), line as usize)
    });
    let lines = |text: &str| text.lines().filter(|line| !line.trim().is_empty()).count();
    let plural = |count: usize, one: &str| {
        if count == 1 {
            format!("1 {one}")
        } else {
            format!("{count} {one}s")
        }
    };
    if read_again {
        tool.result = "saved your edits first; Claude Code reads the file again".into();
    } else if error {
        tool.result = output
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("failed")
            .chars()
            .take(200)
            .collect();
    } else {
        match kind {
            StepKind::Read => tool.result = plural(read_lines(output), "line"),
            StepKind::Search | StepKind::List => tool.result = format!("{} found", lines(output)),
            StepKind::Change => {
                let path = claude_code::changed_file(name, input).unwrap_or_default();
                // From the file, with line numbers; else from the input.
                let from_file = match before {
                    Some(Before::Bytes(before)) => std::fs::read(&path).ok().map(|after| {
                        tool_diff(
                            &String::from_utf8_lossy(before),
                            &String::from_utf8_lossy(&after),
                        )
                    }),
                    Some(Before::Missing) => std::fs::read(&path)
                        .ok()
                        .map(|after| tool_diff("", &String::from_utf8_lossy(&after))),
                    _ => None,
                };
                let (diff, added, removed) = from_file
                    .filter(|(diff, ..)| !diff.is_empty())
                    .unwrap_or_else(|| {
                        let (old, new) = input_diff(name, input);
                        let (mut diff, added, removed) = tool_diff(&old, &new);
                        for line in &mut diff {
                            line.number = None;
                        }
                        (diff, added, removed)
                    });
                tool.result = format!("+{added} \u{2212}{removed}");
                tool.diff = diff;
                tool.added = added;
                tool.removed = removed;
                tool.path = (!path.as_os_str().is_empty()).then_some(path);
            }
            _ if tool.name == "Run" => {
                tool.output = tool_output(output);
                if tool.output.is_empty() {
                    tool.result = "no output".into();
                }
            }
            _ => {}
        }
    }
    AiStep {
        summary,
        error,
        kind,
        opened,
        at: 0,
        tool: Some(tool),
    }
}

/// What the reader thread keeps between events: text not sent yet, and
/// the tools still running.
struct Reader {
    generation: u64,
    folder: PathBuf,
    turns: Arc<Mutex<VecDeque<u64>>>,
    tx: Sender<AiEvent>,
    hwnd: isize,
    pending: String,
    flushed: Instant,
    /// Words went out since the last block ended: the next words start a
    /// new paragraph.
    wrote: bool,
    needs_break: bool,
    tools: HashMap<String, (String, Value)>,
    /// The files the running tools will change, as they are before.
    before: HashMap<String, (PathBuf, super::claude_code_ask::Before)>,
    /// Whether answers cost money (an API key), and the program's total
    /// cost so far: each answer's cost is the difference.
    billed: bool,
    total_cost: f64,
}

impl Reader {
    fn wake(&self) {
        unsafe { PostMessageW(self.hwnd as HWND, AI_EVENT_MESSAGE, 0, 0) };
    }

    fn send(&self, event: AiEvent) {
        let _ = self.tx.send(event);
        self.wake();
    }

    fn turn(&self) -> Option<u64> {
        self.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .front()
            .copied()
    }

    fn flush(&mut self) {
        self.flushed = Instant::now();
        if self.pending.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending);
        if let Some(turn) = self.turn() {
            self.send(AiEvent::Text(turn, text));
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Started {
                session_id, billed, ..
            } => {
                self.billed = billed || billed_override();
                self.send(AiEvent::Claude(
                    self.generation,
                    ClaudeNews::Session(session_id),
                ));
            }
            Event::Usage { session, week } => self.send(AiEvent::Claude(
                self.generation,
                ClaudeNews::Usage(session, week),
            )),
            Event::Text(words) => {
                if std::mem::take(&mut self.needs_break) {
                    self.pending.push_str("\n\n");
                }
                self.pending.push_str(&words);
                self.wrote = true;
                if self.flushed.elapsed() >= ANSWER_FLUSH {
                    self.flush();
                }
            }
            Event::Pause => {
                if std::mem::take(&mut self.wrote) {
                    self.needs_break = true;
                }
                self.flush();
            }
            Event::Tool { id, name, input } => {
                self.flush();
                // The task list shows as a card that changes, not a step.
                if name == "TodoWrite" {
                    if let Some(turn) = self.turn() {
                        let tasks = super::ai_project::todo_tasks(&input);
                        self.send(AiEvent::Claude(
                            self.generation,
                            ClaudeNews::Tasks(turn, tasks),
                        ));
                    }
                    return;
                }
                if let Some(turn) = self.turn() {
                    let (kind, running, _) = describe(&name, &input, &self.folder);
                    let tool = tool_line(&name, &input, &self.folder);
                    self.send(AiEvent::Running(turn, kind, running, Some(tool)));
                }
                // Copied now, before the tool runs, for Undo these changes.
                if let Some(path) = claude_code::changed_file(&name, &input) {
                    let before = super::claude_code_ask::Before::of(&path);
                    self.before.insert(id.clone(), (path, before));
                }
                // Bounded by the answer: a turn's tools end with it.
                self.tools.insert(id, (name, input));
            }
            Event::ToolDone {
                id,
                output,
                is_error,
            } => {
                self.flush();
                let before = self.before.remove(&id);
                let Some((name, input)) = self.tools.remove(&id) else {
                    return;
                };
                // Made before the copy goes to the answer's undo list: an
                // edit's lines come from it.
                let step = finished_step(
                    &name,
                    &input,
                    &self.folder,
                    &output,
                    is_error,
                    before.as_ref().map(|(_, before)| before),
                );
                if let Some((path, before)) = before
                    && !is_error
                {
                    self.send(AiEvent::Claude(
                        self.generation,
                        ClaudeNews::Changed(path, before),
                    ));
                }
                if let Some(turn) = self.turn() {
                    self.send(AiEvent::Step(turn, step));
                }
            }
            Event::Permission {
                request_id,
                tool,
                input,
            } => {
                self.flush();
                self.send(AiEvent::Claude(
                    self.generation,
                    ClaudeNews::Ask {
                        request_id,
                        tool,
                        input,
                    },
                ));
            }
            // Fills the model menu after a restart too, not only after the
            // provider check.
            Event::Models(models) => self.send(AiEvent::ClaudeModels(models)),
            Event::Commands(commands) => self.send(AiEvent::Claude(
                self.generation,
                ClaudeNews::Commands(commands),
            )),
            Event::ResumeLost => {
                self.pending.clear();
                self.send(AiEvent::Claude(self.generation, ClaudeNews::ResumeLost));
            }
            Event::TurnEnded { error, cost_usd } => {
                self.flush();
                self.tools.clear();
                self.before.clear();
                self.needs_break = false;
                self.wrote = false;
                let turn = self
                    .turns
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let cost = cost_usd.map(|total| {
                    let cost = (total - self.total_cost).max(0.0);
                    self.total_cost = total;
                    cost
                });
                if let Some(turn) = turn {
                    if self.billed
                        && let Some(cost) = cost
                    {
                        self.send(AiEvent::Claude(
                            self.generation,
                            ClaudeNews::Cost(turn, cost),
                        ));
                    }
                    self.send(AiEvent::Done(turn, error.map_or(Ok(()), Err)));
                }
            }
        }
    }
}

impl App {
    /// The folder Claude Code works in: the open folder, else the active
    /// file's.
    // In its plain form: the program and the commands it runs may not take
    // canonicalize()'s `\\?\` one.
    pub(super) fn claude_folder(&self) -> Option<PathBuf> {
        let folder = self.workspace_root.clone().or_else(|| {
            self.doc()
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
        })?;
        Some(PathBuf::from(display_path(&folder)))
    }

    /// The permission mode to use: the setting, unless it's the one that
    /// skips every question and that isn't allowed.
    pub(super) fn claude_mode(&self) -> String {
        let mode = self.settings.claude_code_mode.as_str();
        if mode == "bypassPermissions" && !self.settings.claude_code_allow_bypass {
            "manual".into()
        } else {
            mode.to_string()
        }
    }

    /// Picks a permission mode: kept in the settings and, while the
    /// program runs, changed in it at once.
    pub(super) fn ai_set_claude_mode(&mut self, mode: &str) {
        self.settings.claude_code_mode = mode.to_string();
        let _ = self.settings.save();
        let mode = self.claude_mode();
        if let Some(run) = &mut self.ai.claude {
            let _ = run.session.set_mode(&mode);
        }
    }

    /// Picks an effort ("" for the provider's own choice). Claude Code uses
    /// it from the next question, which restarts the program with
    /// `--resume`; Claude's API from the next answer.
    pub(super) fn ai_set_claude_effort(&mut self, effort: &str) {
        if self.claude_code_on() {
            self.settings.claude_code_effort = effort.to_string();
        } else {
            self.settings.ai_effort = effort.to_string();
            lightline::ai::set_chat_effort(effort);
        }
        let _ = self.settings.save();
    }

    /// Ends the program and forgets the conversation: a new chat, another
    /// provider, an earlier chat opened.
    pub(super) fn ai_end_claude_code(&mut self) {
        self.claude_unqueue();
        self.claude_drop_ask();
        self.ai.claude = None;
        self.ai.claude_session = None;
    }

    /// Stops the question in progress; the program stays.
    pub(super) fn ai_interrupt_claude_code(&mut self) {
        if let Some(run) = &mut self.ai.claude {
            let _ = run.session.interrupt();
        }
    }

    // Shows `question` with `error` as its answer, when it couldn't be sent.
    fn claude_not_sent(&mut self, hwnd: Win, question: ChatEntry, error: String) {
        self.ai.entries.push(question);
        let mut answer = ChatEntry::new(Role::Assistant, String::new(), String::new());
        answer.error = Some(error);
        self.ai.entries.push(answer);
        self.ai.follow.set(true);
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    // Starts the program for `model` in `folder`, resuming the conversation
    // when it was in the same folder.
    fn claude_start(&mut self, hwnd: Win, model: &str, folder: &Path) -> Result<(), String> {
        self.ai.claude = None;
        let program = claude_code::find_program().ok_or_else(|| {
            "Claude Code isn't installed: no claude program was found on PATH. Install it, \
             then Check connection in AI: Choose Provider\u{2026}"
                .to_string()
        })?;
        let resume = self
            .ai
            .claude_session
            .as_ref()
            .filter(|(at, _)| at == folder)
            .map(|(_, id)| id.clone());
        self.ai.claude_generation += 1;
        let generation = self.ai.claude_generation;
        let turns = Arc::new(Mutex::new(VecDeque::new()));
        let mut reader = Reader {
            generation,
            folder: folder.to_path_buf(),
            turns: Arc::clone(&turns),
            tx: self.ai.tx.clone(),
            hwnd: hwnd.0 as isize,
            pending: String::new(),
            flushed: Instant::now(),
            wrote: false,
            needs_break: false,
            tools: HashMap::new(),
            before: HashMap::new(),
            billed: false,
            total_cost: 0.0,
        };
        let exit_tx = self.ai.tx.clone();
        let hwnd_value = hwnd.0 as isize;
        let effort = self.settings.claude_code_effort.clone();
        let options = Options {
            model: model.to_string(),
            effort: (!effort.is_empty()).then(|| effort.clone()),
            mode: self.claude_mode(),
            resume,
        };
        let session = Session::start(
            &program,
            folder,
            &options,
            move |event| reader.event(event),
            move |errors| {
                let _ = exit_tx.send(AiEvent::Claude(generation, ClaudeNews::Exited(errors)));
                unsafe { PostMessageW(hwnd_value as HWND, AI_EVENT_MESSAGE, 0, 0) };
            },
        )
        .map_err(|error| {
            format!(
                "Couldn't start Claude Code ({}): {error}",
                program.display()
            )
        })?;
        self.ai.claude = Some(ClaudeRun {
            session,
            generation,
            model: model.to_string(),
            effort,
            folder: folder.to_path_buf(),
            turns,
        });
        Ok(())
    }

    /// Sends `question` to Claude Code, starting it if needed.
    pub(super) fn ai_start_claude(&mut self, hwnd: Win, model: String, question: ChatEntry) {
        let Some(folder) = self.claude_folder() else {
            self.claude_not_sent(
                hwnd,
                question,
                "Open a folder or a saved file first: Claude Code works in a folder.".into(),
            );
            return;
        };
        let running = self.ai.claude.as_ref().is_some_and(|run| {
            run.model == model
                && run.folder == folder
                && run.effort == self.settings.claude_code_effort
        });
        if !running && let Err(error) = self.claude_start(hwnd, &model, &folder) {
            self.claude_not_sent(hwnd, question, error);
            return;
        }
        unsafe { KillTimer(hwnd.0, CLAUDE_IDLE_TIMER) };
        let prompt = question.prompt.clone();
        self.ai.entries.push(question);
        let mut answer = ChatEntry::new(Role::Assistant, String::new(), String::new());
        answer.started = Some(Instant::now());
        answer.model = model;
        self.ai.entries.push(answer);
        self.ai.follow.set(true);

        self.ai.next_request += 1;
        let id = self.ai.next_request;
        self.ai.request = Some((id, Arc::new(AtomicBool::new(false))));
        let Some(run) = &self.ai.claude else {
            return;
        };
        run.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(id);
        if let Err(error) = run.session.ask(&prompt) {
            self.ai.claude = None;
            let _ = self.ai.tx.send(AiEvent::Done(
                id,
                Err(format!(
                    "Couldn't send the question to Claude Code: {error}"
                )),
            ));
            unsafe { PostMessageW(hwnd.0, AI_EVENT_MESSAGE, 0, 0) };
        }
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    /// Whether a question asked now can wait for the answer being
    /// received: with Claude Code, up to MAX_QUEUED of them.
    pub(super) fn claude_can_queue(&self) -> bool {
        self.claude_code_on() && self.ai.claude_queued.len() < MAX_QUEUED
    }

    /// An answer ended: the first queued question goes to Claude Code.
    pub(super) fn claude_send_queued(&mut self, hwnd: Win) {
        if self.ai.busy() || !self.claude_code_on() {
            return;
        }
        let (Some(model), Some(question)) = (
            self.settings.ai_model.clone(),
            self.ai.claude_queued.pop_front(),
        ) else {
            return;
        };
        self.ai_start_claude(hwnd, model, question);
        // It couldn't be sent (its error shows): the rest go back in the box.
        if !self.ai.busy() {
            self.claude_unqueue();
        }
    }

    /// The queued questions go back into the box, unsent: after Stop, a new
    /// chat or another provider.
    pub(super) fn claude_unqueue(&mut self) {
        if self.ai.claude_queued.is_empty() {
            return;
        }
        let mut texts: Vec<String> = self.ai.claude_queued.drain(..).map(|q| q.text).collect();
        if !self.ai.input.trim().is_empty() {
            texts.push(std::mem::take(&mut self.ai.input));
        }
        self.ai.input = texts.join("\n\n");
        self.ai.caret = self.ai.input.len();
        self.ai.anchor = None;
    }

    /// After an answer: stops the program once it has been idle for
    /// CLAUDE_IDLE_MS (one-shot; a question in between disarms it).
    pub(super) fn claude_idle_arm(&self, hwnd: Win) {
        if self.ai.claude.is_some() {
            unsafe { SetTimer(hwnd.0, CLAUDE_IDLE_TIMER, idle_ms(), None) };
        }
    }

    /// CLAUDE_IDLE_TIMER: ends the idle program, keeping the conversation:
    /// the next question starts it again with `--resume`.
    pub(super) fn claude_idle_done(&mut self, hwnd: Win) {
        unsafe { KillTimer(hwnd.0, CLAUDE_IDLE_TIMER) };
        if self.ai.request.is_none() && self.ai.claude_ask.is_none() {
            self.ai.claude = None;
        }
    }

    // `--resume` named a conversation Claude Code no longer has (cleaned
    // up, or another PC's): the question goes to a new one, with a note.
    fn claude_resume_lost(&mut self, hwnd: Win) {
        let Some(run) = self.ai.claude.take() else {
            return;
        };
        self.ai.claude_session = None;
        let Some((id, _)) = self.ai.request.clone() else {
            return;
        };
        let prompt = self
            .ai
            .entries
            .iter()
            .rev()
            .find(|entry| entry.role == Role::User)
            .map(|entry| entry.prompt.clone())
            .unwrap_or_default();
        let sent =
            self.claude_start(hwnd, &run.model, &run.folder)
                .and_then(|()| {
                    let Some(fresh) = &self.ai.claude else {
                        return Err("Claude Code didn't start.".to_string());
                    };
                    fresh
                        .turns
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push_back(id);
                    fresh.session.ask(&prompt).map_err(|error| {
                        format!("Couldn't send the question to Claude Code: {error}")
                    })
                });
        match sent {
            Ok(()) => {
                if let Some(entry) = self.ai.entries.last_mut() {
                    entry.note = Some(RESUME_LOST.into());
                }
            }
            Err(error) => {
                self.ai.claude = None;
                let _ = self.ai.tx.send(AiEvent::Done(id, Err(error)));
                unsafe { PostMessageW(hwnd.0, AI_EVENT_MESSAGE, 0, 0) };
            }
        }
    }

    /// AiEvent::Claude: what the program reported besides the answer.
    pub(super) fn ai_claude_news(&mut self, hwnd: Win, generation: u64, news: ClaudeNews) {
        let current = self
            .ai
            .claude
            .as_ref()
            .is_some_and(|run| run.generation == generation);
        if !current {
            return;
        }
        match news {
            ClaudeNews::Session(id) => {
                if let Some(run) = &self.ai.claude {
                    self.ai.claude_session = Some((run.folder.clone(), id));
                }
            }
            ClaudeNews::Ask {
                request_id,
                tool,
                input,
            } => {
                let web = matches!(tool.as_str(), "WebSearch" | "WebFetch");
                if web && let Some(run) = &self.ai.claude {
                    let allow = self.settings.claude_code_web;
                    let message = "The user turned off web search and fetching pages for \
                                   Claude Code. Answer without the web.";
                    let _ = run.session.answer(&request_id, allow, &input, message);
                    if !allow
                        && self.ai.request.is_some()
                        && let Some(entry) = self.ai.entries.last_mut()
                    {
                        entry.note = Some(
                            "Claude Code wanted the web. Turn on Web search in the + menu to \
                             allow it."
                                .into(),
                        );
                    }
                    return;
                }
                self.claude_ask(hwnd, request_id, tool, input);
            }
            ClaudeNews::Changed(path, before) => self.claude_changed(path, before),
            ClaudeNews::Commands(commands) => self.ai.claude_commands = commands,
            ClaudeNews::ResumeLost => self.claude_resume_lost(hwnd),
            ClaudeNews::Cost(turn, cost) => {
                if self.ai_current(turn)
                    && let Some(entry) = self.ai.entries.last_mut()
                {
                    entry.cost = Some(cost);
                }
            }
            ClaudeNews::Tasks(turn, tasks) => {
                if self.ai_current(turn)
                    && let Some(entry) = self.ai.entries.last_mut()
                {
                    entry.tasks = tasks;
                }
            }
            ClaudeNews::Usage(session, week) => self.ai.claude_usage = Some((session, week)),
            ClaudeNews::Exited(errors) => {
                self.ai.claude = None;
                if self.ai.claude_ask.take().is_some() && self.claude_review {
                    self.close_diff();
                }
                if let Some((id, _)) = &self.ai.request {
                    let mut message = "Claude Code stopped unexpectedly.".to_string();
                    if let Some(errors) = errors {
                        let last = errors.lines().rev().find(|l| !l.trim().is_empty());
                        if let Some(last) = last {
                            message.push(' ');
                            message.push_str(last.trim());
                        }
                    }
                    let _ = self.ai.tx.send(AiEvent::Done(*id, Err(message)));
                    unsafe { PostMessageW(hwnd.0, AI_EVENT_MESSAGE, 0, 0) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn steps_name_paths_inside_the_folder_relative_to_it() {
        let folder = Path::new(r"C:\work");
        let read = json!({"file_path": r"C:\work\src\main.rs", "offset": 40});
        let step = finished_step("Read", &read, folder, "1\tfn main() {}", false, None);
        assert_eq!(step.summary, "Read src/main.rs");
        assert_eq!(step.kind, StepKind::Read);
        assert_eq!(
            step.opened,
            Some((PathBuf::from(r"C:\work\src\main.rs"), 40))
        );
        // The open folder in canonicalize()'s form, in other letter case.
        let verbatim = Path::new(r"\\?\C:\Work");
        let step = finished_step("Read", &read, verbatim, "", false, None);
        assert_eq!(step.summary, "Read src/main.rs");
        let outside = json!({"file_path": r"D:\other\notes.md"});
        assert_eq!(
            finished_step("Read", &outside, folder, "", false, None).summary,
            r"Read D:\other\notes.md"
        );
    }

    #[test]
    fn searches_count_what_they_found_and_failures_say_why() {
        let folder = Path::new(r"C:\work");
        let grep = json!({"pattern": "fn sum"});
        let step = finished_step("Grep", &grep, folder, "src/a.rs\nsrc/b.rs\n", false, None);
        assert_eq!(
            step.summary,
            "Searched for \u{201c}fn sum\u{201d} \u{00b7} 2 found"
        );
        let bash = json!({"command": "cargo test\necho done"});
        let (_, running, _) = describe("Bash", &bash, folder);
        assert_eq!(running, "Running cargo test");
        let failed = finished_step(
            "Bash",
            &bash,
            folder,
            "error: no Cargo.toml\nmore",
            true,
            None,
        );
        assert!(failed.error);
        assert_eq!(failed.summary, "Ran cargo test: error: no Cargo.toml");
        assert_eq!(failed.opened, None);
        // An edit LightLine made itself (Save and Allow) is done, not failed.
        let edit = json!({"file_path": "C:\\p\\src\\a.rs", "old_string": "a", "new_string": "b"});
        let output = super::super::claude_code_ask::MADE_HERE;
        assert!(!finished_step("Edit", &edit, folder, output, true, None).error);
        let output = super::super::claude_code_ask::READ_AGAIN;
        let step = finished_step("Edit", &edit, folder, output, true, None);
        assert!(!step.error);
        assert_eq!(
            step.summary,
            "Saved your edits to C:\\p\\src\\a.rs first: Claude Code reads it again"
        );
    }

    #[test]
    fn tool_lines_name_the_tool_what_it_got_and_what_came_of_it() {
        let folder = Path::new(r"C:\work");
        let tool = |name: &str, input: Value, output: &str, error: bool| {
            finished_step(name, &input, folder, output, error, None)
                .tool
                .unwrap()
        };
        let read = tool(
            "Read",
            json!({"file_path": r"C:\work\calc.js"}),
            "     1\u{2192}function add(a, b) {\n     2\u{2192}  return a - b;\n\n<system-reminder>x</system-reminder>",
            false,
        );
        assert_eq!(
            (read.name.as_str(), read.arg.as_str(), read.result.as_str()),
            ("Read", "calc.js", "2 lines")
        );
        let grep = tool(
            "Grep",
            json!({"pattern": "fn report", "path": r"C:\work\src"}),
            "src/report.rs\n",
            false,
        );
        assert_eq!(
            (grep.name.as_str(), grep.arg.as_str(), grep.result.as_str()),
            ("Search", "\u{201c}fn report\u{201d} in src", "1 found")
        );
        let run = tool("Bash", json!({"command": "node calc.js"}), "5\n", false);
        assert_eq!(
            (run.name.as_str(), run.arg.as_str()),
            ("Run", "node calc.js")
        );
        assert_eq!(
            (run.result.as_str(), run.output.clone()),
            ("", vec!["5".to_string()])
        );
        let quiet = tool("Bash", json!({"command": "true"}), "", false);
        assert_eq!(quiet.result, "no output");
        let failed = tool(
            "Bash",
            json!({"command": "cargo t"}),
            "\nerror: no Cargo.toml",
            true,
        );
        assert_eq!(failed.result, "error: no Cargo.toml");
        assert!(failed.output.is_empty());
        let other = tool("WebSearch", json!({"query": "rust 1.98"}), "…", false);
        assert_eq!(
            (other.name.as_str(), other.arg.as_str()),
            ("Web search", "rust 1.98")
        );
    }

    #[test]
    fn an_edit_line_shows_its_change_from_the_copy_taken_before() {
        use super::super::claude_code_ask::{Before, CodeMark, MADE_HERE};
        let dir = std::env::temp_dir().join(format!("lightline-tool-diff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("calc.js");
        std::fs::write(&path, "function add(a, b) {\n  return a + b;\n}\n").unwrap();
        let before = Before::Bytes(b"function add(a, b) {\n  return a - b;\n}\n".to_vec());
        let input = json!({"file_path": path.to_string_lossy(), "old_string": "a - b", "new_string": "a + b"});
        let step = finished_step("Edit", &input, &dir, "Updated", false, Some(&before));
        let tool = step.tool.unwrap();
        assert_eq!((tool.name.as_str(), tool.arg.as_str()), ("Edit", "calc.js"));
        assert_eq!(tool.result, "+1 \u{2212}1");
        assert_eq!(tool.path.as_deref(), Some(path.as_path()));
        let lines: Vec<_> = tool
            .diff
            .iter()
            .map(|line| (line.mark, line.number, line.text.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (CodeMark::Removed, Some(2), "  return a - b;"),
                (CodeMark::Added, Some(2), "  return a + b;"),
            ]
        );
        // LightLine made it in the open tab (the file is as before): the
        // lines come from the edit itself, without numbers.
        let same = Before::Bytes(std::fs::read(&path).unwrap());
        let step = finished_step("Edit", &input, &dir, MADE_HERE, true, Some(&same));
        let tool = step.tool.unwrap();
        assert!(!step.error);
        assert_eq!(tool.result, "+1 \u{2212}1");
        assert_eq!(tool.diff[0].text, "a - b");
        assert_eq!(tool.diff[0].number, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_tools_are_named() {
        let (kind, running, done) = describe("WebFetch", &json!({}), Path::new("C:\\"));
        assert_eq!(kind, StepKind::Other);
        assert_eq!(
            (running.as_str(), done.as_str()),
            ("Using WebFetch", "Used WebFetch")
        );
    }
}
