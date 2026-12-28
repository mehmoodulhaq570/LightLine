//! Debug builds only: what CI's screenshot check (tools/screenshot_check.py)
//! needs, besides the shot itself (`scroll_blit::shot_for_test`), to draw the
//! same pixels in every run: a way to ask whether anything is still coming,
//! terminals with fixed text instead of a live shell's, a display scale the
//! runner doesn't have, and the Welcome page's start time held still. Nothing
//! here is compiled into a release build.
//!
//! The check compares a PR with its base, which may lack what a PR adds here,
//! so SETUP_MESSAGE says how much this build knows (`HOOKS`). Raise it with
//! each new hook, and give the views that need it that number in the script.

use super::server_health::ServerPhase;
use super::*;
use lightline::terminal::TerminalModel;
use std::sync::atomic::AtomicUsize;

/// WPARAM is what to do, one of the constants below.
pub(super) const SETUP_MESSAGE: u32 = WM_APP + 94;

/// Answers `HOOKS`.
const ASK_HOOKS: WPARAM = 0;
/// Shows the fixed terminals.
const SHOW_TERMINALS: WPARAM = 1;
/// Drops the status bar's message, which would go by itself after 5 s, and
/// answers 1 while something that will change what's drawn is running, else 0.
const SETTLE: WPARAM = 2;
/// Shows a status bar message.
const SHOW_MESSAGE: WPARAM = 3;
/// Posted after other messages: counts itself once it's handled, so they are.
const MARK: WPARAM = 4;
/// Answers how many `MARK`s were handled.
const ASK_MARKS: WPARAM = 5;

/// 1: everything in this file, and SHOT_MESSAGE to a dialog.
const HOOKS: LRESULT = 1;

/// Handles SETUP_MESSAGE.
pub(super) fn setup(app: &mut App, hwnd: Win, what: WPARAM) -> LRESULT {
    static MARKS: AtomicUsize = AtomicUsize::new(0);
    match what {
        ASK_HOOKS => HOOKS,
        SHOW_TERMINALS => {
            app.show_fixed_terminals(hwnd);
            1
        }
        SETTLE => {
            app.status.clear();
            LRESULT::from(app.still_changing())
        }
        SHOW_MESSAGE => {
            app.say("Could not save notes.txt: the disk is full");
            1
        }
        MARK => {
            MARKS.fetch_add(1, Ordering::Relaxed);
            1
        }
        ASK_MARKS => MARKS.load(Ordering::Relaxed) as LRESULT,
        _ => 0,
    }
}

/// Whether the screenshot check started this process.
pub(super) fn checking() -> bool {
    std::env::var_os("LIGHTLINE_SHOT_PATH").is_some()
}

/// The display scale to use instead of the screen's (LIGHTLINE_SHOT_DPI; 144
/// is 150%).
pub(super) fn test_dpi() -> Option<u32> {
    std::env::var("LIGHTLINE_SHOT_DPI").ok()?.parse().ok()
}

/// Writes `bitmap` to `$LIGHTLINE_SHOT_PATH.<number>.raw`: width and height
/// as two little-endian u32, then BGRX pixels. Answers width << 16 | height,
/// or -1.
pub(super) fn write_shot(bitmap: HBITMAP, width: i32, height: i32, number: WPARAM) -> LRESULT {
    let Some(path) = std::env::var_os("LIGHTLINE_SHOT_PATH") else {
        return -1;
    };
    let mut bits = vec![0u32; (width * height) as usize];
    let size = (bits.len() * 4) as i32;
    if unsafe { GetBitmapBits(bitmap, size, bits.as_mut_ptr().cast()) } != size {
        return -1;
    }
    let mut file = Vec::with_capacity(8 + bits.len() * 4);
    file.extend_from_slice(&(width as u32).to_le_bytes());
    file.extend_from_slice(&(height as u32).to_le_bytes());
    file.extend(bits.iter().flat_map(|pixel| pixel.to_le_bytes()));
    let target = format!("{}.{number}.raw", path.to_string_lossy());
    if std::fs::write(target, file).is_err() {
        return -1;
    }
    ((width as LRESULT) << 16) | height as LRESULT
}

/// What the first fixed shell shows: the 16 colors, the 256-color ramp, true
/// color, each text style, Powerline shapes, a private-use symbol, and wide
/// and box-drawing characters.
fn shell_text() -> String {
    let mut text = String::from(
        "\x1b[32mdemo@lightline\x1b[0m \x1b[33m~/ws\x1b[0m \x1b[36m(main)\x1b[0m\r\n\
         $ ls\r\n\
         \x1b[1;34msrc\x1b[0m  README.md  \x1b[1;32mrun.sh\x1b[0m  \x1b[31mmissing\x1b[0m\r\n",
    );
    for index in 0..16 {
        text += &format!("\x1b[48;5;{index}m  ");
    }
    for index in (232..256).step_by(3) {
        text += &format!("\x1b[48;5;{index}m ");
    }
    text += "\x1b[48;2;200;80;160m rgb \x1b[0m\r\n\
             \x1b[1mbold\x1b[0m \x1b[2;35mdim\x1b[0m \x1b[3mitalic\x1b[0m \
             \x1b[4munderline\x1b[0m \x1b[7minverse\x1b[0m\r\n\
             \x1b[44;37m \u{e0a0} main \x1b[0;34m\u{e0b0}\x1b[0m \x1b[35m\u{e0b6}\x1b[45;37mpill\
             \x1b[0;35m\u{e0b4}\x1b[0m \u{65e5}\u{672c}\u{8a9e} \u{256d}\u{2500}\u{2500}\u{256e}\r\n\
             $ ";
    text
}

fn fixed_snapshot(id: u64, kind: SessionKind, text: &str, status: SessionStatus) -> Arc<Snapshot> {
    let mut model = TerminalModel::new(TerminalSize {
        rows: 8,
        columns: 80,
    });
    model.process(text.as_bytes());
    Arc::new(model.snapshot(SessionId(id), kind, 1, status, 0))
}

impl App {
    /// Whether an animation, a worker or a starting language server will
    /// still change what's drawn. Timers up to half a second long aren't
    /// known here; the check sees those as shots that differ.
    fn still_changing(&self) -> bool {
        let tab = self.tab();
        let parsing = tab
            .syntax
            .as_ref()
            .is_some_and(|syntax| !syntax.colored(&tab.document));
        let commit_files = self
            .git_open_commit
            .as_deref()
            .is_some_and(|oid| self.git_commits.files(oid).is_none());
        let diff = self.review_file.is_some() && self.diff_rows.is_empty();
        let moving = self.transition.is_some()
            || self.sidebar_started.is_some()
            || self.terminal_anim.is_some()
            || self.popup_fade.is_some()
            || self.scroll_glide.is_some();
        let loading = self.quick_loading
            || self.review_loading
            || self.git_busy
            || self.gutter_request.is_some()
            || self.find_counting.is_some()
            || self.minimap_waiting.get().is_some()
            || self.ai.history_loading
            || !self.blame_requests.is_empty()
            || !self.directory_requests.is_empty();
        let starting = self
            .server_health
            .values()
            .any(|health| matches!(health.phase, ServerPhase::Starting(_)));
        parsing || commit_files || diff || moving || loading || starting
    }

    /// The bottom panel with two shells that no process is behind, the first
    /// one open and the second ended, and a finished run in Output.
    fn show_fixed_terminals(&mut self, hwnd: Win) {
        let shells = [
            (ShellKind::GitBash, shell_text(), SessionStatus::Running),
            (
                ShellKind::CommandPrompt,
                "C:\\ws>exit 3\r\n".to_owned(),
                SessionStatus::Exited { code: 3 },
            ),
        ];
        self.terminals = shells
            .into_iter()
            .enumerate()
            .map(|(index, (shell_kind, text, status))| {
                // Counted down from the end, where no real session gets to.
                let id = u64::MAX - index as u64;
                TerminalPane {
                    title: (index + 1).to_string(),
                    custom_title: false,
                    service: TerminalService::new(|| {}),
                    id: SessionId(id),
                    snapshot: Some(fixed_snapshot(id, SessionKind::Shell, &text, status)),
                    applied_size: None,
                    shell_kind,
                }
            })
            .collect();
        self.run_label = Some("main.py".into());
        self.run_snapshot = Some(fixed_snapshot(
            u64::MAX - 2,
            SessionKind::ManagedRun,
            "Reading 3 files\r\n\x1b[33mwarning:\x1b[0m one was empty\r\nTotal: 42\r\n",
            SessionStatus::Exited { code: 1 },
        ));
        self.welcome = false;
        self.terminal_visible = true;
        self.terminal_tab = TerminalTab::Terminal;
        self.terminal_active = 0;
        self.terminal_focus = true;
        hwnd.invalidate();
    }
}
