//! Dialogs that don't block: asked now, answered later as an event.
//!
//! LightLine's dialogs used to run their own message loop until answered
//! (`show_dialog`), which winit and macOS don't allow. `App::ask` shows the
//! dialog and returns at once. The answer comes back as
//! DIALOG_ANSWER_MESSAGE, and `answered` does what the asking code would
//! have done after the dialog: the `Then`.
//!
//! While a dialog is up, the window handles nothing but its paint and the
//! answer (window.rs), as it did while the old loop held `App`: input is
//! off anyway (the window is disabled), and work that arrives waits in its
//! queue until the dialog closes. Its wake is noted and sent again after
//! the answer (`missed_wake`), and a timer that comes due waits for it too
//! (timers.rs). Dialogs asked meanwhile wait their turn.
//!
//! The system's file dialogs and popup menus take the same turns: `App::pick`
//! and `App::popup` queue one with what to do then, and the window shows it
//! once App is free (`Win::show_asked`).

use super::*;
use dialog::{DialogButton, DialogIcon};

/// What a save that waited for File changed on disk does once it's saved:
/// usually the command that saved, run again (`App::save_then`).
pub(super) type AfterSave = Box<dyn FnOnce(&mut App, Win)>;

/// One dialog to show, and what its answer does.
pub(super) struct Ask {
    pub(super) title: String,
    pub(super) message: String,
    pub(super) icon: DialogIcon,
    pub(super) buttons: &'static [DialogButton],
    pub(super) then: Then,
}

/// What a file dialog's answer does.
type AfterPick = Box<dyn FnOnce(&mut App, Win, Vec<PathBuf>)>;
/// What a popup menu's does.
type AfterChoice = Box<dyn FnOnce(&mut App, Win, usize)>;

/// What waits its turn to be shown.
pub(super) enum Question {
    /// One of LightLine's own dialogs.
    Dialog(Ask),
    /// A file dialog or menu of the system's.
    System(Show, Then),
}

impl Question {
    pub(super) fn then(&mut self) -> &mut Then {
        match self {
            Self::Dialog(ask) => &mut ask.then,
            Self::System(_, then) => then,
        }
    }
}

/// What happens once a dialog is answered. Each is what the code that
/// asked used to do after the old blocking dialog returned.
pub(super) enum Then {
    /// A notice: nothing more.
    Nothing,
    /// A file dialog: runs with the files or folder picked, never none.
    Picked(AfterPick),
    /// A popup menu: runs with the id chosen, if one was.
    Chosen(AfterChoice),
    /// A notice after which the window is refreshed (`App::error`).
    Refresh,
    /// Delete File or Folder: deletes it on Delete.
    DeleteEntry { path: PathBuf, is_dir: bool },
    /// Replace All: replaces in `files` on Replace.
    ReplaceAll {
        request: super::replace_in_files::ReplaceRequest,
        files: Vec<String>,
    },
    /// AI: Delete All Chats: deletes them under this folder on Delete All.
    DeleteAllChats(PathBuf),
    /// The language server's status: restarts it on Restart.
    RestartServer,
    /// Update Available: downloads it, or opens its page.
    Update(lightline::updates::Release),
    /// A Git confirmation (Discard, Stage with conflicts): runs the write on Yes.
    GitWrite(GitAction),
    /// Commit with nothing staged: on Yes, stages everything, then commits
    /// once the stage has landed.
    StageAndCommit,
    /// Set up Python support, for these workspaces: downloads Pyright on
    /// Download, or turns Python support off in them.
    Pyright(Vec<PathBuf>),
    /// File changed (or deleted) on disk while saving document `doc` to
    /// `path`: writes it on Overwrite, then runs `after`.
    SaveOverDisk {
        doc: u64,
        path: PathBuf,
        save_as: bool,
        format: bool,
        background: bool,
        after: Option<AfterSave>,
    },
    /// Save changes? before closing the tab at `index`, which shows the
    /// document with this id.
    CloseTab { index: usize, doc: u64 },
    /// Save changes? for the tab at `index` while closing the window or
    /// the workspace; `discarded` are the tabs answered No so far.
    Closing {
        closing: Closing,
        index: usize,
        discarded: Vec<usize>,
    },
    /// Send a secrets file? (AI Assistant): sends the question on Send.
    SendQuestion {
        question: String,
        context: Option<super::ai_chat::AiContext>,
        added: bool,
    },
    /// Recover unsaved work, at startup: opens the session with or without
    /// it, then the file or folder LightLine was started with.
    Recover {
        session: Box<lightline::workflow::Session>,
        arg: Option<PathBuf>,
    },
    /// Removing an extension whose servers LightLine downloaded programs
    /// for: removes it, and those programs too on Delete.
    Uninstall(String),
    /// A language server or checker download: starts it on Download.
    Download {
        release: lightline::extensions::tool_download::Release,
        download: super::server_setup::DownloadFor,
        not_now: Option<String>,
    },
}

impl App {
    /// Shows `ask` now, or after the dialogs already waiting.
    pub(super) fn ask(&mut self, hwnd: Win, ask: Ask) {
        self.question(hwnd, Question::Dialog(ask));
    }

    fn question(&mut self, hwnd: Win, question: Question) {
        self.asks.push_back(question);
        if self.asking.is_none() {
            self.ask_next(hwnd);
        }
    }

    /// Shows a file dialog, now or after what already waits. `then` runs with
    /// what was picked, and not when it was cancelled.
    pub(super) fn pick(
        &mut self,
        hwnd: Win,
        pick: Pick,
        then: impl FnOnce(&mut App, Win, Vec<PathBuf>) + 'static,
    ) {
        let then = Then::Picked(Box::new(then));
        self.question(hwnd, Question::System(Show::Pick(pick), then));
    }

    /// `pick` for a dialog that answers with one path.
    pub(super) fn pick_one(
        &mut self,
        hwnd: Win,
        pick: Pick,
        then: impl FnOnce(&mut App, Win, PathBuf) + 'static,
    ) {
        self.pick(hwnd, pick, |app, hwnd, mut paths| {
            if let Some(path) = paths.pop() {
                then(app, hwnd, path);
            }
        });
    }

    /// Shows a popup menu. `then` runs with the chosen item's id, and not
    /// when the menu was closed without one.
    pub(super) fn popup(
        &mut self,
        hwnd: Win,
        popup: Popup,
        then: impl FnOnce(&mut App, Win, usize) + 'static,
    ) {
        let then = Then::Chosen(Box::new(then));
        self.question(hwnd, Question::System(Show::Popup(popup), then));
    }

    /// Whether a dialog is up; the window then waits for its answer.
    pub(super) fn awaiting_answer(&self) -> bool {
        self.asking.is_some()
    }

    fn ask_next(&mut self, hwnd: Win) {
        while let Some(question) = self.asks.pop_front() {
            let ask = match question {
                Question::Dialog(ask) => ask,
                Question::System(show, then) => {
                    self.close_confirmed = false;
                    self.asking = Some(then);
                    self.to_show = Some(show);
                    hwnd.show_asked();
                    return;
                }
            };
            if dialog::open_dialog(hwnd, &ask.title, &ask.message, ask.icon, ask.buttons) {
                // A confirmed close that hasn't happened yet waits for no
                // dialog: closing again asks again.
                self.close_confirmed = false;
                self.asking = Some(ask.then);
                return;
            }
            // No window could be made: answered as if closed, as before.
            let answer = dialog::fallback(ask.buttons);
            self.then(hwnd, ask.then, answer);
        }
    }

    /// The file dialog or menu to show now, given once.
    pub(super) fn take_show(&mut self) -> Option<Show> {
        self.to_show.take()
    }

    /// The file dialog or menu that was up is done.
    pub(super) fn shown(&mut self, hwnd: Win, shown: Shown) {
        match (self.asking.take(), shown) {
            (Some(Then::Picked(then)), Shown::Picked(paths)) if !paths.is_empty() => {
                then(self, hwnd, paths);
                hwnd.invalidate();
            }
            (Some(Then::Chosen(then)), Shown::Chosen(Some(id))) => {
                then(self, hwnd, id);
                hwnd.invalidate();
            }
            _ => {}
        }
        self.after_answer(hwnd);
    }

    /// The dialog that was up has been answered with button id `answer`.
    pub(super) fn answered(&mut self, hwnd: Win, answer: isize) {
        if let Some(then) = self.asking.take() {
            self.then(hwnd, then, answer);
        }
        self.after_answer(hwnd);
    }

    // Shows what waits next or, with nothing left, catches up with what came
    // meanwhile.
    fn after_answer(&mut self, hwnd: Win) {
        if self.asking.is_none() {
            self.ask_next(hwnd);
        }
        if self.asking.is_none() {
            let waker = hwnd.waker();
            for wake in std::mem::take(&mut self.missed_wakes) {
                waker.wake(wake);
            }
            // The window's focus messages went unhandled meanwhile too, so
            // `focused` can be out of date either way.
            match (self.focused, hwnd.has_keyboard()) {
                (false, true) => self.focus_gained(hwnd),
                (true, false) => self.focus_lost(hwnd),
                _ => {}
            }
            hwnd.resume_timers();
        }
    }

    /// The window has the keyboard: the caret shows and blinks.
    pub(super) fn focus_gained(&mut self, hwnd: Win) {
        accessibility::focus_changed(true);
        self.focused = true;
        self.caret_on = true;
        hwnd.set_timer(Timer::Caret, 530);
        // Focus shows in more than the caret, so all of it is redrawn.
        hwnd.invalidate();

        self.poll_watcher(hwnd);
        self.recovery_tick();
        // Coming back to the window is when an outside commit, pull or
        // branch switch is most likely to have happened.
        self.refresh_git();
    }

    /// Another window took the keyboard.
    pub(super) fn focus_lost(&mut self, hwnd: Win) {
        accessibility::focus_changed(false);
        self.focused = false;
        self.cancel_pending_chord(hwnd);
        self.dismiss_editor_context(hwnd);
        self.dismiss_more_menu(hwnd);
        self.menu_bar_focus_lost(hwnd);
        hwnd.kill_timer(Timer::Caret);
        hwnd.invalidate();
    }

    /// `wake` arrived while a dialog was up.
    pub(super) fn missed_wake(&mut self, wake: Wake) {
        if !self.missed_wakes.contains(&wake) {
            self.missed_wakes.push(wake);
        }
    }

    fn then(&mut self, hwnd: Win, then: Then, answer: isize) {
        match then {
            // Files and menu items come to `shown` instead.
            Then::Nothing | Then::Picked(_) | Then::Chosen(_) => {}
            Then::Refresh => self.refresh(hwnd),
            Then::DeleteEntry { path, is_dir } => {
                if answer == dialog::DLG_OK {
                    self.delete_entry_confirmed(hwnd, &path, is_dir);
                }
            }
            Then::ReplaceAll { request, files } => {
                self.replace_all_answered(hwnd, answer, request, files)
            }
            Then::DeleteAllChats(base) => {
                if answer == dialog::DLG_YES {
                    self.ai_delete_all_chats_confirmed(hwnd, &base);
                }
            }
            Then::RestartServer => {
                if answer == dialog::DLG_YES {
                    self.restart_language_server(hwnd);
                }
            }
            Then::Update(release) => self.update_answered(hwnd, answer, release),
            Then::GitWrite(action) => {
                if answer == dialog::DLG_YES {
                    self.git_write(hwnd, action);
                }
            }
            Then::SaveOverDisk {
                doc,
                path,
                save_as,
                format,
                background,
                after,
            } => self.save_over_disk_answered(
                hwnd,
                answer,
                doc,
                path,
                (save_as, format, background),
                after,
            ),
            Then::Closing {
                closing,
                index,
                discarded,
            } => self.closing_answered(hwnd, answer, closing, index, discarded),
            Then::CloseTab { index, doc } => self.close_tab_answered(hwnd, answer, index, doc),
            Then::SendQuestion {
                question,
                context,
                added,
            } => self.ai_secrets_answered(hwnd, answer, question, context, added),
            Then::Recover { session, arg } => self.recover_answered(hwnd, answer, *session, arg),
            Then::Uninstall(id) => self.uninstall_extension(hwnd, &id, answer == dialog::DLG_YES),
            Then::Pyright(roots) => self.pyright_answered(hwnd, answer, roots),
            Then::Download {
                release,
                download,
                not_now,
            } => self.download_answered(hwnd, answer, release, download, not_now),
            Then::StageAndCommit => {
                if answer == dialog::DLG_YES {
                    self.stage_all_and_commit(hwnd);
                }
            }
        }
    }
}
