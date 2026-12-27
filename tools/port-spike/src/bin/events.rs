//! Step 0.2 of docs/port/PLAN.md: can LightLine's event model run on winit?
//!
//! A scripted run of about 15 seconds that reports:
//!
//! - **keys**: every key press, sorted the way LightLine sorts them: typed
//!   text, or a shortcut. AltGr and macOS Option chords that type a character
//!   count as text, as in PR #222. A driver (xdotool on Linux) types during
//!   the first seconds; with no driver this part reports nothing.
//! - **waker**: a worker thread wakes the window 200 times, as LSP, terminal
//!   and file-watcher threads do; reports the latency.
//! - **dialog**: opens a second window while the worker keeps sending; the
//!   main loop must keep handling events, with no nested loop.
//! - **timer**: a 530 ms caret blink runs only while asked for, then stops.
//! - **idle**: with nothing to do, counts how many times the loop wakes in
//!   3 seconds (must be 0).
//!
//! Usage: events [key-seconds]   (default 8)

use std::sync::mpsc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, KeyEvent, Modifiers, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

#[derive(Debug)]
enum Wake {
    /// Sent at, and the phase whose worker sent it.
    Worker(Instant, Phase),
    IdleOver,
}

#[derive(PartialEq, Debug, Clone, Copy)]
enum Phase {
    Keys,
    Waker,
    Dialog,
    Timer,
    Idle,
    Done,
}

/// What LightLine does with a key press: the rule from PR #222, in winit
/// terms. A chord with Ctrl (or Cmd on macOS) is a shortcut, unless Alt is
/// also down and the key typed a character: that's AltGr (Windows, Linux)
/// or Option (macOS) typing text.
fn classify(event: &KeyEvent, modifiers: &Modifiers) -> String {
    let state = modifiers.state();
    let command = if cfg!(target_os = "macos") {
        state.super_key()
    } else {
        state.control_key()
    };
    let printable = event
        .text
        .as_ref()
        .filter(|text| text.chars().all(|c| !c.is_control()))
        .map(|text| text.to_string());
    match printable {
        Some(text) if !command || state.alt_key() => format!("text {text:?}"),
        _ => {
            let mut chord = String::new();
            if state.control_key() {
                chord.push_str("Ctrl+");
            }
            if state.super_key() {
                chord.push_str("Cmd+");
            }
            if state.alt_key() {
                chord.push_str("Alt+");
            }
            if state.shift_key() {
                chord.push_str("Shift+");
            }
            let key = match &event.logical_key {
                Key::Character(c) => c.to_uppercase(),
                Key::Named(named) => format!("{named:?}"),
                Key::Dead(c) => format!("Dead({c:?})"),
                other => format!("{other:?}"),
            };
            format!("shortcut {chord}{key}")
        }
    }
}

struct App {
    proxy: EventLoopProxy<Wake>,
    window: Option<Window>,
    dialog: Option<Window>,
    modifiers: Modifiers,
    phase: Phase,
    phase_started: Instant,
    key_seconds: u64,
    keys: Vec<String>,
    ime: Vec<String>,
    latencies: Vec<(Phase, f64)>,
    idle_causes: Vec<String>,
    worker_events_during_dialog: usize,
    timer_due: Option<Instant>,
    timer_ticks: usize,
    idle_wakeups: usize,
    report: mpsc::Sender<String>,
}

impl App {
    fn enter(&mut self, phase: Phase, event_loop: &ActiveEventLoop) {
        self.phase = phase;
        self.phase_started = Instant::now();
        match phase {
            Phase::Waker => self.start_worker(200, Duration::from_millis(5), Phase::Waker),
            Phase::Dialog => {
                let attributes = Window::default_attributes()
                    .with_title("PortEvents dialog")
                    .with_inner_size(winit::dpi::LogicalSize::new(360.0, 140.0));
                self.dialog = event_loop.create_window(attributes).ok();
                self.start_worker(50, Duration::from_millis(10), Phase::Dialog);
            }
            Phase::Timer => self.timer_due = Some(Instant::now() + Duration::from_millis(530)),
            Phase::Idle => {
                self.timer_due = None;
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    let _ = proxy.send_event(Wake::IdleOver);
                });
            }
            Phase::Done => {
                self.finish();
                event_loop.exit();
            }
            Phase::Keys => {}
        }
    }

    fn start_worker(&self, count: usize, gap: Duration, phase: Phase) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            for _ in 0..count {
                if proxy
                    .send_event(Wake::Worker(Instant::now(), phase))
                    .is_err()
                {
                    break;
                }
                std::thread::sleep(gap);
            }
        });
    }

    fn finish(&mut self) {
        let mut out = format!(
            "### Events on {} {}\n\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        out.push_str(&format!("**Keys** ({} presses):\n\n", self.keys.len()));
        for key in &self.keys {
            out.push_str(&format!("- {key}\n"));
        }
        if !self.ime.is_empty() {
            out.push_str(&format!("\n**IME events:** {}\n", self.ime.join(", ")));
        }
        let spread = |phase: Phase| {
            let mut times: Vec<f64> = self
                .latencies
                .iter()
                .filter(|(from, _)| *from == phase)
                .map(|(_, time)| *time)
                .collect();
            times.sort_by(f64::total_cmp);
            let median = times.get(times.len() / 2).copied().unwrap_or(f64::NAN);
            let worst = times.last().copied().unwrap_or(f64::NAN);
            // The second worst: one slow event when a window opens is
            // the window's cost, not the waker's.
            let next = times.iter().rev().nth(1).copied().unwrap_or(f64::NAN);
            format!("{median:.0} µs / {next:.0} µs / {worst:.0} µs")
        };
        let (median, worst) = (spread(Phase::Waker), spread(Phase::Dialog));
        out.push_str(&format!(
            "\n| Check | Result |\n| --- | --- |\n\
             | Worker wakeups received | {} of 250 |\n\
             | Wakeup latency, median / 2nd worst / worst | {} |\n\
             | Same, while the dialog opens | {} |\n\
             | Dialog worker events handled with the dialog open | {} of 50 |\n\
             | Dialog window opened | {} |\n\
             | Caret timer ticks in its 2 s (expect 3–4) | {} |\n\
             | Loop wakeups in 3 s idle (must be 0) | {} |\n",
            self.latencies.len(),
            median,
            worst,
            self.worker_events_during_dialog,
            if self.dialog.is_some() { "yes" } else { "no" },
            self.timer_ticks,
            self.idle_wakeups,
        ));
        if !self.idle_causes.is_empty() {
            out.push_str(&format!(
                "\nWhat woke the idle loop: {}\n",
                self.idle_causes.join(", ")
            ));
        }
        let _ = self.report.send(out);
    }
}

impl ApplicationHandler<Wake> for App {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if self.phase == Phase::Idle && !matches!(cause, StartCause::Init) {
            self.idle_wakeups += 1;
            let at = self.phase_started.elapsed().as_millis();
            self.idle_causes.push(format!("at {at} ms: {cause:?}"));
        }
        if let StartCause::ResumeTimeReached { .. } = cause {
            if self.phase == Phase::Timer {
                self.timer_ticks += 1;
                self.timer_due = Some(Instant::now() + Duration::from_millis(530));
            }
        }
        let elapsed = self.phase_started.elapsed();
        let next = match self.phase {
            Phase::Keys if elapsed >= Duration::from_secs(self.key_seconds) => Some(Phase::Waker),
            Phase::Waker if elapsed >= Duration::from_secs(2) => Some(Phase::Dialog),
            Phase::Dialog if elapsed >= Duration::from_secs(1) => Some(Phase::Timer),
            Phase::Timer if elapsed >= Duration::from_secs(2) => Some(Phase::Idle),
            _ => None,
        };
        if let Some(next) = next {
            self.enter(next, event_loop);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("PortEvents")
            .with_inner_size(winit::dpi::LogicalSize::new(640.0, 400.0));
        let window = event_loop
            .create_window(attributes)
            .expect("create the window");
        window.set_ime_allowed(true);
        window.focus_window();
        self.window = Some(window);
        println!("READY");
        self.phase_started = Instant::now();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Worker(sent, from) => {
                self.latencies
                    .push((from, sent.elapsed().as_secs_f64() * 1e6));
                if from == Phase::Dialog && self.dialog.is_some() {
                    self.worker_events_during_dialog += 1;
                }
            }
            Wake::IdleOver => {
                // The message that ends the idle window is itself a wakeup.
                self.idle_wakeups = self.idle_wakeups.saturating_sub(1);
                self.enter(Phase::Done, event_loop);
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.phase == Phase::Idle {
            let at = self.phase_started.elapsed().as_millis();
            self.idle_causes.push(format!("at {at} ms: {event:?}"));
        }
        match event {
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers,
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if !matches!(
                    event.logical_key,
                    Key::Named(
                        NamedKey::Control
                            | NamedKey::Alt
                            | NamedKey::Shift
                            | NamedKey::Super
                            | NamedKey::AltGraph
                    )
                ) {
                    self.keys.push(classify(&event, &self.modifiers));
                }
            }
            WindowEvent::Ime(ime) => self.ime.push(match ime {
                Ime::Commit(text) => format!("commit {text:?}"),
                Ime::Preedit(text, _) => format!("preedit {text:?}"),
                other => format!("{other:?}"),
            }),
            WindowEvent::CloseRequested => {
                if self.dialog.as_ref().is_some_and(|dialog| dialog.id() == id) {
                    self.dialog = None;
                } else {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let deadline = match self.phase {
            // Scripted phases check the clock now and then; Timer runs the
            // caret; Idle waits for nothing at all.
            Phase::Keys | Phase::Waker | Phase::Dialog => {
                Some(Instant::now() + Duration::from_millis(100))
            }
            Phase::Timer => self.timer_due,
            Phase::Idle | Phase::Done => None,
        };
        event_loop.set_control_flow(match deadline {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

fn main() {
    let key_seconds = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(8);
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .expect("create the event loop");
    let (report, results) = mpsc::channel();
    let mut app = App {
        proxy: event_loop.create_proxy(),
        window: None,
        dialog: None,
        modifiers: Modifiers::default(),
        phase: Phase::Keys,
        phase_started: Instant::now(),
        key_seconds,
        keys: Vec::new(),
        ime: Vec::new(),
        latencies: Vec::new(),
        worker_events_during_dialog: 0,
        timer_due: None,
        timer_ticks: 0,
        idle_wakeups: 0,
        idle_causes: Vec::new(),
        report,
    };
    event_loop.run_app(&mut app).expect("run the event loop");
    let out = results
        .recv()
        .unwrap_or_else(|_| "No report: the loop ended early.\n".into());
    print!("{out}");
    if let Ok(summary) = std::env::var("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(summary) {
            let _ = writeln!(file, "{out}");
        }
    }
}
