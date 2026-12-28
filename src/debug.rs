//! A small Debug Adapter Protocol (DAP) client for lldb-dap (native programs;
//! on Linux and macOS also gdb and CodeLLDB) and debugpy (Python), following the same background-thread/channel/wake
//! shape as [`crate::lsp`]: one worker thread owns the adapter process and the
//! request/response bookkeeping, and only ever hands the UI thread flattened
//! [`Event`]s.

use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, Command as ProcessCommand, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Which debug adapter runs a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// `lldb-dap` from PATH, launching a native executable. On Linux and
    /// macOS, whichever of `Native` the PC has.
    Lldb,
    /// `<interpreter> -m debugpy.adapter`, launching a Python script with the
    /// same interpreter.
    Debugpy { interpreter: PathBuf },
}

impl Adapter {
    fn id(&self) -> &'static str {
        match self {
            Adapter::Lldb => "lldb-dap",
            Adapter::Debugpy { .. } => "debugpy",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LaunchRequest {
    pub adapter: Adapter,
    /// The executable (LLDB) or script (debugpy) to debug.
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Per-file breakpoint line numbers, zero-based, sent before the program runs.
    pub breakpoints: Vec<(PathBuf, Vec<u32>)>,
}

pub enum Command {
    Continue,
    Next,
    StepIn,
    StepOut,
    Pause,
    Disconnect,
    /// Fetch the children of a struct/collection variable on demand, keyed by
    /// its `variablesReference` (0 means "no children" and is never sent).
    Variables(i64),
    /// Evaluates `expression` as typed in the Debug Console, in stack frame
    /// `frame` when paused; answered with `Event::Evaluated`.
    Evaluate {
        expression: String,
        frame: Option<i64>,
    },
}

#[derive(Clone, Debug)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    pub line: u32,
}

#[derive(Clone, Debug)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Non-zero when this variable has children (struct fields, array
    /// elements, ...) that can be fetched with `Command::Variables`.
    pub variables_reference: i64,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub name: String,
    pub variables: Vec<Variable>,
}

pub enum Event {
    /// The adapter finished configuration; the program is now running.
    Running,
    Stopped {
        thread_id: i64,
        reason: String,
        frames: Vec<StackFrame>,
        scopes: Vec<Scope>,
    },
    Continued,
    Output {
        /// The DAP category: "stdout", "stderr", "console", "important"...
        category: String,
        text: String,
    },
    /// debugpy asks for the program to be started in a terminal, so its
    /// stdin and stdout belong to the user (`input()` works). The adapter has
    /// already been told the request succeeded; the program connects back to
    /// it once it runs.
    RunInTerminal {
        args: Vec<String>,
        cwd: Option<PathBuf>,
        /// Variables to set (`Some`) or remove (`None`) before running.
        env: Vec<(String, Option<String>)>,
    },
    /// Children of a variable requested via `Command::Variables`.
    Variables {
        reference: i64,
        variables: Vec<Variable>,
    },
    /// The value of a `Command::Evaluate` expression, or why there's none.
    Evaluated {
        result: Result<String, String>,
    },
    Terminated,
    Failed {
        message: String,
    },
}

pub struct DebugClient {
    sender: Sender<Input>,
    worker: Option<thread::JoinHandle<()>>,
}

// What the adapter's worker thread waits for: a command from the editor, or
// word from the reader thread that the adapter sent a message. One queue for
// both lets the worker sleep until there is work; it used to wake every
// 30 ms to check two queues, all the time a debug session was running.
enum Input {
    Command(Command),
    AdapterMessage,
}

impl DebugClient {
    pub fn start(
        request: LaunchRequest,
        events: Sender<Event>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let (sender, commands) = mpsc::channel();
        let arrivals = sender.clone();
        let worker = thread::spawn(move || run_adapter(request, commands, arrivals, events, wake));
        Self {
            sender,
            worker: Some(worker),
        }
    }

    pub fn send(&self, command: Command) -> bool {
        self.sender.send(Input::Command(command)).is_ok()
    }
}

impl Drop for DebugClient {
    fn drop(&mut self) {
        let _ = self.sender.send(Input::Command(Command::Disconnect));
        // Do not leave a previous adapter posting stale Terminated/Failed
        // events into a newly restarted session's channel.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// A debugger for native programs, and what it needs to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Native {
    LldbDap,
    #[cfg(not(windows))]
    Gdb,
    #[cfg(not(windows))]
    CodeLldb,
}

/// What they are called in the panel.
pub const NATIVE_NAME: &str = if cfg!(windows) { "LLDB" } else { "LLDB or GDB" };

/// Finds `lldb-dap` (or `lldb-dap.exe`) on PATH.
#[cfg(windows)]
fn find_native() -> Option<(Native, ProcessCommand)> {
    std::env::split_paths(&crate::user_path::path()?)
        .flat_map(|dir| ["lldb-dap.exe", "lldb-dap"].map(|name| dir.join(name)))
        .find(|candidate| crate::workflow::is_program(candidate))
        .map(|adapter| (Native::LldbDap, ProcessCommand::new(adapter)))
}

/// The debugger this PC has: lldb-dap, gdb, or the CodeLLDB that LightLine
/// downloaded.
#[cfg(not(windows))]
fn find_native() -> Option<(Native, ProcessCommand)> {
    if let Some(adapter) = find_lldb_dap() {
        return Some((Native::LldbDap, ProcessCommand::new(adapter)));
    }
    if let Some(command) = find_gdb() {
        return Some((Native::Gdb, command));
    }
    let adapter = crate::debug_tools::codelldb()?.installed()?;
    Some((Native::CodeLldb, ProcessCommand::new(adapter)))
}

#[cfg(not(windows))]
fn find_lldb_dap() -> Option<PathBuf> {
    // Debian and Ubuntu put LLVM's version in the name.
    let named = ["lldb-dap".to_string()]
        .into_iter()
        .chain((18..=30).rev().map(|version| format!("lldb-dap-{version}")))
        .find_map(|name| crate::workflow::resolve_command(&name));
    // Apple's tools and Homebrew's LLVM aren't on PATH.
    let elsewhere = [
        "/Library/Developer/CommandLineTools/usr/bin/lldb-dap",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/lldb-dap",
        "/opt/homebrew/opt/llvm/bin/lldb-dap",
        "/usr/local/opt/llvm/bin/lldb-dap",
    ];
    named.or_else(|| {
        elsewhere
            .map(PathBuf::from)
            .into_iter()
            .find(|path| crate::workflow::is_program(path))
    })
}

/// gdb, if it is one that speaks DAP: 14 and later.
#[cfg(not(windows))]
fn find_gdb() -> Option<ProcessCommand> {
    let gdb = crate::workflow::resolve_command("gdb")?;
    let mut version = ProcessCommand::new(&gdb);
    version.arg("--version").stdin(Stdio::null());
    crate::jobs::background(&mut version);
    let said = crate::jobs::output(&mut version).ok()?.stdout;
    if gdb_version(&String::from_utf8_lossy(&said))? < 14 {
        return None;
    }
    // Rust's own way to start it shows Rust's types as Rust does.
    let mut command =
        ProcessCommand::new(crate::workflow::resolve_command("rust-gdb").unwrap_or(gdb));
    command.args(["-q", "--interpreter=dap"]);
    Some(command)
}

/// The 15 of "GNU gdb (Ubuntu 15.1-1ubuntu1) 15.1".
#[cfg(not(windows))]
fn gdb_version(said: &str) -> Option<u32> {
    let version = said.lines().next()?.split_whitespace().last()?;
    version.split('.').next()?.parse().ok()
}

#[cfg(windows)]
const NO_NATIVE: &str = "lldb-dap was not found on PATH. Install LLVM from https://github.com/llvm/llvm-project/releases (it includes lldb-dap), add its bin folder to PATH, then restart LightLine.";
#[cfg(not(windows))]
const NO_NATIVE: &str = "This PC has no debugger LightLine can use for Rust: lldb-dap, or gdb 14 or later. Run Debug: Download CodeLLDB from the Command Palette, then press F5 again.";

/// Whether `message` says that a download would help (`download_codelldb`).
pub fn asks_for_codelldb(message: &str) -> bool {
    message.contains("Download CodeLLDB")
}

/// Whether LightLine can get CodeLLDB for this PC.
pub fn codelldb_offered() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        crate::debug_tools::codelldb().is_some()
    }
}

/// Downloads CodeLLDB (about 55 MB). Runs on a worker.
pub fn download_codelldb() -> Result<(), String> {
    #[cfg(windows)]
    {
        Err("LightLine doesn't download it on Windows".into())
    }
    #[cfg(not(windows))]
    {
        let codelldb = crate::debug_tools::codelldb().ok_or("there is none for this PC")?;
        codelldb.download().map(|_| ())
    }
}

/// Whether LightLine downloads debugpy itself rather than have pip install it.
pub const DOWNLOADS_DEBUGPY: bool = cfg!(not(windows));

/// Downloads debugpy (5 MB), for every Python on this PC. Runs on a worker.
pub fn download_debugpy() -> Result<(), String> {
    #[cfg(windows)]
    {
        Err("pip installs it on Windows".into())
    }
    #[cfg(not(windows))]
    {
        crate::debug_tools::debugpy().download().map(|_| ())
    }
}

/// What starts debugpy's adapter with `interpreter`: its own debugpy, or on
/// Linux and macOS the downloaded one.
fn debugpy_adapter(interpreter: &std::path::Path) -> Option<ProcessCommand> {
    let mut command = ProcessCommand::new(interpreter);
    if debugpy_available(interpreter) {
        command.args(["-m", "debugpy.adapter"]);
        return Some(command);
    }
    #[cfg(not(windows))]
    if let Some(main) = crate::debug_tools::debugpy().installed() {
        // Its folder: debugpy finds the rest of itself from there.
        command.arg(main.parent()?);
        return Some(command);
    }
    None
}

/// How the message starts when the interpreter has no debugpy; the Debug panel
/// offers to install it then.
pub const DEBUGPY_MISSING: &str = "debugpy isn't installed";

/// True when `interpreter` can import debugpy, i.e. `-m debugpy.adapter`
/// will start instead of exiting with "No module named debugpy".
pub fn debugpy_available(interpreter: &std::path::Path) -> bool {
    let mut command = ProcessCommand::new(interpreter);
    command
        .args(["-c", "import debugpy"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::jobs::background(&mut command);
    command.status().is_ok_and(|status| status.success())
}

fn emit(event: Event, events: &Sender<Event>, wake: &Arc<dyn Fn() + Send + Sync>) {
    if events.send(event).is_ok() {
        wake();
    }
}

// Tracks which in-flight request a DAP response (matched by request_seq)
// belongs to, since responses carry no payload type of their own.
enum PendingKind {
    Initialize,
    Launch,
    Threads,
    StackTrace,
    Scopes,
    Variables {
        scope_name: String,
    },
    /// A user-initiated expand-on-click fetch, not part of the stop flow;
    /// answered directly with `Event::Variables` instead of feeding `StopFlow`.
    VariablesOnDemand {
        reference: i64,
    },
    Evaluate,
    Other,
}

// State threaded through the threads -> stackTrace -> scopes -> variables
// chain that a single `stopped` event kicks off, so the UI gets one
// consolidated `Event::Stopped` instead of driving the round trips itself.
#[derive(Default)]
struct StopFlow {
    thread_id: i64,
    reason: String,
    frames: Vec<StackFrame>,
    scopes: Vec<Scope>,
    pending_scopes: VecDeque<(String, i64)>,
}

fn send_request(
    stdin: &mut ChildStdin,
    seq: &mut u64,
    pending: &mut HashMap<u64, PendingKind>,
    command: &str,
    arguments: Value,
    kind: PendingKind,
) -> io::Result<()> {
    *seq += 1;
    pending.insert(*seq, kind);
    let mut message = json!({"seq": *seq, "type": "request", "command": command});
    if !arguments.is_null() {
        message["arguments"] = arguments;
    }
    write_packet(stdin, &message)
}

// Answers a request the adapter sent to us (a DAP "reverse request").
fn send_response(
    stdin: &mut ChildStdin,
    seq: &mut u64,
    request: &Value,
    success: bool,
    message: Option<&str>,
) -> io::Result<()> {
    *seq += 1;
    let mut response = json!({
        "seq": *seq,
        "type": "response",
        "request_seq": request.get("seq").and_then(Value::as_u64).unwrap_or(0),
        "command": request.get("command").and_then(Value::as_str).unwrap_or(""),
        "success": success,
        "body": {},
    });
    if let Some(message) = message {
        response["message"] = json!(message);
    }
    write_packet(stdin, &response)
}

// Sends a request for the current thread without tracking its response;
// used for the stepping controls, whose acks carry nothing the UI needs
// (the next `stopped`/`continued` event carries the real state change).
fn send_thread_command(
    stdin: &mut ChildStdin,
    seq: &mut u64,
    pending: &mut HashMap<u64, PendingKind>,
    command: &str,
    thread_id: i64,
) -> io::Result<()> {
    send_request(
        stdin,
        seq,
        pending,
        command,
        json!({"threadId": thread_id}),
        PendingKind::Other,
    )
}

// Pops the next scope awaiting a `variables` request and sends it; returns
// false once every scope has its variables, meaning the stop is fully
// resolved and ready to report to the UI.
fn request_next_scope(
    stdin: &mut ChildStdin,
    seq: &mut u64,
    pending: &mut HashMap<u64, PendingKind>,
    flow: &mut StopFlow,
) -> io::Result<bool> {
    let Some((name, reference)) = flow.pending_scopes.pop_front() else {
        return Ok(false);
    };
    send_request(
        stdin,
        seq,
        pending,
        "variables",
        json!({"variablesReference": reference}),
        PendingKind::Variables { scope_name: name },
    )?;
    Ok(true)
}

fn finish_stop(flow: StopFlow, events: &Sender<Event>, wake: &Arc<dyn Fn() + Send + Sync>) {
    emit(
        Event::Stopped {
            thread_id: flow.thread_id,
            reason: flow.reason,
            frames: flow.frames,
            scopes: flow.scopes,
        },
        events,
        wake,
    );
}

fn run_adapter(
    request: LaunchRequest,
    commands: Receiver<Input>,
    // Tells the worker, waiting on `commands`, that an adapter message arrived.
    arrivals: Sender<Input>,
    events: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    crate::user_path::complete();
    let adapter_name = request.adapter.id();
    let mut native = Native::LldbDap;
    let mut process = match &request.adapter {
        Adapter::Lldb => {
            let Some((found, command)) = find_native() else {
                emit(
                    Event::Failed {
                        message: NO_NATIVE.into(),
                    },
                    &events,
                    &wake,
                );
                return;
            };
            native = found;
            command
        }
        Adapter::Debugpy { interpreter } => {
            let Some(command) = debugpy_adapter(interpreter) else {
                emit(
                    Event::Failed {
                        message: format!(
                            "{DEBUGPY_MISSING} for {}. Run Python: Install debugpy from the Command Palette, then press F5 again.",
                            interpreter.display()
                        ),
                    },
                    &events,
                    &wake,
                );
                return;
            };
            command
        }
    };
    process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::jobs::background(&mut process);
    let (mut child, _adopted) = match process.spawn() {
        Ok(child) => {
            // The program being debugged is started by the adapter later on,
            // so it ends with LightLine too.
            let adopted = crate::jobs::adopt(&child);
            (child, adopted)
        }
        Err(error) => {
            emit(
                Event::Failed {
                    message: format!("Could not start {adapter_name}: {error}"),
                },
                &events,
                &wake,
            );
            return;
        }
    };
    // The adapter's last stderr line explains an early exit (a broken
    // debugpy install, a bad interpreter) better than "closed its output".
    let last_stderr = Arc::new(Mutex::new(None::<String>));
    let stderr_reader = child.stderr.take().map(|output| {
        let last_stderr = Arc::clone(&last_stderr);
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if !line.trim().is_empty()
                    && let Ok(mut last) = last_stderr.lock()
                {
                    *last = Some(line.trim().to_string());
                }
            }
        })
    });
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return;
    };
    let (incoming_tx, incoming_rx) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut stdout = BufReader::new(stdout);
        loop {
            let incoming = match read_packet(&mut stdout) {
                Ok(Some(message)) => Ok(message),
                Ok(None) => Err(format!("{adapter_name} closed its output")),
                Err(error) => Err(format!("DAP read failed: {error}")),
            };
            let last = incoming.is_err();
            if incoming_tx.send(incoming).is_err() || arrivals.send(Input::AdapterMessage).is_err()
            {
                break;
            }
            if last {
                break;
            }
        }
    });

    let mut seq: u64 = 0;
    let mut pending: HashMap<u64, PendingKind> = HashMap::new();

    if send_request(
        &mut stdin,
        &mut seq,
        &mut pending,
        "initialize",
        json!({
            "clientID": "lightline",
            "adapterID": adapter_name,
            "pathFormat": "path",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "supportsVariableType": true,
            // debugpy then asks us to start the program in the Output tab
            // (see Event::RunInTerminal) instead of capturing its stdio.
            "supportsRunInTerminalRequest": matches!(request.adapter, Adapter::Debugpy { .. }),
        }),
        PendingKind::Initialize,
    )
    .is_err()
    {
        emit(
            Event::Failed {
                message: format!("Could not initialize {adapter_name}"),
            },
            &events,
            &wake,
        );
        let _ = child.kill();
        let _ = child.wait();
        let _ = reader.join();
        return;
    }

    let mut stop_flow: Option<StopFlow> = None;
    // The thread the last stop happened on; stepping commands target it even
    // after its StopFlow has been reported and dropped.
    let mut current_thread: i64 = 1;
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
            match message.get("type").and_then(Value::as_str) {
                Some("response") => {
                    let Some(request_seq) = message.get("request_seq").and_then(Value::as_u64)
                    else {
                        continue;
                    };
                    let Some(kind) = pending.remove(&request_seq) else {
                        continue;
                    };
                    let success = message
                        .get("success")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if !success {
                        let text = failure_reason(&message);
                        if matches!(kind, PendingKind::Initialize | PendingKind::Launch) {
                            failure = Some(text.to_string());
                            break 'running;
                        }
                        if matches!(kind, PendingKind::Evaluate) {
                            emit(
                                Event::Evaluated {
                                    result: Err(text.to_string()),
                                },
                                &events,
                                &wake,
                            );
                        }
                        continue;
                    }
                    match kind {
                        PendingKind::Initialize => {
                            if send_request(
                                &mut stdin,
                                &mut seq,
                                &mut pending,
                                "launch",
                                launch_arguments(&request, native),
                                PendingKind::Launch,
                            )
                            .is_err()
                            {
                                failure = Some("Could not send launch request".into());
                                break 'running;
                            }
                        }
                        PendingKind::Launch => {
                            emit(Event::Running, &events, &wake);
                        }
                        PendingKind::Threads => {
                            let Some(flow) = stop_flow.as_mut() else {
                                continue;
                            };
                            let thread_id = message
                                .pointer("/body/threads")
                                .and_then(Value::as_array)
                                .and_then(|threads| {
                                    threads
                                        .iter()
                                        .find(|t| {
                                            t.get("id").and_then(Value::as_i64)
                                                == Some(flow.thread_id)
                                        })
                                        .or_else(|| threads.first())
                                })
                                .and_then(|t| t.get("id"))
                                .and_then(Value::as_i64)
                                .unwrap_or(flow.thread_id);
                            flow.thread_id = thread_id;
                            current_thread = thread_id;
                            if send_request(
                                &mut stdin,
                                &mut seq,
                                &mut pending,
                                "stackTrace",
                                json!({"threadId": thread_id, "startFrame": 0, "levels": 20}),
                                PendingKind::StackTrace,
                            )
                            .is_err()
                            {
                                failure = Some("Could not request stack trace".into());
                                break 'running;
                            }
                        }
                        PendingKind::StackTrace => {
                            let Some(flow) = stop_flow.as_mut() else {
                                continue;
                            };
                            flow.frames = message
                                .pointer("/body/stackFrames")
                                .and_then(Value::as_array)
                                .map(|frames| frames.iter().filter_map(parse_frame).collect())
                                .unwrap_or_default();
                            let Some(frame_id) = flow.frames.first().map(|f| f.id) else {
                                finish_stop(stop_flow.take().unwrap(), &events, &wake);
                                continue;
                            };
                            if send_request(
                                &mut stdin,
                                &mut seq,
                                &mut pending,
                                "scopes",
                                json!({"frameId": frame_id}),
                                PendingKind::Scopes,
                            )
                            .is_err()
                            {
                                failure = Some("Could not request scopes".into());
                                break 'running;
                            }
                        }
                        PendingKind::Scopes => {
                            let Some(flow) = stop_flow.as_mut() else {
                                continue;
                            };
                            flow.pending_scopes = message
                                .pointer("/body/scopes")
                                .and_then(Value::as_array)
                                .map(|scopes| {
                                    scopes
                                        .iter()
                                        .filter_map(|scope| {
                                            let name = scope.get("name")?.as_str()?.to_string();
                                            let reference = scope
                                                .get("variablesReference")
                                                .and_then(Value::as_i64)?;
                                            let expensive = scope
                                                .get("expensive")
                                                .and_then(Value::as_bool)
                                                .unwrap_or(false);
                                            (!expensive).then_some((name, reference))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            match request_next_scope(&mut stdin, &mut seq, &mut pending, flow) {
                                Ok(true) => {}
                                Ok(false) => finish_stop(stop_flow.take().unwrap(), &events, &wake),
                                Err(_) => {
                                    failure = Some("Could not request variables".into());
                                    break 'running;
                                }
                            }
                        }
                        PendingKind::Variables { scope_name } => {
                            let Some(flow) = stop_flow.as_mut() else {
                                continue;
                            };
                            let variables = message
                                .pointer("/body/variables")
                                .and_then(Value::as_array)
                                .map(|vars| vars.iter().filter_map(parse_variable).collect())
                                .unwrap_or_default();
                            flow.scopes.push(Scope {
                                name: scope_name,
                                variables,
                            });
                            match request_next_scope(&mut stdin, &mut seq, &mut pending, flow) {
                                Ok(true) => {}
                                Ok(false) => finish_stop(stop_flow.take().unwrap(), &events, &wake),
                                Err(_) => {
                                    failure = Some("Could not request variables".into());
                                    break 'running;
                                }
                            }
                        }
                        PendingKind::VariablesOnDemand { reference } => {
                            let variables = message
                                .pointer("/body/variables")
                                .and_then(Value::as_array)
                                .map(|vars| vars.iter().filter_map(parse_variable).collect())
                                .unwrap_or_default();
                            emit(
                                Event::Variables {
                                    reference,
                                    variables,
                                },
                                &events,
                                &wake,
                            );
                        }
                        PendingKind::Evaluate => {
                            let value = message
                                .pointer("/body/result")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            emit(Event::Evaluated { result: Ok(value) }, &events, &wake);
                        }
                        PendingKind::Other => {}
                    }
                }
                Some("event") => {
                    let event_name = message.get("event").and_then(Value::as_str).unwrap_or("");
                    match event_name {
                        "initialized" => {
                            for (path, lines) in &request.breakpoints {
                                let breakpoints: Vec<Value> =
                                    lines.iter().map(|line| json!({"line": line + 1})).collect();
                                if send_request(
                                    &mut stdin,
                                    &mut seq,
                                    &mut pending,
                                    "setBreakpoints",
                                    json!({
                                        "source": {"path": path.to_string_lossy()},
                                        "breakpoints": breakpoints,
                                    }),
                                    PendingKind::Other,
                                )
                                .is_err()
                                {
                                    failure = Some("Could not set breakpoints".into());
                                    break 'running;
                                }
                            }
                            // Pause where a Python program would otherwise die
                            // with a traceback, so its state can be inspected.
                            if matches!(request.adapter, Adapter::Debugpy { .. })
                                && send_request(
                                    &mut stdin,
                                    &mut seq,
                                    &mut pending,
                                    "setExceptionBreakpoints",
                                    json!({"filters": ["uncaught"]}),
                                    PendingKind::Other,
                                )
                                .is_err()
                            {
                                failure = Some("Could not set exception breakpoints".into());
                                break 'running;
                            }
                            if send_request(
                                &mut stdin,
                                &mut seq,
                                &mut pending,
                                "configurationDone",
                                Value::Null,
                                PendingKind::Other,
                            )
                            .is_err()
                            {
                                failure = Some("Could not finish configuration".into());
                                break 'running;
                            }
                        }
                        "stopped" => {
                            let thread_id = message
                                .pointer("/body/threadId")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            let reason = message
                                .pointer("/body/reason")
                                .and_then(Value::as_str)
                                .unwrap_or("stopped")
                                .to_string();
                            if thread_id != 0 {
                                current_thread = thread_id;
                            }
                            stop_flow = Some(StopFlow {
                                thread_id,
                                reason,
                                ..Default::default()
                            });
                            if send_request(
                                &mut stdin,
                                &mut seq,
                                &mut pending,
                                "threads",
                                Value::Null,
                                PendingKind::Threads,
                            )
                            .is_err()
                            {
                                failure = Some("Could not request threads".into());
                                break 'running;
                            }
                        }
                        "continued" => {
                            stop_flow = None;
                            emit(Event::Continued, &events, &wake);
                        }
                        "output" => {
                            let category =
                                message.pointer("/body/category").and_then(Value::as_str);
                            if category != Some("telemetry")
                                && let Some(text) =
                                    message.pointer("/body/output").and_then(Value::as_str)
                            {
                                emit(
                                    Event::Output {
                                        category: category.unwrap_or("console").to_string(),
                                        text: text.to_string(),
                                    },
                                    &events,
                                    &wake,
                                );
                            }
                        }
                        "exited" | "terminated" => {
                            emit(Event::Terminated, &events, &wake);
                        }
                        _ => {}
                    }
                }
                Some("request") => {
                    let answered = if message.get("command").and_then(Value::as_str)
                        == Some("runInTerminal")
                    {
                        emit(run_in_terminal_event(&message), &events, &wake);
                        send_response(&mut stdin, &mut seq, &message, true, None)
                    } else {
                        send_response(&mut stdin, &mut seq, &message, false, Some("not supported"))
                    };
                    if answered.is_err() {
                        failure = Some("Could not answer the debug adapter".into());
                        break 'running;
                    }
                }
                _ => {}
            }
        }
        let active_thread = stop_flow
            .as_ref()
            .map(|f| f.thread_id)
            .unwrap_or(current_thread);
        // Sleep until a command or an adapter message arrives.
        let Ok(input) = commands.recv() else { break };
        let sent = match input {
            Input::Command(Command::Disconnect) => break,
            Input::Command(Command::Continue) => send_thread_command(
                &mut stdin,
                &mut seq,
                &mut pending,
                "continue",
                active_thread,
            ),
            Input::Command(Command::Next) => {
                send_thread_command(&mut stdin, &mut seq, &mut pending, "next", active_thread)
            }
            Input::Command(Command::StepIn) => {
                send_thread_command(&mut stdin, &mut seq, &mut pending, "stepIn", active_thread)
            }
            Input::Command(Command::StepOut) => {
                send_thread_command(&mut stdin, &mut seq, &mut pending, "stepOut", active_thread)
            }
            Input::Command(Command::Pause) => {
                send_thread_command(&mut stdin, &mut seq, &mut pending, "pause", active_thread)
            }
            Input::Command(Command::Variables(reference)) => send_request(
                &mut stdin,
                &mut seq,
                &mut pending,
                "variables",
                json!({"variablesReference": reference}),
                PendingKind::VariablesOnDemand { reference },
            ),
            Input::Command(Command::Evaluate { expression, frame }) => {
                let mut arguments =
                    json!({"expression": expression, "context": evaluate_context(native)});
                if let Some(frame) = frame {
                    arguments["frameId"] = json!(frame);
                }
                send_request(
                    &mut stdin,
                    &mut seq,
                    &mut pending,
                    "evaluate",
                    arguments,
                    PendingKind::Evaluate,
                )
            }
            Input::AdapterMessage => Ok(()),
        };
        if sent.is_err() {
            failure = Some("Could not send debug command".into());
            break;
        }
    }
    let _ = send_request(
        &mut stdin,
        &mut seq,
        &mut pending,
        "disconnect",
        json!({"terminateDebuggee": true}),
        PendingKind::Other,
    );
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
    if let Some(mut error) = failure {
        if let Some(detail) = last_stderr.lock().ok().and_then(|last| last.clone()) {
            error = format!("{error}: {detail}");
        }
        emit(Event::Failed { message: error }, &events, &wake);
    }
}

// Why a request failed. Adapters often give the reason only in the error's
// format (lldb-dap: "could not find 'lldb-server.exe'..."), with no
// `message` at all.
fn failure_reason(response: &Value) -> &str {
    response
        .pointer("/body/error/format")
        .or_else(|| response.get("message"))
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or("request failed")
}

/// lldb-dap tells an expression from a command by itself. For the others
/// "repl" means a command of the debugger.
fn evaluate_context(native: Native) -> &'static str {
    match native {
        Native::LldbDap => "repl",
        #[cfg(not(windows))]
        Native::Gdb | Native::CodeLldb => "watch",
    }
}

fn launch_arguments(request: &LaunchRequest, native: Native) -> Value {
    match &request.adapter {
        Adapter::Lldb => {
            #[cfg_attr(windows, allow(unused_mut))]
            let mut arguments = json!({
                "program": request.program.to_string_lossy(),
                "args": request.args,
                "cwd": request.cwd.to_string_lossy(),
                "stopOnEntry": false,
            });
            #[cfg(not(windows))]
            if native == Native::CodeLldb {
                // The program's output comes as events, as from the others,
                // and Rust's types are shown as Rust does.
                arguments["terminal"] = json!("console");
                arguments["sourceLanguages"] = json!(["rust"]);
            }
            #[cfg(windows)]
            let _ = native;
            arguments
        }
        Adapter::Debugpy { interpreter } => json!({
            "program": request.program.to_string_lossy(),
            "args": request.args,
            "cwd": request.cwd.to_string_lossy(),
            "python": [interpreter.to_string_lossy()],
            "console": "integratedTerminal",
            "justMyCode": true,
            "stopOnEntry": false,
            // debugpy otherwise injects itself into Python child processes,
            // which then wait for the IDE to attach to them; LightLine
            // doesn't, so a program that starts one would hang.
            "subProcess": false,
        }),
    }
}

fn run_in_terminal_event(request: &Value) -> Event {
    let args = request
        .pointer("/arguments/args")
        .and_then(Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(|arg| arg.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let cwd = request
        .pointer("/arguments/cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty())
        .map(PathBuf::from);
    let env = request
        .pointer("/arguments/env")
        .and_then(Value::as_object)
        .map(|env| {
            env.iter()
                .map(|(name, value)| (name.clone(), value.as_str().map(str::to_string)))
                .collect()
        })
        .unwrap_or_default();
    Event::RunInTerminal { args, cwd, env }
}

fn parse_frame(value: &Value) -> Option<StackFrame> {
    Some(StackFrame {
        id: value.get("id")?.as_i64()?,
        name: value.get("name")?.as_str()?.to_string(),
        path: value
            .pointer("/source/path")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        line: value.get("line").and_then(Value::as_u64).unwrap_or(0) as u32,
    })
}

fn parse_variable(value: &Value) -> Option<Variable> {
    Some(Variable {
        name: value.get("name")?.as_str()?.to_string(),
        value: value
            .get("value")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        kind: value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        variables_reference: value
            .get("variablesReference")
            .and_then(Value::as_i64)
            .unwrap_or(0),
    })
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
                "DAP header too large",
            ));
        }
    }
    let length = length
        .filter(|n| *n <= 16 * 1024 * 1024)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid DAP content length"))?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_failed_request_says_why() {
        // lldb-dap 23 without lldb-server.exe beside it.
        let lldb = json!({"type": "response", "success": false, "body": {"error": {
            "format": "could not find 'lldb-server.exe'. Please ensure it is properly installed and available in your PATH",
            "id": 3}}});
        assert!(failure_reason(&lldb).starts_with("could not find 'lldb-server.exe'"));
        let plain = json!({"success": false, "message": "launch failed"});
        assert_eq!(failure_reason(&plain), "launch failed");
        assert_eq!(
            failure_reason(&json!({"success": false, "message": " "})),
            "request failed"
        );
    }

    // LIGHTLINE_TEST_PYTHON picks the interpreter; otherwise the first
    // `python` on PATH. Either way it must be able to import debugpy.
    fn python_with_debugpy() -> Option<PathBuf> {
        let python = std::env::var_os("LIGHTLINE_TEST_PYTHON")
            .map(PathBuf::from)
            .or_else(|| crate::workflow::detect_python_interpreter(None))?;
        debugpy_adapter(&python).map(|_| python)
    }

    fn next_event(events: &Receiver<Event>) -> Event {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match events.recv_timeout(left) {
                Ok(Event::Output { .. } | Event::Running | Event::Continued) => continue,
                Ok(event) => return event,
                Err(_) => panic!("no debug event within 30 seconds"),
            }
        }
    }

    fn stopped(event: Event) -> (String, Vec<StackFrame>, Vec<Scope>) {
        match event {
            Event::Stopped {
                reason,
                frames,
                scopes,
                ..
            } => (reason, frames, scopes),
            Event::Failed { message } => panic!("debug session failed: {message}"),
            _ => panic!("expected the program to stop"),
        }
    }

    fn local(scopes: &[Scope], name: &str) -> Option<String> {
        scopes
            .iter()
            .find(|scope| scope.name == "Locals")?
            .variables
            .iter()
            .find(|variable| variable.name == name)
            .map(|variable| variable.value.clone())
    }

    #[cfg(not(windows))]
    #[test]
    fn gdb_says_its_version() {
        let version = |said| gdb_version(said);
        assert_eq!(
            version("GNU gdb (Ubuntu 15.1-1ubuntu1) 15.1\nmore"),
            Some(15)
        );
        assert_eq!(version("GNU gdb (Fedora Linux) 14.2-1.fc40"), Some(14));
        assert_eq!(version("GNU gdb (GDB) 13.2"), Some(13));
        assert_eq!(version(""), None);
        assert!(asks_for_codelldb(NO_NATIVE));
    }

    // Every debugger this PC has, one after the other.
    #[cfg(not(windows))]
    #[test]
    #[ignore = "needs a C compiler and a debugger; run with --ignored"]
    fn native_session_stops_at_a_breakpoint_steps_and_runs_to_the_end() {
        let dir = std::env::temp_dir().join(format!("lightline-native-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (source, program) = (dir.join("target.c"), dir.join("target"));
        std::fs::write(
            &source,
            "#include <stdio.h>\nint add(int a, int b) {\n    int total = a + b;\n    return total;\n}\nint main(void) {\n    printf(\"%d\\n\", add(2, 3));\n    return 0;\n}\n",
        )
        .unwrap();
        let compiler = crate::workflow::resolve_command("cc").expect("a C compiler");
        let built = ProcessCommand::new(compiler)
            .args(["-g", "-O0"])
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .status()
            .unwrap();
        assert!(built.success());
        let (native, _) = find_native().expect("a debugger");
        eprintln!("with {native:?}");
        let (tx, rx) = mpsc::channel();
        let client = DebugClient::start(
            LaunchRequest {
                adapter: Adapter::Lldb,
                program,
                args: Vec::new(),
                cwd: dir.clone(),
                breakpoints: vec![(source, vec![2])],
            },
            tx,
            Arc::new(|| {}),
        );
        let (reason, frames, _) = stopped(next_event(&rx));
        assert_eq!(reason, "breakpoint");
        assert_eq!((frames[0].name.as_str(), frames[0].line), ("add", 3));
        client.send(Command::Next);
        let (_, frames, scopes) = stopped(next_event(&rx));
        assert_eq!(frames[0].line, 4);
        let total = scopes
            .iter()
            .flat_map(|scope| &scope.variables)
            .find(|variable| variable.name == "total");
        assert_eq!(total.map(|total| total.value.as_str()), Some("5"));
        client.send(Command::Evaluate {
            expression: "a + b".into(),
            frame: Some(frames[0].id),
        });
        let Event::Evaluated { result } = next_event(&rx) else {
            panic!("no answer to an expression");
        };
        assert!(result.unwrap().contains('5'));
        client.send(Command::Continue);
        assert!(matches!(next_event(&rx), Event::Terminated));
        drop(client);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn debugpy_session_stops_at_a_breakpoint_steps_and_runs_to_the_end() {
        let Some(python) = python_with_debugpy() else {
            eprintln!("skipped: no Python interpreter with debugpy installed");
            return;
        };
        let dir = std::env::temp_dir().join(format!("lightline-debugpy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("target.py");
        std::fs::write(
            &script,
            "def add(a, b):\n    total = a + b\n    return total\n\nresult = add(2, 3)\nprint(result)\n",
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        let client = DebugClient::start(
            LaunchRequest {
                adapter: Adapter::Debugpy {
                    interpreter: python,
                },
                program: script.clone(),
                args: Vec::new(),
                cwd: dir.clone(),
                // Zero-based: line 2, `total = a + b`.
                breakpoints: vec![(script.clone(), vec![1])],
            },
            tx,
            Arc::new(|| {}),
        );

        // Stand in for the Output tab: start what debugpy asks for.
        let Event::RunInTerminal { args, cwd, env } = next_event(&rx) else {
            panic!("debugpy should ask to run the program in a terminal");
        };
        let mut program = ProcessCommand::new(&args[0]);
        program.args(&args[1..]).stdout(Stdio::null());
        if let Some(cwd) = cwd {
            program.current_dir(cwd);
        }
        for (name, value) in env {
            match value {
                Some(value) => program.env(name, value),
                None => program.env_remove(name),
            };
        }
        let mut program = program.spawn().unwrap();

        let (reason, frames, scopes) = stopped(next_event(&rx));
        assert_eq!(reason, "breakpoint");
        assert_eq!(frames[0].name, "add");
        assert_eq!(frames[0].line, 2);
        let path = frames[0]
            .path
            .clone()
            .expect("the frame should have a source path");
        assert!(path.ends_with("target.py"));
        assert_eq!(local(&scopes, "a").as_deref(), Some("2"));
        assert_eq!(local(&scopes, "b").as_deref(), Some("3"));

        client.send(Command::Next);
        let (_, frames, scopes) = stopped(next_event(&rx));
        assert_eq!(frames[0].line, 3);
        assert_eq!(local(&scopes, "total").as_deref(), Some("5"));

        client.send(Command::Continue);
        assert!(matches!(next_event(&rx), Event::Terminated));
        drop(client);
        let _ = program.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debugpy_session_runs_a_program_that_starts_a_python_subprocess() {
        let Some(python) = python_with_debugpy() else {
            eprintln!("skipped: no Python interpreter with debugpy installed");
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("lightline-debugpy-sub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("parent.py");
        std::fs::write(
            &script,
            "import subprocess, sys\nsubprocess.run([sys.executable, '-c', 'pass'], timeout=20)\n",
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        let client = DebugClient::start(
            LaunchRequest {
                adapter: Adapter::Debugpy {
                    interpreter: python,
                },
                program: script,
                args: Vec::new(),
                cwd: dir.clone(),
                breakpoints: Vec::new(),
            },
            tx,
            Arc::new(|| {}),
        );
        let Event::RunInTerminal { args, cwd, .. } = next_event(&rx) else {
            panic!("debugpy should ask to run the program in a terminal");
        };
        let mut program = ProcessCommand::new(&args[0]);
        program.args(&args[1..]).stdout(Stdio::null());
        if let Some(cwd) = cwd {
            program.current_dir(cwd);
        }
        let mut program = program.spawn().unwrap();
        // With debugpy following child processes this never arrives.
        assert!(matches!(next_event(&rx), Event::Terminated));
        drop(client);
        let _ = program.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
