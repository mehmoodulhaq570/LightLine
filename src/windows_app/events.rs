//! What reaches `App` from outside, separate from how a platform reports it:
//! timers that are due, wakes from other threads, keys, and changes of the
//! window (the mouse is in mouse.rs).
//!
//! The window layer (`window.rs` on Windows) fills these in as each input
//! message arrives; the handlers in `input.rs` and the rest read them and
//! never ask the operating system. A platform without a "what is held now"
//! query (winit, AppKit) tracks the same state from its modifier events.

use super::*;

/// Ctrl, Shift and Alt as they were when the input being handled arrived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Modifiers {
    /// The key of LightLine's shortcuts: Command on macOS.
    pub(super) ctrl: bool,
    pub(super) shift: bool,
    pub(super) alt: bool,
    /// The key that says Control, which is the shell's in the terminal. Only
    /// on macOS is it another one than `ctrl`.
    pub(super) control: bool,
    /// For a key press with Ctrl and Alt held: whether the keyboard layout
    /// types a character for it. Windows reports AltGr as Ctrl+Alt, so on
    /// German, French or Polish layouts AltGr+Q is `@`, text rather than a
    /// Ctrl+Alt shortcut. False for anything else.
    pub(super) altgr_text: bool,
}

/// The text a key press makes that isn't to be typed, since what the key did
/// is all it was for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum EatenText {
    #[default]
    None,
    /// This character: Enter's or Tab's.
    Only(u16),
    /// Whatever it is (a two-step shortcut's keys, keybindings.rs).
    All,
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

#[cfg(windows)]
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

/// Where the numbers of LightLine's own window messages begin (`WM_APP`).
#[cfg(windows)]
pub(super) const APP_MESSAGE: u32 = 0x8000;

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

#[cfg(windows)]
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
        APP_MESSAGE + self as u32
    }

    pub(super) fn from_message(message: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|wake| wake.message() == message)
    }
}

impl App {
    /// The window is shown: opens the last session, or what LightLine was
    /// started with.
    pub(super) fn start(&mut self, hwnd: Win) {
        let started_with = session::start_argument(std::env::args_os(), cfg!(target_os = "macos"));
        self.start_session(hwnd, started_with);
        // No shell starts here: launching PowerShell (and its profile) on every
        // start cost startup time, hid the Welcome screen and took keyboard
        // focus from the editor. Ctrl+` starts the first terminal on demand.
        // Reported only now: opening the startup file or session sets its own
        // status, which would otherwise replace this straight away.
        if let Err(error) = lightline::settings::Settings::try_load() {
            self.status = error;
        }
        self.load_keybindings_at_start();
    }

    /// `timer` is due. While a dialog is up it goes on after it.
    pub(super) fn timer_due(&mut self, hwnd: Win, timer: Timer) {
        if self.awaiting_answer() {
            hwnd.pause_timer(timer);
            return;
        }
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

    /// Another thread has something ready. While a dialog is up it waits: the
    /// window is woken again after the answer.
    pub(super) fn woken(&mut self, hwnd: Win, wake: Wake) {
        if self.awaiting_answer() {
            self.missed_wake(wake);
            return;
        }
        match wake {
            Wake::Language => self.poll_lsp(hwnd),
            Wake::Terminal => self.poll_terminal(hwnd),
            Wake::Debugger => self.poll_debug(hwnd),
            Wake::Ai => self.poll_ai(hwnd),
            Wake::Worker => self.poll_workers(hwnd),
            Wake::Watcher => self.poll_watcher(hwnd),
        }
    }

    /// A key was pressed, without Alt. Whether LightLine took it. Its text, if
    /// it makes any, comes to `typed` either way.
    pub(super) fn key_pressed(&mut self, hwnd: Win, key: u32) -> bool {
        self.finish_popup_fade(hwnd);
        self.menu_alt_interrupted();
        // The commit card would be drawn over by the editor's fast paint.
        self.hide_git_card(hwnd);
        let handled = self.key(hwnd, key);
        // The editor inserts newlines and tabs from the text keys make. When
        // a handler took Enter or Tab instead (running a palette command,
        // accepting a completion, confirming an Explorer rename), that text
        // must not reach the editor as an extra newline or tab.
        self.eaten_text = if !handled {
            EatenText::None
        } else if self.take_chord_char() {
            EatenText::All
        } else if key == VK_RETURN as u32 {
            EatenText::Only(13)
        } else if key == VK_TAB as u32 {
            EatenText::Only(9)
        } else {
            EatenText::None
        };
        handled
    }

    /// A key was pressed with Alt held, F10, or Alt itself. Whether LightLine
    /// took it; the rest (Alt+F4, Alt+Space) keeps the system's own meaning.
    pub(super) fn alt_key_pressed(&mut self, hwnd: Win, key: u32, repeat: bool) -> bool {
        self.finish_popup_fade(hwnd);
        let shift = self.modifiers.shift;
        if key != VK_MENU as u32 {
            self.menu_alt_interrupted();
        }
        // The menu bar (menu_bar.rs): Alt held underlines the access letters
        // (not again on auto-repeat), Alt+F, Alt+E... open menus.
        if key == VK_MENU as u32 {
            if shift || self.modifiers.control {
                // Shift+Alt switches the keyboard's layout on many desktops.
                self.menu_alt_interrupted();
            } else if !repeat {
                self.menu_alt_down(hwnd);
            }
        } else if self.has_keybinding(key) {
            // keybindings.json: beats the menus' Alt+F, Alt+E...
            let handled = self.key(hwnd, key);
            // The text of Alt keys isn't typed anyway.
            self.take_chord_char();
            if handled {
                return true;
            }
        } else if self.menu_bar_alt_key(hwnd, key, shift) {
            return true;
        }
        let routed = key == VK_F10 as u32
            // Shift+Alt+F (Format Document), Shift+Alt+O (Organize Imports),
            // Shift+Alt+H (Show Incoming Calls).
            || (shift && matches!(key, 0x46 | 0x48 | 0x4F))
            // Alt+Enter: Replace All in the find box.
            || (key == VK_RETURN as u32 && self.find_mode)
            // Alt+C, Alt+W, Alt+R: the find box's and Search panel's toggles.
            || ((self.find_mode || self.search_input)
                && !shift
                && matches!(key, 0x43 | 0x57 | 0x52))
            // Alt+Z: toggle word wrap, as in VS Code.
            || (key == 0x5A && !shift && !self.terminal_focus)
            // Alt+\: inline AI completion
            || ((key == VK_OEM_5 as u32 || key == 0xDC) && !shift && !self.terminal_focus)
            || (self.terminal_focus
                && key != VK_F4 as u32
                && key != VK_SPACE as u32
                && key != VK_MENU as u32);
        routed && self.key(hwnd, key)
    }

    /// A key made text: one UTF-16 unit of it.
    pub(super) fn typed(&mut self, hwnd: Win, unit: u16) {
        self.finish_popup_fade(hwnd);
        let eaten = match std::mem::take(&mut self.eaten_text) {
            EatenText::None => false,
            EatenText::Only(eaten) => eaten == unit,
            EatenText::All => true,
        };
        if !eaten {
            self.character(hwnd, unit);
        }
    }

    /// The window has another size.
    pub(super) fn resized(&mut self, hwnd: Win) {
        self.keep_cursor_visible(hwnd);
        let count = self.visible_tab_count(hwnd);
        if self.active >= self.tab_first + count {
            self.tab_first = self.active + 1 - count;
        }
        self.resize_terminal_to_fit(hwnd);
    }

    /// The window is on a screen of another scale.
    pub(super) fn scale_changed(&mut self, hwnd: Win, dpi: u32) {
        self.set_dpi(dpi);
        self.transition = None;
        hwnd.kill_timer(Timer::Crossfade);
    }

    /// Whether `point` is where the title bar drags the window.
    pub(super) fn on_title_bar(&self, hwnd: Win, point: Point) -> bool {
        let rect = hwnd.client_rect();
        let controls_left = rect.right - self.scale(self.title_buttons_width(0));
        // Between and around the system's buttons, which take their clicks.
        let system = (0..self.title_left()).contains(&point.x);
        let command = self.command_center_rect(hwnd);
        let over_command = point.x >= command.left
            && point.x < command.right
            && point.y >= command.top
            && point.y < command.bottom;
        point.y >= 0
            && point.y < self.chrome_top()
            && (system || point.x >= self.menu_bar_right(hwnd))
            && point.x < controls_left
            && !over_command
    }

    /// Another program is being activated, not one of LightLine's own dialogs
    /// or popups.
    pub(super) fn left_for_another_program(&mut self, hwnd: Win) {
        self.auto_save_on_focus_change(hwnd, AutoSaveReason::WindowSwitch);
    }

    /// The window was asked to close. Whether it may now: everything is
    /// saved, or the user said not to. Otherwise a dialog asks first.
    pub(super) fn close_asked(&mut self, hwnd: Win) -> bool {
        if !std::mem::take(&mut self.close_confirmed)
            && !self.can_close_window(hwnd, Closing::Window)
        {
            return false;
        }
        if !self.flush_session(hwnd) {
            return false;
        }
        self.stop_terminal_for_close();
        true
    }

    /// The system ends LightLine without asking (a shutdown, `kill`): unsaved
    /// work is kept for the next start.
    #[cfg(not(windows))]
    pub(super) fn end_now(&mut self) {
        if let Err(error) = self.save_recovery_now() {
            eprintln!("LightLine: could not keep unsaved work: {error}");
        }
        self.stop_terminal_for_close();
    }

    /// More fonts are there than at the start: everything is measured and
    /// drawn again.
    #[cfg(not(windows))]
    pub(super) fn fonts_changed(&mut self, hwnd: Win) {
        self.set_metrics(self.dpi, self.zoom);
        // Kept by font, and the fonts are the same ones with more in them.
        self.prefix_widths.borrow_mut().clear();
        *self.menu_title_widths.borrow_mut() = None;
        for tab in &self.tabs {
            if let Some(preview) = &tab.markdown {
                preview.relayout();
            }
        }
        self.keep_cursor_visible(hwnd);
        hwnd.invalidate();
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

#[cfg(all(test, windows))]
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
        assert_eq!(Wake::from_message(APP_MESSAGE), None);
    }
}
