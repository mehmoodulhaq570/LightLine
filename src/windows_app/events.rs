//! What reaches `App` from outside, separate from how a platform reports it:
//! timers that are due, wakes from other threads, and which keys are held.
//!
//! The window layer (`window.rs` on Windows) fills these in as each input
//! message arrives; the handlers in `input.rs` and the rest read them and
//! never ask the operating system. A platform without a "what is held now"
//! query (winit, AppKit) tracks the same state from its modifier events.

use super::*;

/// Ctrl, Shift and Alt as they were when the input being handled arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Modifiers {
    pub(super) ctrl: bool,
    pub(super) shift: bool,
    pub(super) alt: bool,
    /// For a key press with Ctrl and Alt held: whether the keyboard layout
    /// types a character for it. Windows reports AltGr as Ctrl+Alt, so on
    /// German, French or Polish layouts AltGr+Q is `@`, text rather than a
    /// Ctrl+Alt shortcut. False for anything else.
    pub(super) altgr_text: bool,
}

/// What a timer of the window is for. The numbers are its ids on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Timer {
    /// The caret's blink, only while focused.
    Caret = 1,
    /// Colors a worker may have ready.
    Syntax = 2,
    /// The next frame of a crossfade between tabs.
    Crossfade = 3,
    /// The next frame of the side panel opening or closing.
    Sidebar = 5,
    /// The mouse rested on a name.
    Hover = 6,
    /// The next snapshot of the session (`arm_recovery`).
    Recovery = 7,
    /// Changed-line marks, once typing pauses (`schedule_gutter_diff`).
    GutterDiff = 8,
    /// A status message expired (`fresh_status`).
    Status = 9,
    /// A Markdown preview is redrawn.
    Markdown = 10,
    /// Inlay hints are asked for.
    Inlay = 21,
    /// The caret rested: other uses of the name at it.
    Occurrences = 22,
    /// Typing paused: the minimap is drawn anew.
    Minimap = 23,
    /// The next slice of a big file's matches is counted.
    FindCount = 24,
    /// The next frame of the terminal panel opening or closing.
    Terminal = 25,
    /// The next frame of a smooth scroll.
    Glide = 26,
    /// The next frame of a control lighting up.
    HotFade = 27,
    /// TODO markers are counted again.
    Todo = 28,
    /// "Copied" goes back to "Copy".
    AiCopied = 29,
    /// A held-back repaint of the AI chat.
    AiRepaint = 30,
    /// Auto save's delay is over.
    AutoSave = 31,
    /// The next slice of a document is copied to save it.
    SaveCopy = 32,
    /// The next slice of a document is copied for the snapshot.
    RecoveryCopy = 33,
    /// Claude Code has been idle long enough to stop.
    ClaudeIdle = 34,
    /// The mouse rested on a commit.
    GitCard = 35,
    /// The next frame of a popup fading in.
    PopupFade = 36,
}

impl Timer {
    const ALL: [Self; 25] = [
        Self::Caret,
        Self::Syntax,
        Self::Crossfade,
        Self::Sidebar,
        Self::Hover,
        Self::Recovery,
        Self::GutterDiff,
        Self::Status,
        Self::Markdown,
        Self::Inlay,
        Self::Occurrences,
        Self::Minimap,
        Self::FindCount,
        Self::Terminal,
        Self::Glide,
        Self::HotFade,
        Self::Todo,
        Self::AiCopied,
        Self::AiRepaint,
        Self::AutoSave,
        Self::SaveCopy,
        Self::RecoveryCopy,
        Self::ClaudeIdle,
        Self::GitCard,
        Self::PopupFade,
    ];

    pub(super) fn from_id(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|timer| *timer as usize == id)
    }
}

/// Why another thread woke the window. The numbers are the messages'
/// (`WM_APP` + n) on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Wake {
    /// A language server said something.
    Language = 7,
    /// A terminal has output.
    Terminal = 8,
    /// The debugger said something.
    Debugger = 9,
    /// The AI Assistant has an answer, or a part of one.
    Ai = 10,
    /// A worker sent a `WorkerMessage`.
    Worker = 11,
    /// A file on disk changed.
    Watcher = 12,
}

impl Wake {
    const ALL: [Self; 6] = [
        Self::Language,
        Self::Terminal,
        Self::Debugger,
        Self::Ai,
        Self::Worker,
        Self::Watcher,
    ];

    /// The window message it arrives as.
    pub(super) fn message(self) -> u32 {
        WM_APP + self as u32
    }

    pub(super) fn from_message(message: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|wake| wake.message() == message)
    }
}

impl App {
    /// `timer` is due.
    pub(super) fn timer_due(&mut self, hwnd: Win, timer: Timer) {
        match timer {
            Timer::Caret => {
                if self.focused {
                    self.caret_on = !self.caret_on;
                    self.invalidate_blink(hwnd);
                }
            }
            // Redraws whatever new colors arrived.
            Timer::Syntax => self.advance_syntax(hwnd),
            Timer::Crossfade => hwnd.invalidate(),
            Timer::Sidebar => self.advance_sidebar(hwnd),
            Timer::Hover => self.begin_mouse_hover(hwnd),
            Timer::Recovery => {
                hwnd.kill_timer(Timer::Recovery);
                self.recovery_armed.set(false);
                self.recovery_tick();
            }
            Timer::GutterDiff => {
                // Changed-line marks only show in the code panes' gutters, and
                // outside git (or in an untracked file) they rarely change.
                let marks = |app: &App| {
                    app.doc()
                        .path
                        .as_ref()
                        .and_then(|path| app.git_diff_cache.get(path).cloned())
                };
                let before = marks(self);
                self.repaint_only(hwnd, &[], |app| app.start_gutter_diff());
                if marks(self) != before {
                    let panes = self.editor_area(hwnd, false);
                    hwnd.invalidate_rect(&panes);
                }
            }
            Timer::Status => {
                hwnd.kill_timer(Timer::Status);
                hwnd.invalidate();
            }
            Timer::Markdown => {
                hwnd.kill_timer(Timer::Markdown);
                hwnd.invalidate();
            }
            Timer::Inlay => {
                hwnd.kill_timer(Timer::Inlay);
                self.request_inlay_hints();
            }
            Timer::Occurrences => {
                hwnd.kill_timer(Timer::Occurrences);
                self.request_occurrences();
            }
            Timer::Minimap => self.minimap_timer(hwnd),
            Timer::FindCount => self.find_count_timer(hwnd),
            Timer::Terminal => self.advance_terminal(hwnd),
            Timer::Glide => self.advance_glide(hwnd),
            Timer::HotFade => self.advance_hot_fade(hwnd),
            Timer::Todo => self.todo_timer(hwnd),
            Timer::AiCopied => self.ai_copied_done(hwnd),
            Timer::AiRepaint => self.ai_repaint_done(hwnd),
            Timer::AutoSave => self.auto_save_timer(hwnd),
            Timer::SaveCopy => self.save_copy_timer(hwnd),
            Timer::RecoveryCopy => self.recovery_copy_timer(),
            Timer::ClaudeIdle => self.claude_idle_done(hwnd),
            Timer::GitCard => self.git_card_timer(hwnd),
            Timer::PopupFade => self.advance_popup_fade(hwnd),
        }
    }

    /// Another thread has something ready.
    pub(super) fn woken(&mut self, hwnd: Win, wake: Wake) {
        match wake {
            Wake::Language => self.poll_lsp(hwnd),
            Wake::Terminal => self.poll_terminal(hwnd),
            Wake::Debugger => self.poll_debug(hwnd),
            Wake::Ai => self.poll_ai(hwnd),
            Wake::Worker => self.poll_workers(hwnd),
            Wake::Watcher => self.poll_watcher(hwnd),
        }
    }

    /// After every event but a paint or a mouse move. `moves_caret`: a key or
    /// a click.
    pub(super) fn after_event(&mut self, hwnd: Win, moves_caret: bool) {
        // The uses of the name at the caret are looked up again once it
        // rests.
        if moves_caret {
            self.track_caret(hwnd);
            self.check_tag_pair(hwnd);
            self.check_sticky(hwnd);
        }
        // Whatever changed the text, its colors or the view (keys, a reload,
        // a language server's edit, a timer's syntax pass), the minimap is
        // redrawn if what it shows changed.
        self.check_minimap(hwnd);
        self.check_brackets(hwnd);
        self.check_lenses(hwnd);
        self.check_status(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_timer_and_wake_is_told_apart() {
        for timer in Timer::ALL {
            assert_eq!(Timer::from_id(timer as usize), Some(timer));
        }
        for wake in Wake::ALL {
            assert_eq!(Wake::from_message(wake.message()), Some(wake));
        }
        assert_eq!(Timer::from_id(0), None);
        assert_eq!(Wake::from_message(WM_TIMER), None);
    }
}
