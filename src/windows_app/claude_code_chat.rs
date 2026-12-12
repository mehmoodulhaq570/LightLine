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
use super::ai_project::{AiStep, StepKind};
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

/// The step once the tool is done.
fn finished_step(name: &str, input: &Value, folder: &Path, output: &str, error: bool) -> AiStep {
    use super::claude_code_ask::{MADE_HERE, READ_AGAIN};
    let (kind, _, mut summary) = describe(name, input, folder);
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
    AiStep {
        summary,
        error,
        kind,
        opened,
        at: 0,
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
                if let Some(turn) = self.turn() {
                    let (kind, running, _) = describe(&name, &input, &self.folder);
                    self.send(AiEvent::Running(turn, kind, running));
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
                if let Some((path, before)) = before
                    && !is_error
                {
                    self.send(AiEvent::Claude(
                        self.generation,
                        ClaudeNews::Changed(path, before),
                    ));
                }
                if let Some(turn) = self.turn() {
                    let step = finished_step(&name, &input, &self.folder, &output, is_error);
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
    fn claude_not_sent(&mut self, hwnd: HWND, question: ChatEntry, error: String) {
        self.ai.entries.push(question);
        let mut answer = ChatEntry::new(Role::Assistant, String::new(), String::new());
        answer.error = Some(error);
        self.ai.entries.push(answer);
        self.ai.follow.set(true);
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    // Starts the program for `model` in `folder`, resuming the conversation
    // when it was in the same folder.
    fn claude_start(&mut self, hwnd: HWND, model: &str, folder: &Path) -> Result<(), String> {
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
            hwnd: hwnd as isize,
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
        let hwnd_value = hwnd as isize;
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
    pub(super) fn ai_start_claude(&mut self, hwnd: HWND, model: String, question: ChatEntry) {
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
        unsafe { KillTimer(hwnd, CLAUDE_IDLE_TIMER) };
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
            unsafe { PostMessageW(hwnd, AI_EVENT_MESSAGE, 0, 0) };
        }
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }

    /// Whether a question asked now can wait for the answer being
    /// received: with Claude Code, up to MAX_QUEUED of them.
    pub(super) fn claude_can_queue(&self) -> bool {
        self.claude_code_on() && self.ai.claude_queued.len() < MAX_QUEUED
    }

    /// An answer ended: the first queued question goes to Claude Code.
    pub(super) fn claude_send_queued(&mut self, hwnd: HWND) {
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
    pub(super) fn claude_idle_arm(&self, hwnd: HWND) {
        if self.ai.claude.is_some() {
            unsafe { SetTimer(hwnd, CLAUDE_IDLE_TIMER, idle_ms(), None) };
        }
    }

    /// CLAUDE_IDLE_TIMER: ends the idle program, keeping the conversation:
    /// the next question starts it again with `--resume`.
    pub(super) fn claude_idle_done(&mut self, hwnd: HWND) {
        unsafe { KillTimer(hwnd, CLAUDE_IDLE_TIMER) };
        if self.ai.request.is_none() && self.ai.claude_ask.is_none() {
            self.ai.claude = None;
        }
    }

    // `--resume` named a conversation Claude Code no longer has (cleaned
    // up, or another PC's): the question goes to a new one, with a note.
    fn claude_resume_lost(&mut self, hwnd: HWND) {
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
                unsafe { PostMessageW(hwnd, AI_EVENT_MESSAGE, 0, 0) };
            }
        }
    }

    /// AiEvent::Claude: what the program reported besides the answer.
    pub(super) fn ai_claude_news(&mut self, hwnd: HWND, generation: u64, news: ClaudeNews) {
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
                    unsafe { PostMessageW(hwnd, AI_EVENT_MESSAGE, 0, 0) };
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
        let step = finished_step("Read", &read, folder, "1\tfn main() {}", false);
        assert_eq!(step.summary, "Read src/main.rs");
        assert_eq!(step.kind, StepKind::Read);
        assert_eq!(
            step.opened,
            Some((PathBuf::from(r"C:\work\src\main.rs"), 40))
        );
        // The open folder in canonicalize()'s form, in other letter case.
        let verbatim = Path::new(r"\\?\C:\Work");
        let step = finished_step("Read", &read, verbatim, "", false);
        assert_eq!(step.summary, "Read src/main.rs");
        let outside = json!({"file_path": r"D:\other\notes.md"});
        assert_eq!(
            finished_step("Read", &outside, folder, "", false).summary,
            r"Read D:\other\notes.md"
        );
    }

    #[test]
    fn searches_count_what_they_found_and_failures_say_why() {
        let folder = Path::new(r"C:\work");
        let grep = json!({"pattern": "fn sum"});
        let step = finished_step("Grep", &grep, folder, "src/a.rs\nsrc/b.rs\n", false);
        assert_eq!(
            step.summary,
            "Searched for \u{201c}fn sum\u{201d} \u{00b7} 2 found"
        );
        let bash = json!({"command": "cargo test\necho done"});
        let (_, running, _) = describe("Bash", &bash, folder);
        assert_eq!(running, "Running cargo test");
        let failed = finished_step("Bash", &bash, folder, "error: no Cargo.toml\nmore", true);
        assert!(failed.error);
        assert_eq!(failed.summary, "Ran cargo test: error: no Cargo.toml");
        assert_eq!(failed.opened, None);
        // An edit LightLine made itself (Save and Allow) is done, not failed.
        let edit = json!({"file_path": "C:\\p\\src\\a.rs", "old_string": "a", "new_string": "b"});
        let output = super::super::claude_code_ask::MADE_HERE;
        assert!(!finished_step("Edit", &edit, folder, output, true).error);
        let output = super::super::claude_code_ask::READ_AGAIN;
        let step = finished_step("Edit", &edit, folder, output, true);
        assert!(!step.error);
        assert_eq!(
            step.summary,
            "Saved your edits to C:\\p\\src\\a.rs first: Claude Code reads it again"
        );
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
