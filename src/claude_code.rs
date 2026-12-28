//! Claude Code as the AI Assistant's engine: the `claude` program installed
//! on the PC, run in the background with no window.
//!
//! One program runs per conversation, in print mode with JSON lines both
//! ways (`--input-format stream-json --output-format stream-json`). Each
//! question is a line on its input; its answer comes back as events, and a
//! `result` event ends the turn. The program stays for the next question,
//! and `--resume` brings a conversation back after it ended.
//!
//! Permission questions come back the same way (`--permission-prompt-tool
//! stdio`): a `can_use_tool` request that LightLine answers on the input.
//!
//! Nothing here runs until the user picks Claude Code or asks something.

use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

/// The AI Assistant's endpoint setting when Claude Code is the provider.
pub const ENDPOINT: &str = "claude-code";

/// The names Claude Code takes for its models: always the latest of each.
pub const MODELS: [&str; 3] = ["sonnet", "opus", "haiku"];

/// The effort levels `--effort` takes, least first.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The permission modes offered, as `--permission-mode` names them.
/// `bypassPermissions` is offered only when a setting allows it.
pub const MODES: [&str; 5] = ["manual", "acceptEdits", "plan", "auto", "bypassPermissions"];

/// A model Claude Code offers this account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    /// What `--model` takes, e.g. "opus" or "default".
    pub value: String,
    /// e.g. "Opus 5.5".
    pub name: String,
    pub description: String,
}

/// A slash command Claude Code offers in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandInfo {
    /// Without the slash.
    pub name: String,
    pub description: String,
}

/// How to start the program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub model: String,
    /// None: Claude Code's own choice.
    pub effort: Option<String>,
    /// A `MODES` name; empty for Claude Code's default.
    pub mode: String,
    /// The conversation to continue.
    pub resume: Option<String>,
}

/// Where to get Claude Code when it isn't installed.
pub const INSTALL_PAGE: &str = "https://docs.anthropic.com/en/docs/claude-code/setup";

/// The most of the program's error output kept, for the message when it
/// stops unexpectedly.
const STDERR_TAIL: usize = 2048;

pub fn is_endpoint(endpoint: &str) -> bool {
    endpoint.trim().eq_ignore_ascii_case(ENDPOINT)
}

/// The `claude` program: on PATH, else where its installers put it.
pub fn find_program() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    if let Some(path) = crate::user_path::path() {
        let found = std::env::split_paths(&path)
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
            .find(|candidate| crate::workflow::is_program(candidate));
        if found.is_some() {
            return found;
        }
    }
    // A program started from Explorer, or the desktop, may not see a PATH
    // change made since sign-in, so the installers' own folders are looked at
    // too.
    let mut places = Vec::new();
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(home) = std::env::var_os(home) {
        let program = Path::new(&home).join(".local").join("bin");
        places.push(program.join(names[0]));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        places.push(PathBuf::from(appdata).join("npm").join("claude.cmd"));
    }
    places.into_iter().find(|candidate| candidate.is_file())
}

fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    crate::jobs::background(&mut command);
    command
}

/// What Check connection found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub program: PathBuf,
    /// e.g. "2.1.335".
    pub version: String,
    pub signed_in: bool,
}

/// Finds the program and asks it for its version and whether it's signed
/// in. Runs two short processes: call it on a worker thread.
pub fn check() -> Result<Status, String> {
    crate::user_path::complete();
    let program = find_program().ok_or_else(|| {
        "Claude Code isn't installed: no claude program was found on PATH.".to_string()
    })?;
    let output = crate::jobs::output(command(&program).arg("--version").stdin(Stdio::null()))
        .map_err(|error| format!("Couldn't run {}: {error}", program.display()))?;
    if !output.status.success() {
        return Err(format!(
            "claude --version failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let version = parse_version(&String::from_utf8_lossy(&output.stdout));
    let output = crate::jobs::output(
        command(&program)
            .args(["auth", "status"])
            .stdin(Stdio::null()),
    )
    .map_err(|error| format!("Couldn't run {}: {error}", program.display()))?;
    let signed_in = parse_signed_in(&String::from_utf8_lossy(&output.stdout));
    Ok(Status {
        program,
        version,
        signed_in,
    })
}

/// "2.1.335 (Claude Code)" → "2.1.335".
fn parse_version(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    line.split_whitespace().next().unwrap_or(line).to_string()
}

/// `claude auth status` prints JSON with `loggedIn`.
fn parse_signed_in(text: &str) -> bool {
    serde_json::from_str::<Value>(text.trim())
        .ok()
        .and_then(|value| value.get("loggedIn").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Something the program reported.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The session started or resumed: its id, for `--resume`. `billed`
    /// when it runs on an API key, so its cost is money spent; with a
    /// Claude subscription (`apiKeySource` "none") it isn't.
    Started {
        session_id: String,
        model: String,
        billed: bool,
    },
    /// How much of the subscription's limits is used, from 0 to 1: the
    /// current five-hour session and the week.
    Usage {
        session: Option<f64>,
        week: Option<f64>,
    },
    /// More of the answer's words.
    Text(String),
    /// A block of the answer ended: whatever text is held can go out.
    Pause,
    /// Claude called a tool.
    Tool {
        id: String,
        name: String,
        input: Value,
    },
    /// A tool's result.
    ToolDone {
        id: String,
        output: String,
        is_error: bool,
    },
    /// Claude wants to use a tool that needs the user's yes.
    Permission {
        request_id: String,
        tool: String,
        input: Value,
    },
    /// The models this account can use with Claude Code, from its answer
    /// to `initialize`: the names `--model` takes, best first.
    Models(Vec<ModelInfo>),
    /// The slash commands Claude Code offers here, from the same answer.
    Commands(Vec<CommandInfo>),
    /// `--resume` named a conversation Claude Code no longer has; the
    /// program ends without answering.
    ResumeLost,
    /// The turn ended: `error` when it failed. `cost_usd` adds up every
    /// turn since the program started.
    TurnEnded {
        error: Option<String>,
        cost_usd: Option<f64>,
    },
}

/// The events in one line of the program's output. Lines it doesn't know
/// give none.
pub fn parse_line(line: &str) -> Vec<Event> {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    match value.get("type").and_then(Value::as_str) {
        Some("system") if value.get("subtype").and_then(Value::as_str) == Some("init") => {
            let source = text(&value, "apiKeySource");
            vec![Event::Started {
                session_id: text(&value, "session_id"),
                model: text(&value, "model"),
                billed: !source.is_empty() && source != "none",
            }]
        }
        Some("rate_limit_event") => {
            let windows = &value["rate_limit_info"]["unifiedWindows"];
            let used = |window: &str| windows[window]["utilization"].as_f64();
            let (session, week) = (used("five_hour"), used("seven_day"));
            if session.is_none() && week.is_none() {
                Vec::new()
            } else {
                vec![Event::Usage { session, week }]
            }
        }
        Some("stream_event") => {
            let event = &value["event"];
            match event.get("type").and_then(Value::as_str) {
                Some("content_block_delta")
                    if event["delta"]["type"].as_str() == Some("text_delta") =>
                {
                    let words = text(&event["delta"], "text");
                    if words.is_empty() {
                        Vec::new()
                    } else {
                        vec![Event::Text(words)]
                    }
                }
                Some("content_block_stop") | Some("message_stop") => vec![Event::Pause],
                _ => Vec::new(),
            }
        }
        // The whole message, once it's done. Its words already came as
        // deltas; only its tool calls are taken from here, with their
        // input complete.
        Some("assistant") => blocks(&value)
            .filter(|block| block["type"].as_str() == Some("tool_use"))
            .map(|block| Event::Tool {
                id: text(block, "id"),
                name: text(block, "name"),
                input: block.get("input").cloned().unwrap_or(Value::Null),
            })
            .collect(),
        Some("user") => blocks(&value)
            .filter(|block| block["type"].as_str() == Some("tool_result"))
            .map(|block| Event::ToolDone {
                id: text(block, "tool_use_id"),
                output: result_text(&block["content"]),
                is_error: block["is_error"].as_bool().unwrap_or(false),
            })
            .collect(),
        Some("control_request") if value["request"]["subtype"].as_str() == Some("can_use_tool") => {
            vec![Event::Permission {
                request_id: text(&value, "request_id"),
                tool: text(&value["request"], "tool_name"),
                input: value["request"]
                    .get("input")
                    .cloned()
                    .unwrap_or(Value::Null),
            }]
        }
        Some("control_response") => {
            let answer = &value["response"]["response"];
            let mut events = Vec::new();
            if let Some(models) = answer["models"].as_array() {
                let models = models
                    .iter()
                    .filter(|model| model["value"].as_str().is_some_and(|v| !v.is_empty()))
                    .map(|model| ModelInfo {
                        value: text(model, "value"),
                        name: text(model, "displayName"),
                        description: text(model, "description"),
                    })
                    .collect();
                events.push(Event::Models(models));
            }
            if let Some(commands) = answer["commands"].as_array() {
                let commands = commands
                    .iter()
                    .filter(|command| command["name"].as_str().is_some_and(|n| !n.is_empty()))
                    .map(|command| CommandInfo {
                        name: text(command, "name"),
                        description: text(command, "description"),
                    })
                    .collect();
                events.push(Event::Commands(commands));
            }
            events
        }
        Some("result")
            if value["startup_failure_reason"].as_str() == Some("resume_target_not_found") =>
        {
            vec![Event::ResumeLost]
        }
        Some("result") => {
            let failed = value["is_error"].as_bool().unwrap_or(false)
                || value["subtype"].as_str().is_some_and(|s| s != "success");
            let error = failed.then(|| {
                let said = text(&value, "result");
                if !said.trim().is_empty() {
                    said
                } else {
                    match value["subtype"].as_str() {
                        Some("error_max_turns") => "Claude Code reached its turn limit.".into(),
                        Some("error_during_execution") => "Claude Code stopped.".into(),
                        Some(other) => format!("Claude Code ended with {other}."),
                        None => "Claude Code ended with an error.".into(),
                    }
                }
            });
            vec![Event::TurnEnded {
                error,
                cost_usd: value["total_cost_usd"].as_f64(),
            }]
        }
        _ => Vec::new(),
    }
}

fn blocks(value: &Value) -> impl Iterator<Item = &Value> {
    value["message"]["content"]
        .as_array()
        .map(|blocks| blocks.iter())
        .into_iter()
        .flatten()
}

/// A tool result's content: text, or a list of blocks with text in them.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A question, as a line for the program's input.
/// The models this account can use with Claude Code: starts the program
/// for a moment and reads them from its answer to `initialize`. Asks no
/// question, so it uses none of the account's usage. Call it on a worker.
pub fn list_models(program: &Path) -> Result<Vec<ModelInfo>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let _session = Session::start(
        program,
        &std::env::temp_dir(),
        &Options {
            model: MODELS[0].into(),
            ..Options::default()
        },
        move |event| {
            if let Event::Models(models) = event {
                let _ = tx.send(models);
            }
        },
        |_| {},
    )
    .map_err(|error| format!("Couldn't start Claude Code: {error}"))?;
    match rx.recv_timeout(std::time::Duration::from_secs(30)) {
        Ok(models) if !models.is_empty() => Ok(models),
        _ => Err("Claude Code didn't list its models.".into()),
    }
}

pub fn user_line(text: &str) -> String {
    json!({
        "type": "user",
        "message": { "role": "user", "content": text },
        "parent_tool_use_id": null,
        "session_id": "",
    })
    .to_string()
}

/// The answer to a `Permission` event. Allowing sends the tool's input back
/// unchanged; denying tells Claude `message`.
pub fn permission_line(request_id: &str, allow: bool, input: &Value, message: &str) -> String {
    let response = if allow {
        json!({ "behavior": "allow", "updatedInput": input })
    } else {
        json!({ "behavior": "deny", "message": message })
    };
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": response },
    })
    .to_string()
}

fn control_line(request_id: &str, subtype: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": subtype },
    })
    .to_string()
}

/// The tools that change a file, and the input key naming it.
pub fn changed_file(tool: &str, input: &Value) -> Option<PathBuf> {
    let key = match tool {
        "Edit" | "MultiEdit" | "Write" => "file_path",
        "NotebookEdit" => "notebook_path",
        _ => return None,
    };
    input
        .get(key)
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// The file's text after an Edit, MultiEdit or Write would run on
/// `current` (None: the file doesn't exist yet). Line endings are compared
/// as LF. Err says why the change doesn't fit, as Claude Code would.
pub fn proposed_text(tool: &str, input: &Value, current: Option<&str>) -> Result<String, String> {
    let lf = |text: &str| text.replace("\r\n", "\n");
    let field = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(lf);
    match tool {
        "Write" => field(input, "content").ok_or_else(|| "no content".to_string()),
        "Edit" | "MultiEdit" => {
            let mut text = lf(current.ok_or_else(|| "the file doesn't exist".to_string())?);
            let edits: Vec<&Value> = if tool == "Edit" {
                vec![input]
            } else {
                input
                    .get("edits")
                    .and_then(Value::as_array)
                    .map(|edits| edits.iter().collect())
                    .unwrap_or_default()
            };
            if edits.is_empty() {
                return Err("no edits".into());
            }
            for edit in edits {
                let old = field(edit, "old_string").unwrap_or_default();
                let new = field(edit, "new_string").unwrap_or_default();
                let all = edit.get("replace_all").and_then(Value::as_bool) == Some(true);
                if old.is_empty() {
                    if text.is_empty() {
                        text = new;
                        continue;
                    }
                    return Err("the text to replace is empty".into());
                }
                match text.matches(old.as_str()).count() {
                    0 => return Err("the text to replace isn't in the file".into()),
                    1 => text = text.replacen(old.as_str(), &new, 1),
                    _ if all => text = text.replace(old.as_str(), &new),
                    _ => return Err("the text to replace is in the file more than once".into()),
                }
            }
            Ok(text)
        }
        _ => Err(format!("{tool} doesn't change text")),
    }
}

/// The arguments the program runs with.
fn arguments(options: &Options) -> Vec<String> {
    let model = options.model.as_str();
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    // "default" follows Claude Code's own choice.
    if !model.is_empty() && model != "default" {
        args.push("--model".into());
        args.push(model.into());
    }
    if let Some(effort) = options.effort.as_deref().filter(|e| EFFORTS.contains(e)) {
        args.push("--effort".into());
        args.push(effort.into());
    }
    if MODES.contains(&options.mode.as_str()) {
        args.push("--permission-mode".into());
        args.push(options.mode.clone());
    }
    if let Some(session) = options.resume.as_deref().filter(|s| !s.is_empty()) {
        args.push("--resume".into());
        args.push(session.into());
    }
    args
}

/// A running `claude`: one conversation. Dropping it ends the program and
/// anything it started.
pub struct Session {
    input: Arc<Mutex<ChildStdin>>,
    tree: crate::jobs::ProcessTree,
    child: Child,
    next_request: u64,
}

impl Session {
    /// Starts the program in `folder`. `on_event` runs on a reader thread
    /// for every event; `on_exit` runs there once when the program ends,
    /// with its error output when it ended on its own with one.
    pub fn start(
        program: &Path,
        folder: &Path,
        options: &Options,
        mut on_event: impl FnMut(Event) + Send + 'static,
        on_exit: impl FnOnce(Option<String>) + Send + 'static,
    ) -> io::Result<Session> {
        let mut child = command(program)
            .args(arguments(options))
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let tree = crate::jobs::ProcessTree::new(&child);
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no output"))?;
        let mut stderr = child
            .stderr
            .take()
            .ok_or_else(|| io::Error::other("no output"))?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no input"))?;

        let errors = Arc::new(Mutex::new(String::new()));
        let kept = Arc::clone(&errors);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 1024];
            while let Ok(read) = stderr.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                let mut tail = kept.lock().unwrap_or_else(|e| e.into_inner());
                tail.push_str(&String::from_utf8_lossy(&chunk[..read]));
                if tail.len() > STDERR_TAIL {
                    let mut cut = tail.len() - STDERR_TAIL;
                    while !tail.is_char_boundary(cut) {
                        cut += 1;
                    }
                    tail.drain(..cut);
                }
            }
        });
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        for event in parse_line(line.trim_end()) {
                            on_event(event);
                        }
                    }
                }
            }
            // Give the error reader a moment to take the last of it.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let tail = errors
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .trim()
                .to_string();
            on_exit((!tail.is_empty()).then_some(tail));
        });

        let mut session = Session {
            input: Arc::new(Mutex::new(input)),
            tree,
            child,
            next_request: 0,
        };
        let initialize = session.request_line("initialize");
        session.write(&initialize)?;
        Ok(session)
    }

    fn request_line(&mut self, subtype: &str) -> String {
        self.next_request += 1;
        control_line(&format!("lightline-{}", self.next_request), subtype)
    }

    fn write(&self, line: &str) -> io::Result<()> {
        let mut input = self.input.lock().unwrap_or_else(|e| e.into_inner());
        input.write_all(line.as_bytes())?;
        input.write_all(b"\n")?;
        input.flush()
    }

    /// Sends a question.
    pub fn ask(&self, text: &str) -> io::Result<()> {
        self.write(&user_line(text))
    }

    /// Answers a `Permission` event.
    pub fn answer(
        &self,
        request_id: &str,
        allow: bool,
        input: &Value,
        message: &str,
    ) -> io::Result<()> {
        self.write(&permission_line(request_id, allow, input, message))
    }

    /// Stops the turn in progress. The program stays for the next question.
    /// Changes the permission mode for the rest of the conversation.
    pub fn set_mode(&mut self, mode: &str) -> io::Result<()> {
        self.next_request += 1;
        let line = json!({
            "type": "control_request",
            "request_id": format!("lightline-{}", self.next_request),
            "request": { "subtype": "set_permission_mode", "mode": mode },
        })
        .to_string();
        self.write(&line)
    }

    pub fn interrupt(&mut self) -> io::Result<()> {
        let line = self.request_line("interrupt");
        self.write(&line)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.tree.kill();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines as Claude Code 2.1 writes them, cut to the fields read.
    const INIT: &str = r#"{"type":"system","subtype":"init","cwd":"C:\\work","session_id":"8063-96e1","tools":["Bash","Read"],"model":"claude-haiku-5-5","permissionMode":"default"}"#;
    const DELTA: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"main.rs"}},"session_id":"8063-96e1"}"#;
    const THINKING: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":50}}}"#;
    const STOP: &str = r#"{"type":"stream_event","event":{"type":"content_block_stop","index":1}}"#;
    const TOOL: &str = r#"{"type":"assistant","message":{"model":"claude-haiku-5-5","role":"assistant","content":[{"type":"thinking","thinking":"","signature":"x"},{"type":"tool_use","id":"toolu_01","name":"Bash","input":{"command":"echo hello","description":"Print hello"}}]}}"#;
    const ANSWER: &str = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Done."}]}}"#;
    const RESULT_TEXT: &str = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_01","type":"tool_result","content":"hello","is_error":false}]}}"#;
    const RESULT_BLOCKS: &str = r#"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_02","type":"tool_result","content":[{"type":"text","text":"line one"},{"type":"text","text":"line two"}],"is_error":true}]}}"#;
    const ASK: &str = r#"{"type":"control_request","request_id":"d875","request":{"subtype":"can_use_tool","tool_name":"Edit","display_name":"Edit","input":{"file_path":"C:\\work\\main.rs","old_string":"a","new_string":"b","replace_all":false},"tool_use_id":"toolu_03"}}"#;
    const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"Done.","session_id":"8063-96e1","total_cost_usd":0.0051,"num_turns":4}"#;
    const FAILED: &str = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"session_id":"8063-96e1"}"#;

    #[test]
    fn the_start_gives_the_session_to_resume() {
        assert_eq!(
            parse_line(INIT),
            vec![Event::Started {
                session_id: "8063-96e1".into(),
                model: "claude-haiku-5-5".into(),
                billed: false,
            }]
        );
    }

    #[test]
    fn an_api_key_makes_the_cost_money_spent() {
        let with_key = INIT.replace(
            r#""permissionMode""#,
            r#""apiKeySource":"ANTHROPIC_API_KEY","permissionMode""#,
        );
        let subscription = INIT.replace(
            r#""permissionMode""#,
            r#""apiKeySource":"none","permissionMode""#,
        );
        let billed =
            |line: &str| matches!(parse_line(line)[..], [Event::Started { billed, .. }] if billed);
        assert!(billed(&with_key));
        assert!(!billed(&subscription));
    }

    #[test]
    fn usage_comes_from_the_rate_limit_event() {
        let line = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0.67,"status":"allowed"},"seven_day":{"utilization":0.55,"status":"allowed"}}}}"#;
        assert_eq!(
            parse_line(line),
            vec![Event::Usage {
                session: Some(0.67),
                week: Some(0.55)
            }]
        );
        let none = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"}}"#;
        assert!(parse_line(none).is_empty());
    }

    #[test]
    fn words_come_from_deltas_and_whole_messages_add_none() {
        assert_eq!(parse_line(DELTA), vec![Event::Text("main.rs".into())]);
        assert!(parse_line(THINKING).is_empty());
        assert!(parse_line(ANSWER).is_empty());
        assert_eq!(parse_line(STOP), vec![Event::Pause]);
    }

    #[test]
    fn tool_calls_and_their_results_pair_by_id() {
        assert_eq!(
            parse_line(TOOL),
            vec![Event::Tool {
                id: "toolu_01".into(),
                name: "Bash".into(),
                input: json!({"command": "echo hello", "description": "Print hello"}),
            }]
        );
        assert_eq!(
            parse_line(RESULT_TEXT),
            vec![Event::ToolDone {
                id: "toolu_01".into(),
                output: "hello".into(),
                is_error: false
            }]
        );
        assert_eq!(
            parse_line(RESULT_BLOCKS),
            vec![Event::ToolDone {
                id: "toolu_02".into(),
                output: "line one\nline two".into(),
                is_error: true
            }]
        );
    }

    #[test]
    fn a_permission_request_carries_what_to_answer() {
        let events = parse_line(ASK);
        let [
            Event::Permission {
                request_id,
                tool,
                input,
            },
        ] = events.as_slice()
        else {
            panic!("not a permission request");
        };
        assert_eq!((request_id.as_str(), tool.as_str()), ("d875", "Edit"));
        assert_eq!(input["new_string"], "b");
        let reply: Value =
            serde_json::from_str(&permission_line(request_id, false, input, "No.")).unwrap();
        assert_eq!(reply["response"]["request_id"], "d875");
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        assert_eq!(reply["response"]["response"]["message"], "No.");
        let reply: Value =
            serde_json::from_str(&permission_line(request_id, true, input, "")).unwrap();
        assert_eq!(
            reply["response"]["response"]["updatedInput"]["new_string"],
            "b"
        );
    }

    #[test]
    fn a_lost_conversation_is_told_apart_from_a_failed_turn() {
        // What Claude Code 2.1 prints for `--resume` with an unknown id.
        let lost = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"session_id":"1111","total_cost_usd":0,"errors":["No conversation found with session ID: 1111"],"startup_failure_reason":"resume_target_not_found"}"#;
        assert_eq!(parse_line(lost), vec![Event::ResumeLost]);
    }

    #[test]
    fn a_turn_ends_with_its_cost_or_its_error() {
        assert_eq!(
            parse_line(DONE),
            vec![Event::TurnEnded {
                error: None,
                cost_usd: Some(0.0051)
            }]
        );
        assert_eq!(
            parse_line(FAILED),
            vec![Event::TurnEnded {
                error: Some("Claude Code stopped.".into()),
                cost_usd: None
            }]
        );
    }

    #[test]
    fn the_answer_to_initialize_lists_the_models_and_commands() {
        let line = r#"{"type":"control_response","response":{"subtype":"success","request_id":"lightline-1","response":{"commands":[],"models":[{"value":"default","displayName":"Default (recommended)"},{"value":"opus","displayName":"Opus 5.5"},{"value":"fable","displayName":"Fable 5.2"},{"value":"claude-opus-4-8","displayName":"Opus 4.8"}]}}}"#;
        assert_eq!(
            parse_line(line),
            vec![
                Event::Models(vec![
                    ModelInfo {
                        value: "default".into(),
                        name: "Default (recommended)".into(),
                        description: String::new()
                    },
                    ModelInfo {
                        value: "opus".into(),
                        name: "Opus 5.5".into(),
                        description: String::new()
                    },
                    ModelInfo {
                        value: "fable".into(),
                        name: "Fable 5.2".into(),
                        description: String::new()
                    },
                    ModelInfo {
                        value: "claude-opus-4-8".into(),
                        name: "Opus 4.8".into(),
                        description: String::new()
                    },
                ]),
                Event::Commands(Vec::new()),
            ]
        );
        let commands = r#"{"type":"control_response","response":{"response":{"commands":[{"name":"review","description":"Review changes"},{"name":""}]}}}"#;
        assert_eq!(
            parse_line(commands),
            vec![Event::Commands(vec![CommandInfo {
                name: "review".into(),
                description: "Review changes".into()
            }])]
        );
        let other = r#"{"type":"control_response","response":{"subtype":"success","request_id":"lightline-2","response":{}}}"#;
        assert!(parse_line(other).is_empty());
    }

    #[test]
    fn unknown_and_broken_lines_are_ignored() {
        assert!(parse_line("not json").is_empty());
        assert!(parse_line(r#"{"type":"rate_limit_event"}"#).is_empty());
        assert!(parse_line(r#"{"type":"system","subtype":"status"}"#).is_empty());
    }

    #[test]
    fn a_question_is_one_line_of_json() {
        let line = user_line("Why?\n\n```rust\nfn f() {}\n```");
        assert!(!line.contains('\n'));
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["type"], "user");
        assert_eq!(
            value["message"]["content"],
            "Why?\n\n```rust\nfn f() {}\n```"
        );
    }

    #[test]
    fn resume_is_added_only_with_a_session() {
        let options = |model: &str, resume: Option<&str>| Options {
            model: model.into(),
            resume: resume.map(str::to_string),
            ..Options::default()
        };
        let fresh = arguments(&options("sonnet", None));
        assert!(!fresh.contains(&"--resume".to_string()));
        assert!(fresh.windows(2).any(|w| w == ["--model", "sonnet"]));
        assert!(
            fresh
                .windows(2)
                .any(|w| w == ["--permission-prompt-tool", "stdio"])
        );
        let resumed = arguments(&options("opus", Some("8063-96e1")));
        assert!(resumed.windows(2).any(|w| w == ["--resume", "8063-96e1"]));
        assert!(!arguments(&options("opus", Some(""))).contains(&"--resume".to_string()));
        let set = arguments(&Options {
            model: "opus".into(),
            effort: Some("xhigh".into()),
            mode: "plan".into(),
            resume: None,
        });
        assert!(set.windows(2).any(|w| w == ["--effort", "xhigh"]));
        assert!(set.windows(2).any(|w| w == ["--permission-mode", "plan"]));
        let unknown = arguments(&Options {
            model: "opus".into(),
            effort: Some("huge".into()),
            mode: "everything".into(),
            resume: None,
        });
        assert!(!unknown.contains(&"--effort".to_string()));
        assert!(!unknown.contains(&"--permission-mode".to_string()));
    }

    #[test]
    fn version_and_sign_in_are_read_from_their_output() {
        assert_eq!(parse_version("2.1.335 (Claude Code)\n"), "2.1.335");
        assert!(parse_signed_in(
            "{\n  \"loggedIn\": true,\n  \"authMethod\": \"claude.ai\"\n}"
        ));
        assert!(!parse_signed_in("{\"loggedIn\": false}"));
        assert!(!parse_signed_in("Not logged in"));
    }

    #[test]
    fn the_endpoint_names_claude_code() {
        assert!(is_endpoint("claude-code"));
        assert!(is_endpoint(" Claude-Code "));
        assert!(!is_endpoint("https://api.anthropic.com"));
    }

    #[test]
    fn proposed_text_follows_edit_multiedit_and_write() {
        let edit = json!({"file_path": "C:/a.js", "old_string": "a - b", "new_string": "a + b"});
        assert_eq!(
            proposed_text("Edit", &edit, Some("x\r\nreturn a - b;\r\n")).unwrap(),
            "x\nreturn a + b;\n"
        );
        let twice = Some("a - b; a - b");
        assert!(proposed_text("Edit", &edit, twice).is_err());
        let all = json!({"old_string": "a - b", "new_string": "c", "replace_all": true});
        assert_eq!(proposed_text("Edit", &all, twice).unwrap(), "c; c");
        assert!(proposed_text("Edit", &edit, Some("nothing")).is_err());
        assert!(proposed_text("Edit", &edit, None).is_err());
        let multi = json!({"edits": [
            {"old_string": "one", "new_string": "1"},
            {"old_string": "two", "new_string": "2"}
        ]});
        assert_eq!(
            proposed_text("MultiEdit", &multi, Some("one two")).unwrap(),
            "1 2"
        );
        let write = json!({"file_path": "C:/n.md", "content": "new\r\n"});
        assert_eq!(proposed_text("Write", &write, None).unwrap(), "new\n");
        assert!(proposed_text("Bash", &json!({}), None).is_err());
    }

    #[test]
    fn changed_file_names_the_file_a_tool_writes() {
        let input = json!({"file_path": "C:/a.js", "notebook_path": "C:/b.ipynb"});
        assert_eq!(changed_file("Edit", &input), Some(PathBuf::from("C:/a.js")));
        assert_eq!(
            changed_file("Write", &input),
            Some(PathBuf::from("C:/a.js"))
        );
        assert_eq!(
            changed_file("NotebookEdit", &input),
            Some(PathBuf::from("C:/b.ipynb"))
        );
        assert_eq!(changed_file("Read", &input), None);
        assert_eq!(changed_file("Edit", &json!({})), None);
    }
}
