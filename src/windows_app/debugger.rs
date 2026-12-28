use super::app::DebugState;
use super::*;
use lightline::debug::{Adapter as DebugAdapter, LaunchRequest as DebugLaunchRequest};
use serde_json::Value;
use std::process::{Command as ProcessCommand, Stdio};

/// The command's id in `QUICK_COMMANDS`; not offered on Windows.
pub(super) const DOWNLOAD_CODELLDB: u8 = 94;

// What the Run & Debug panel launches. Chosen from the active file unless the
// user picks one from the configuration dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DebugConfig {
    RustWorkspace,
    PythonFile,
}

impl DebugConfig {
    pub(super) fn label(self) -> &'static str {
        match self {
            DebugConfig::RustWorkspace => "Rust: Current Workspace",
            DebugConfig::PythonFile => "Python: Current File",
        }
    }

    pub(super) fn adapter_name(self) -> &'static str {
        match self {
            DebugConfig::RustWorkspace => lightline::debug::NATIVE_NAME,
            DebugConfig::PythonFile => "debugpy",
        }
    }
}

fn is_python_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("py") || ext.eq_ignore_ascii_case("pyw"))
}

// The line that starts what debugpy's runInTerminal request asks for, typed
// into the Output session so the program's input() and prints use the same
// panel as Run Python File. In the language of `shell`: PowerShell's or sh's.
pub(super) fn debug_terminal_command(
    shell: ShellKind,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(String, Option<String>)],
) -> Result<String, &'static str> {
    let (program, rest) = args
        .split_first()
        .ok_or("The debugger asked to run an empty command")?;
    if shell != ShellKind::PowerShell {
        let command = debug_sh_command(args, cwd, env);
        // Typed, one of these is a key: quotes don't keep a line break or
        // Ctrl+C from the shell. Windows allows none in a path.
        if command.contains(char::is_control) {
            return Err(
                "Can't debug this: its path or a setting has a line break or another control character",
            );
        }
        return Ok(command);
    }
    let mut statements = Vec::new();
    if let Some(cwd) = cwd {
        statements.push(format!(
            "Set-Location -LiteralPath {} -ErrorAction Stop",
            terminal::powershell_literal(&display_path(cwd))
        ));
    }
    for (name, value) in env {
        // Names are spliced into the command, so only plain identifiers.
        let identifier = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
        if name.is_empty() || !name.chars().all(identifier) {
            continue;
        }
        statements.push(match value {
            Some(value) => format!("${{env:{name}}} = {}", terminal::powershell_literal(value)),
            None => format!("Remove-Item -LiteralPath Env:{name} -ErrorAction SilentlyContinue"),
        });
    }
    let mut run = format!("& {}", terminal::powershell_literal(program));
    for arg in rest {
        run.push(' ');
        run.push_str(&terminal::powershell_literal(arg));
    }
    statements.push(run);
    Ok(statements.join("; "))
}

// `env` sets the variables for this program alone.
fn debug_sh_command(
    args: &[String],
    cwd: Option<&Path>,
    env: &[(String, Option<String>)],
) -> String {
    use lightline::terminal::sh_literal;
    let mut command = String::new();
    if let Some(cwd) = cwd {
        command = format!("cd {} && ", sh_literal(&display_path(cwd)));
    }
    command.push_str("env");
    // Options come first.
    for (name, _) in env.iter().filter(|(_, value)| value.is_none()) {
        command.push_str(&format!(" -u {}", sh_literal(name)));
    }
    for (name, value) in env {
        if let Some(value) = value {
            command.push_str(&format!(" {}", sh_literal(&format!("{name}={value}"))));
        }
    }
    for arg in args {
        command.push(' ');
        command.push_str(&sh_literal(arg));
    }
    command
}

impl App {
    // The configuration the active file calls for: Python for a .py file,
    // Rust for a .rs file or a Cargo workspace, nothing otherwise.
    pub(super) fn auto_debug_config(&self) -> Option<DebugConfig> {
        let path = self.doc().path.as_deref();
        if path.is_some_and(is_python_path) {
            return Some(DebugConfig::PythonFile);
        }
        let rust_file = path
            .and_then(Path::extension)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
        let cargo_workspace = self
            .workspace_root
            .as_deref()
            .is_some_and(|root| root.join("Cargo.toml").is_file());
        (rust_file || cargo_workspace).then_some(DebugConfig::RustWorkspace)
    }

    pub(super) fn effective_debug_config(&self) -> Option<DebugConfig> {
        self.debug_config.or_else(|| self.auto_debug_config())
    }

    // Breakpoints from every open tab whose file `keep` accepts, in the
    // zero-based form LaunchRequest takes.
    // Plain paths: lldb never binds a breakpoint given canonicalize()'s
    // `\\?\` form, so a Rust program ran straight past it.
    fn debug_breakpoints(&self, keep: impl Fn(&Path) -> bool) -> Vec<(PathBuf, Vec<u32>)> {
        self.tabs
            .iter()
            .filter_map(|tab| {
                let path = PathBuf::from(display_path(tab.document.path.as_deref()?));
                let breakpoints = tab.document.breakpoints();
                let lines: Vec<u32> = breakpoints.iter().map(|&l| l as u32).collect();
                (!lines.is_empty() && keep(&path)).then_some((path, lines))
            })
            .collect()
    }

    // Shows why a session could not start in both the panel and status bar.
    fn debug_not_started(&mut self, hwnd: Win, message: &str) {
        self.debug_state = DebugState {
            status: message.into(),
            ..Default::default()
        };
        self.status = message.into();
        hwnd.invalidate();
    }

    // Play button / F5: start the selected configuration, or continue when a
    // session is already paused.
    pub(super) fn start_debug_session(&mut self, hwnd: Win) {
        if self.debug.is_some() {
            self.debug_continue(hwnd);
            return;
        }
        // As VS Code does: Run and Debug opens when a session starts, so its
        // progress, and why it couldn't start, are in view.
        if !(self.explorer_visible && self.side_view == SideView::Debug) {
            self.toggle_side_view(hwnd, SideView::Debug);
        }
        match self.effective_debug_config() {
            Some(DebugConfig::RustWorkspace) => self.start_rust_debug(hwnd),
            Some(DebugConfig::PythonFile) => self.start_python_debug(hwnd),
            None => self.debug_not_started(
                hwnd,
                "Nothing to debug here: open a Rust workspace or a Python file",
            ),
        }
    }

    // Launches the active Python file under debugpy with the interpreter
    // Run Python File would use. There is no build step.
    fn start_python_debug(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.start_python_debug(hwnd))) {
            return;
        }
        if !Tab::is_python(self.doc()) {
            self.debug_not_started(hwnd, "Open a Python file to debug it");
            return;
        }
        if !self.save_if_dirty(hwnd, Box::new(|app, hwnd| app.start_python_debug(hwnd))) {
            self.debug_not_started(hwnd, "Save the Python file before debugging it");
            return;
        }
        let Some(file) = self.doc().path.clone() else {
            self.debug_not_started(hwnd, "Save the Python file before debugging it");
            return;
        };
        self.launch_python_debug(hwnd, file);
    }

    // Starts debugpy on `file` with the breakpoints currently set.
    fn launch_python_debug(&mut self, hwnd: Win, file: PathBuf) {
        let root = workflow::python_project_root(&file, self.workspace_root.as_deref());
        let Some(interpreter) = self.resolve_python_interpreter(&root) else {
            self.debug_not_started(hwnd, super::panels::PYTHON_NOT_FOUND);
            return;
        };
        // Plain paths: canonicalize()'s \\?\ prefix would reach the program's
        // __file__ and the command shown in the Output tab.
        let plain = |path: &Path| PathBuf::from(display_path(path));
        let breakpoints = self.debug_breakpoints(is_python_path);
        self.debug_state = DebugState {
            status: "Starting...".into(),
            config: Some(DebugConfig::PythonFile),
            python_file: Some(file.clone()),
            ..Default::default()
        };
        self.start_debug_client(
            hwnd,
            DebugLaunchRequest {
                adapter: DebugAdapter::Debugpy { interpreter },
                program: plain(&file),
                args: Vec::new(),
                cwd: plain(&root),
                breakpoints,
            },
        );
        hwnd.invalidate();
    }

    /// Gets a debugger LightLine downloads itself, on a worker.
    pub(super) fn download_debugger(
        &mut self,
        hwnd: Win,
        name: &'static str,
        download: fn() -> Result<(), String>,
    ) {
        if self.debugger_downloading {
            return;
        }
        self.debugger_downloading = true;
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            tx.send(WorkerMessage::DebuggerDownloaded(name, download()));
        });
        self.debugger_note(hwnd, format!("Downloading {name}..."));
    }

    // In the panel too, unless it shows a session.
    fn debugger_note(&mut self, hwnd: Win, message: String) {
        if self.debug.is_none() {
            self.debug_not_started(hwnd, &message);
        } else {
            self.status = message;
            hwnd.invalidate();
        }
    }

    pub(super) fn debugger_downloaded(
        &mut self,
        hwnd: Win,
        name: &str,
        result: Result<(), String>,
    ) {
        self.debugger_downloading = false;
        let message = match result {
            Ok(()) => format!("{name} is ready: press F5 to debug"),
            Err(error) => format!("Couldn't get {name}: {error}"),
        };
        self.debugger_note(hwnd, message);
    }

    fn start_debug_client(&mut self, hwnd: Win, request: DebugLaunchRequest) {
        let waker = hwnd.waker();
        let wake = Arc::new(move || waker.wake(Wake::Debugger));
        let events = self.debug_event_tx.clone();
        self.debug_console.clear();
        self.debug = Some(DebugClient::start(request, events, wake));
    }

    // Builds the workspace, then launches it under lldb-dap (see
    // debug_build_finished) with the breakpoints set across all open tabs.
    fn start_rust_debug(&mut self, hwnd: Win) {
        if !self.path_known(hwnd, Box::new(|app, hwnd| app.start_rust_debug(hwnd))) {
            return;
        }
        // The build reads the files from disk.
        self.finish_background_save(hwnd);
        // The workspace when it's a Cargo project, else the active file's.
        let root = self
            .workspace_root
            .clone()
            .filter(|root| root.join("Cargo.toml").is_file())
            .or_else(|| {
                let file = self.doc().path.as_deref()?;
                file.parent()?
                    .ancestors()
                    .find(|folder| folder.join("Cargo.toml").is_file())
                    .map(Path::to_path_buf)
            });
        let Some(root) = root else {
            self.debug_not_started(
                hwnd,
                "Debugging Rust needs a Cargo project, and this file isn't in one. Run `cargo init` in its folder, or open a Cargo project.",
            );
            return;
        };
        let Some(cargo) = workflow::resolve_command("cargo") else {
            self.debug_not_started(
                hwnd,
                "Cargo was not found on PATH. Install Rust through https://rustup.rs/ (includes cargo), then restart LightLine.",
            );
            return;
        };
        let breakpoints = self.debug_breakpoints(|path| !is_python_path(path));
        self.debug_state = DebugState {
            status: "Building...".into(),
            config: Some(DebugConfig::RustWorkspace),
            ..Default::default()
        };
        self.debug_pending_root = Some(root.clone());
        self.debug_pending_breakpoints = breakpoints;
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = build_debug_binary(&cargo, &root);
            tx.send(WorkerMessage::DebugBuild(result));
        });
        hwnd.invalidate();
    }

    pub(super) fn debug_build_finished(&mut self, hwnd: Win, result: Result<PathBuf, String>) {
        match result {
            Ok(program) => {
                let Some(root) = self.debug_pending_root.take() else {
                    return;
                };
                let breakpoints = std::mem::take(&mut self.debug_pending_breakpoints);
                self.start_debug_client(
                    hwnd,
                    DebugLaunchRequest {
                        adapter: DebugAdapter::Lldb,
                        program: PathBuf::from(display_path(&program)),
                        args: Vec::new(),
                        cwd: PathBuf::from(display_path(&root)),
                        breakpoints,
                    },
                );
                self.debug_state.status = "Starting...".into();
            }
            Err(error) => {
                self.debug_pending_root = None;
                self.debug_pending_breakpoints.clear();
                self.debug_console.clear();
                self.debug_console.push(
                    "stderr",
                    &format!(
                        "{error}
"
                    ),
                );
                self.debug_state.status = format!("Build failed: {error}");
                self.status = format!("Debug build failed: {error}");
            }
        }
        hwnd.invalidate();
    }

    pub(super) fn poll_debug(&mut self, hwnd: Win) {
        let events: Vec<DebugEvent> = self.debug_events.try_iter().collect();
        if events.is_empty() {
            return;
        }
        // Only output (a program printing): just the console and the status
        // bar change, not the whole window.
        let only_output = events.iter().all(|event| {
            matches!(
                event,
                DebugEvent::Output { .. } | DebugEvent::Evaluated { .. }
            )
        });
        for event in events {
            match event {
                DebugEvent::Running => {
                    self.debug_state.status = "Running".into();
                    self.debug_state.running = true;
                    self.debug_console.note("Debugging started");
                }
                DebugEvent::Evaluated { result } => self.finish_debug_evaluate(result),
                DebugEvent::Stopped {
                    thread_id,
                    reason,
                    frames,
                    scopes,
                } => {
                    self.debug_state.status = format!("Paused: {reason}");
                    self.debug_state.running = false;
                    let place = frames
                        .first()
                        .and_then(|frame| {
                            let name = frame.path.as_deref()?.file_name()?.to_string_lossy();
                            Some(format!(" at {name}:{}", frame.line))
                        })
                        .unwrap_or_default();
                    self.debug_console
                        .note(&format!("Paused ({reason}){place}"));
                    self.debug_state.thread_id = thread_id;
                    self.debug_state.frames = frames;
                    self.debug_state.scopes = scopes;
                    // Old variablesReference ids are meaningless once the
                    // debuggee moves; a stale expansion would fetch garbage
                    // or a now-reused reference.
                    self.debug_state.expanded.clear();
                    self.debug_state.children.clear();
                    self.status = format!("Debugger stopped ({reason})");
                    // Keys go back to the editor, so F10/F11 step instead of
                    // reaching the program running in the Output tab.
                    self.terminal_focus = false;
                    if let Some(frame) = self.debug_state.frames.first()
                        && let Some(path) = frame.path.clone()
                    {
                        let line = frame.line.saturating_sub(1) as usize;
                        self.debug_show_line(hwnd, path, line);
                    }
                    self.debug_first = 0;
                }
                DebugEvent::Continued => {
                    self.debug_state.status = "Running".into();
                    self.debug_state.running = true;
                    self.debug_state.frames.clear();
                    self.debug_state.scopes.clear();
                    self.debug_state.expanded.clear();
                    self.debug_state.children.clear();
                }
                DebugEvent::Variables {
                    reference,
                    variables,
                } => {
                    self.debug_state.children.insert(reference, variables);
                }
                DebugEvent::RunInTerminal { args, cwd, env } => {
                    let shell = ShellKind::for_commands();
                    match debug_terminal_command(shell, &args, cwd.as_deref(), &env) {
                        Ok(command) => self.run_in_terminal(hwnd, &command),
                        Err(error) if args.is_empty() => self.status = error.into(),
                        Err(error) => {
                            // The debugger waits for a program that never comes.
                            self.debug_stop(hwnd);
                            self.debug_not_started(hwnd, error);
                        }
                    }
                }
                DebugEvent::Output { category, text } => {
                    self.debug_console.push(&category, &text);
                    // Shown in the status bar too while the console isn't.
                    let trimmed = text.trim_end();
                    if !trimmed.is_empty() && self.terminal_tab != TerminalTab::DebugConsole {
                        self.status = trimmed.chars().take(200).collect();
                    }
                }
                DebugEvent::Terminated => {
                    self.debug_console.note("Program exited");
                    self.debug = None;
                    self.debug_state = DebugState {
                        status: "Program exited".into(),
                        config: self.debug_state.config,
                        ..Default::default()
                    };
                    self.status = "Debug session ended".into();
                    self.debug_first = 0;
                }
                DebugEvent::Failed { message } => {
                    self.debug_console.push("stderr", &format!("{message}\n"));
                    self.debug = None;
                    self.debug_state = DebugState {
                        status: message.clone(),
                        ..Default::default()
                    };
                    self.status = message;
                }
            }
        }
        if only_output {
            self.invalidate_debug_console(hwnd);
            let status = self.status_area(hwnd);
            hwnd.invalidate_rect(&status);
            return;
        }
        hwnd.invalidate();
    }

    // Stopped at a breakpoint, step or exception, as opposed to still starting
    // up; only then do the step buttons have a thread to act on.
    pub(super) fn debug_paused(&self) -> bool {
        self.debug.is_some()
            && !self.debug_state.running
            && self.debug_state.status.starts_with("Paused")
    }

    pub(super) fn debug_continue(&mut self, hwnd: Win) {
        if let Some(client) = &self.debug {
            client.send(DebugCommand::Continue);
            hwnd.invalidate();
        } else {
            self.start_debug_session(hwnd);
        }
    }

    pub(super) fn debug_pause(&mut self, hwnd: Win) {
        if let Some(client) = &self.debug {
            client.send(DebugCommand::Pause);
            hwnd.invalidate();
        }
    }

    pub(super) fn debug_step_over(&mut self, hwnd: Win) {
        if let Some(client) = &self.debug {
            client.send(DebugCommand::Next);
            hwnd.invalidate();
        }
    }

    pub(super) fn debug_step_in(&mut self, hwnd: Win) {
        if let Some(client) = &self.debug {
            client.send(DebugCommand::StepIn);
            hwnd.invalidate();
        }
    }

    pub(super) fn debug_step_out(&mut self, hwnd: Win) {
        if let Some(client) = &self.debug {
            client.send(DebugCommand::StepOut);
            hwnd.invalidate();
        }
    }

    // Relaunches what the session was debugging, whichever tab is active now.
    pub(super) fn debug_restart(&mut self, hwnd: Win) {
        let config = self.debug_state.config;
        let python_file = self.debug_state.python_file.clone();
        self.debug = None;
        while self.debug_events.try_recv().is_ok() {}
        self.debug_state = DebugState {
            status: "Restarting...".into(),
            ..Default::default()
        };
        match (config, python_file) {
            (Some(DebugConfig::PythonFile), Some(file)) => {
                let editing = self
                    .doc()
                    .path
                    .as_deref()
                    .is_some_and(|open| Self::same_path(open, &file));
                // A background save of the file, in any tab, finishes first.
                self.finish_background_save(hwnd);
                let saved = file.clone();
                let again: AfterSave =
                    Box::new(move |app, hwnd| app.launch_python_debug(hwnd, saved));
                if editing && self.doc().is_dirty() && !self.save_then(hwnd, again) {
                    self.debug_not_started(hwnd, "Save the Python file before debugging it");
                    return;
                }
                self.launch_python_debug(hwnd, file);
            }
            (Some(DebugConfig::RustWorkspace), _) => self.start_rust_debug(hwnd),
            _ => self.start_debug_session(hwnd),
        }
    }

    pub(super) fn select_debug_config(&mut self, hwnd: Win, choice: Option<DebugConfig>) {
        self.debug_config = choice;
        self.debug_state = DebugState {
            status: "Not running".into(),
            ..Default::default()
        };
        self.status = match self.effective_debug_config() {
            Some(config) => format!("Debug configuration: {}", config.label()),
            None => "Debug configuration: Automatic".into(),
        };
        hwnd.invalidate();
    }

    pub(super) fn toggle_debug_section(&mut self, hwnd: Win, section: usize) {
        if let Some(expanded) = self.debug_sections_expanded.get_mut(section) {
            *expanded = !*expanded;
            hwnd.invalidate();
        }
    }

    // Toggles a struct/collection variable's expansion. `reference` is its
    // DAP `variablesReference`; a bare/leaf value has 0 and is never clickable
    // (checked by the caller). Expanding for the first time kicks off the
    // fetch; the children arrive later as `DebugEvent::Variables`.
    pub(super) fn toggle_debug_variable(&mut self, hwnd: Win, reference: i64) {
        if reference == 0 {
            return;
        }
        if !self.debug_state.expanded.remove(&reference) {
            self.debug_state.expanded.insert(reference);
            if !self.debug_state.children.contains_key(&reference)
                && let Some(client) = &self.debug
            {
                client.send(DebugCommand::Variables(reference));
            }
        }
        hwnd.invalidate();
    }

    pub(super) fn debug_stop(&mut self, hwnd: Win) {
        // Dropping the client sends Disconnect and tears the adapter down;
        // forgetting the pending root makes a build still running end there.
        self.debug = None;
        self.debug_pending_root = None;
        self.debug_pending_breakpoints.clear();
        self.debug_first = 0;
        self.debug_state = DebugState {
            status: "Not running".into(),
            config: self.debug_state.config,
            ..Default::default()
        };
        hwnd.invalidate();
    }
}

// Builds the workspace and resolves the produced `[[bin]]` executable via
// cargo's own JSON build log, so this works the same whether the workspace
// has one crate or several.
fn build_debug_binary(cargo: &Path, root: &Path) -> Result<PathBuf, String> {
    let mut command = ProcessCommand::new(cargo);
    command
        .args(["build", "--message-format=json"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    lightline::jobs::background(&mut command);
    let output = lightline::jobs::output(&mut command)
        .map_err(|error| format!("Could not run cargo build: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        // `--message-format=json` puts rustc's actual diagnostics on stdout as
        // "compiler-message" entries; stderr just carries cargo's own
        // multi-line progress text, which makes an unreadable one-line dump
        // in the panel. Surface the last real compiler error instead.
        let mut message = None;
        for line in stdout.lines() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
                && value.get("reason").and_then(Value::as_str) == Some("compiler-message")
                && value.pointer("/message/level").and_then(Value::as_str) == Some("error")
                && let Some(text) = value.pointer("/message/message").and_then(Value::as_str)
            {
                message = Some(match primary_span(&value) {
                    Some(place) => format!("{text} ({place})"),
                    None => text.to_string(),
                });
            }
        }
        let message = message.unwrap_or_else(|| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            stderr
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("cargo build failed")
                .trim()
                .to_string()
        });
        return Err(message);
    }
    let mut executable = None;
    for line in stdout.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let is_bin_artifact = value.get("reason").and_then(Value::as_str)
            == Some("compiler-artifact")
            && value
                .pointer("/target/kind")
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")));
        if is_bin_artifact && let Some(exe) = value.get("executable").and_then(Value::as_str) {
            executable = Some(PathBuf::from(exe));
        }
    }
    executable.ok_or_else(|| "cargo build did not produce a [[bin]] executable".to_string())
}

// Where a compiler message points, as "src/main.rs:2", so a failed debug
// build says where to look.
fn primary_span(message: &Value) -> Option<String> {
    let spans = message.pointer("/message/spans")?.as_array()?;
    let span = spans
        .iter()
        .find(|span| span.get("is_primary").and_then(Value::as_bool) == Some(true))?;
    let file = span.get("file_name")?.as_str()?;
    let line = span.get("line_start")?.as_u64()?;
    Some(format!("{file}:{line}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_in_terminal_command_quotes_every_argument() {
        let args = vec![
            r"C:\Python\python.exe".to_string(),
            r"C:\site-packages\debugpy\launcher".to_string(),
            "61804".to_string(),
            "--".to_string(),
            "C:\\it's here\\a\u{2019}b.py".to_string(),
        ];
        let env = vec![
            ("PYTHONUNBUFFERED".to_string(), Some("1".to_string())),
            ("OLD_VAR".to_string(), None),
            ("BAD; Remove-Item x".to_string(), Some("x".to_string())),
        ];
        let cwd = Path::new(r"C:\work dir");
        let command =
            debug_terminal_command(ShellKind::PowerShell, &args, Some(cwd), &env).unwrap();
        assert_eq!(
            command,
            "Set-Location -LiteralPath 'C:\\work dir' -ErrorAction Stop; \
             ${env:PYTHONUNBUFFERED} = '1'; \
             Remove-Item -LiteralPath Env:OLD_VAR -ErrorAction SilentlyContinue; \
             & 'C:\\Python\\python.exe' 'C:\\site-packages\\debugpy\\launcher' '61804' '--' \
             'C:\\it''s here\\a\u{2019}\u{2019}b.py'"
        );
    }

    #[test]
    fn build_error_names_its_primary_span() {
        let message = serde_json::json!({"reason": "compiler-message", "message": {
        "level": "error", "message": "mismatched types", "spans": [
            {"file_name": "src/lib.rs", "line_start": 9, "is_primary": false},
            {"file_name": "src/main.rs", "line_start": 2, "is_primary": true},
        ]}});
        assert_eq!(primary_span(&message).as_deref(), Some("src/main.rs:2"));
        let bare = serde_json::json!({"message": {"message": "linking failed", "spans": []}});
        assert_eq!(primary_span(&bare), None);
    }

    #[test]
    fn run_in_terminal_command_needs_a_program() {
        for shell in [ShellKind::PowerShell, ShellKind::Sh] {
            assert!(debug_terminal_command(shell, &[], None, &[]).is_err());
        }
    }

    #[test]
    fn run_in_terminal_command_for_sh() {
        let args = ["/usr/bin/python3".to_string(), "it's a.py".to_string()];
        let env = [
            ("PYTHONUNBUFFERED".to_string(), Some("1 2".to_string())),
            ("OLD_VAR".to_string(), None),
        ];
        let command =
            debug_terminal_command(ShellKind::Sh, &args, Some(Path::new("/work dir")), &env);
        assert_eq!(
            command.unwrap(),
            r"cd '/work dir' && env -u 'OLD_VAR' 'PYTHONUNBUFFERED=1 2' '/usr/bin/python3' 'it'\''s a.py'"
        );
        for typed in ["a\rrm x", "a\n.py", "\u{3}", "\u{1b}[A", "\u{7f}"] {
            let args = ["python3".to_string(), typed.to_string()];
            assert!(debug_terminal_command(ShellKind::Sh, &args, None, &[]).is_err());
            let folder = Some(Path::new(typed));
            assert!(debug_terminal_command(ShellKind::Sh, &args[..1], folder, &[]).is_err());
        }
    }

    #[test]
    fn debug_breakpoints_route_by_file_type() {
        assert!(is_python_path(Path::new("app.py")));
        assert!(is_python_path(Path::new("GUI.PYW")));
        assert!(!is_python_path(Path::new("main.rs")));
        assert!(!is_python_path(Path::new("notes")));
    }
}
