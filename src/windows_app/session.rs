use super::*;

/// A document with more lines than this has its text copied for a session
/// snapshot this many lines at a time, a slice per tick of
/// Timer::RecoveryCopy, so typing never waits for the whole copy.
pub(super) const RECOVERY_COPY_LINES: usize = 50_000;

type RecoveryTabKey = (Option<PathBuf>, u64, bool, bool, bool, [EditorView; 2]);

#[derive(PartialEq, Eq)]
pub(super) struct RecoveryKey {
    root: Option<PathBuf>,
    active: usize,
    ai_width: Option<i32>,
    tabs: Vec<RecoveryTabKey>,
}

/// The file or folder LightLine was started with. Finder on an old macOS (`mac`)
/// names the process first: `-psn_0_12345`.
pub(super) fn start_argument(
    arguments: impl Iterator<Item = std::ffi::OsString>,
    mac: bool,
) -> Option<PathBuf> {
    let of_finder =
        |argument: &std::ffi::OsString| mac && argument.as_encoded_bytes().starts_with(b"-psn_");
    arguments
        .skip(1)
        .find(|argument| !of_finder(argument))
        .map(PathBuf::from)
}

impl App {
    fn recovery_key(&self) -> RecoveryKey {
        RecoveryKey {
            root: self.workspace_root.clone(),
            active: self.active,
            ai_width: self.ai_user_width,
            tabs: self
                .tabs
                .iter()
                .map(|tab| {
                    (
                        tab.document.path.clone(),
                        if tab.keeps_recovery_text() {
                            tab.snapshot_serial()
                        } else {
                            tab.document.change_serial()
                        },
                        tab.document.is_dirty(),
                        tab.unloaded,
                        tab.read_only(),
                        tab.views.clone(),
                    )
                })
                .collect(),
        }
    }
    // Snapshot tabs and unsaved text; previews and the empty stand-in are
    // excluded. `exact` copies every text as it is now; otherwise a large
    // document's last copy may be used (see `Tab::snapshot_text`).
    fn capture_session(&self, exact: bool) -> workflow::Session {
        let to_view = |view: &EditorView| workflow::SessionView {
            cursor: (view.cursor.line, view.cursor.byte),
            anchor: view.selection_anchor.map(|pos| (pos.line, pos.byte)),
            first_line: view.first_line,
        };
        let mut tabs = Vec::new();
        let mut active = 0;
        for (index, tab) in self.tabs.iter().enumerate() {
            if tab.is_placeholder() || (tab.read_only() && tab.document.path.is_none()) {
                continue;
            }
            let path = tab.document.path.clone();
            if path.is_none()
                && !tab.document.is_dirty()
                && tab.document.line_count() == 1
                && tab.document.line(0).is_empty()
            {
                continue;
            }
            let recovery = tab.keeps_recovery_text().then(|| {
                if exact {
                    tab.recovery_text()
                } else {
                    tab.snapshot_text()
                }
            });
            if index == self.active {
                active = tabs.len();
            }
            let views = [to_view(&tab.views[0]), to_view(&tab.views[1])];
            tabs.push(workflow::SessionTab {
                path,
                recovery,
                stamp: tab.document.recovery_stamp(),
                views,
            });
        }
        workflow::Session {
            root: self.workspace_root.clone(),
            active,
            tabs,
            ai_width: self.ai_user_width.map(|width| width as u32),
        }
    }

    // Writes a snapshot now and waits for it, without dialogs: for the crash
    // handler, which can't show LightLine's own UI.
    pub(super) fn save_recovery_now(&self) -> Result<(), String> {
        // The work on disk is still being offered or opened, and the editor
        // is empty: what is there stays.
        if self.restoring {
            return Ok(());
        }
        workflow::queue_session(self.capture_session(true), true)
    }

    // Queues a snapshot if anything it records changed; true if one was.
    pub(super) fn save_session(&self) -> bool {
        if self.restoring {
            return false;
        }
        let key = self.recovery_key();
        if self.recovery_key.borrow().as_ref() == Some(&key) {
            return false;
        }
        if workflow::queue_session(self.capture_session(false), false).is_ok() {
            *self.recovery_key.borrow_mut() = Some(key);
            return true;
        }
        false
    }

    // Takes a snapshot five seconds from now unless one is already due.
    // Called on every paint, since whatever a snapshot records (text, caret,
    // scroll, tabs) is drawn when it changes; an idle window then sets no
    // timer at all.
    pub(super) fn arm_recovery(&self) {
        if !self.recovery_armed.replace(true) {
            self.hwnd.set_timer(Timer::Recovery, 5000);
        }
    }

    pub(super) fn flush_session(&mut self, hwnd: Win) -> bool {
        match workflow::queue_session(self.capture_session(true), true) {
            Ok(()) => true,
            Err(error) => {
                self.error(hwnd, &format!("Could not write session recovery: {error}"));
                false
            }
        }
    }

    pub(super) fn recovery_tick(&mut self) {
        if let Some(error) = workflow::take_session_error() {
            self.status = format!("Session recovery failed: {error}");
            *self.recovery_key.borrow_mut() = None;
            self.hwnd.invalidate();
        }
        // Still copying the last tick's texts.
        if !self.recovery_copies.is_empty() {
            return;
        }
        // Large documents whose text changed since their last copy are
        // copied in slices first; the snapshot is queued once that's done.
        self.recovery_copies = self
            .tabs
            .iter()
            .filter(|tab| tab.needs_recovery_copy())
            .map(|tab| tab.document.id())
            .collect();
        if !self.recovery_copies.is_empty() {
            self.hwnd.set_timer(Timer::RecoveryCopy, timers::SOONEST_MS);
            return;
        }
        self.queue_recovery();
    }

    // Queues a snapshot, and looks again shortly after a write, to report it
    // if it failed.
    fn queue_recovery(&mut self) {
        if self.save_session() {
            self.arm_recovery();
        }
    }

    /// Timer::RecoveryCopy: copies the next slice of the first document in
    /// `recovery_copies`; once none is left, queues the snapshot.
    pub(super) fn recovery_copy_timer(&mut self) {
        while let Some(&doc_id) = self.recovery_copies.first() {
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.document.id() == doc_id) else {
                // Closed meanwhile.
                self.recovery_copies.remove(0);
                continue;
            };
            if tab.document.text_copy_serial().is_none() {
                tab.document.start_text_copy();
            }
            if !tab.document.continue_text_copy(RECOVERY_COPY_LINES) {
                return;
            }
            if let Some((serial, parts)) = tab.document.take_text_copy() {
                *tab.recovery_cache.borrow_mut() =
                    Some(((doc_id, serial), workflow::RecoveryText::from_parts(parts)));
            }
            self.recovery_copies.remove(0);
            return;
        }
        self.hwnd.kill_timer(Timer::RecoveryCopy);
        self.queue_recovery();
    }

    /// At startup: reopens the last session, or opens `arg` (the file or
    /// folder LightLine was started with) instead. Unsaved work from the
    /// last session is offered either way: asked first, and the session
    /// (then `arg`) opens once it's answered.
    pub(super) fn start_session(&mut self, hwnd: Win, arg: Option<PathBuf>) {
        let session = workflow::load_session();
        if session.tabs.iter().any(|tab| tab.recovery.is_some()) {
            self.ask(
                hwnd,
                Ask {
                    title: "Recover unsaved work".into(),
                    message: "LightLine found unsaved work from your previous session. Restore \
                              it? Original files will remain unchanged until you save."
                        .into(),
                    icon: dialog::DialogIcon::Question,
                    buttons: &[
                        dialog::DialogButton {
                            label: "Restore",
                            id: dialog::DLG_YES,
                            is_default: true,
                            is_cancel: true,
                        },
                        dialog::DialogButton {
                            label: "Discard",
                            id: dialog::DLG_NO,
                            is_default: false,
                            is_cancel: false,
                        },
                    ],
                    then: Then::Recover {
                        session: Box::new(session),
                        arg,
                    },
                },
            );
            // `restoring` stays on until the answer: nothing may snapshot
            // the empty editor over the saved session meanwhile.
            return;
        }
        match arg {
            Some(path) => self.open_start_path(hwnd, path),
            None => self.restore_session(hwnd, session),
        }
        self.restoring = false;
    }

    /// The Recover unsaved work question was answered: the session opens,
    /// with its unsaved work or without, then `arg`.
    pub(super) fn recover_answered(
        &mut self,
        hwnd: Win,
        answer: isize,
        mut session: workflow::Session,
        arg: Option<PathBuf>,
    ) {
        if answer == dialog::DLG_NO {
            for tab in &mut session.tabs {
                tab.recovery = None;
            }
            session
                .tabs
                .retain(|tab| tab.path.as_ref().is_some_and(|p| p.is_file()));
        }
        self.restore_session(hwnd, session);
        if let Some(path) = arg {
            self.open_start_path(hwnd, path);
        }
        self.restoring = false;
    }

    // A folder (Explorer's "Open with LightLine", `lightline .`) becomes the
    // workspace; anything else opens as a file.
    pub(super) fn open_start_path(&mut self, hwnd: Win, path: PathBuf) {
        if path.is_dir() {
            self.set_workspace(hwnd, path);
        } else {
            self.open(hwnd, Some(path));
        }
    }

    // Reopen the last session: the workspace, and a tab for every file that
    // still exists, in the same order and with each tab's cursor, selection
    // and scroll position. Only the file that was showing is read now; the
    // others are read when first shown (Tab::unloaded). Reading them all
    // first made startup wait for every tab: with 20 tabs the window took
    // twice as long to respond.
    fn restore_session(&mut self, hwnd: Win, session: workflow::Session) {
        self.ai_user_width = session.ai_width.map(|width| width as i32);
        if session.root.is_none() && session.tabs.is_empty() {
            return;
        }
        self.restoring = true;
        if let Some(root) = session.root.clone() {
            self.set_workspace(hwnd, root);
        }
        let view = |saved: &workflow::SessionView| EditorView {
            cursor: Pos {
                line: saved.cursor.0,
                byte: saved.cursor.1,
            },
            selection_anchor: saved.anchor.map(|(line, byte)| Pos { line, byte }),
            first_line: saved.first_line,
            first_row: 0,
            scroll_x: 0,
            extra: Vec::new(),
        };
        let shown = session.active.min(session.tabs.len().saturating_sub(1));
        let mut active = None;
        for (position, saved) in session.tabs.iter().enumerate() {
            if let Some(text) = &saved.recovery {
                // Keep the original association only if disk still matches the snapshot.
                // Otherwise recover into an untitled buffer so saving cannot overwrite an
                // external edit or a deleted original without a Save As choice.
                let doc = Document::recover(saved.path.as_deref(), &text.text(), saved.stamp);
                let views = saved.views.clone().map(|saved| {
                    let mut restored = view(&saved);
                    restored.cursor = doc.grapheme_position(restored.cursor);
                    restored.selection_anchor =
                        restored.selection_anchor.map(|p| doc.grapheme_position(p));
                    restored.first_line =
                        restored.first_line.min(doc.line_count().saturating_sub(1));
                    restored
                });
                let mut tab = Tab::new(doc);
                tab.views = views;
                if self.tabs.len() == 1 && self.tabs[0].is_placeholder() {
                    self.tabs[0] = tab;
                } else {
                    self.tabs.push(tab);
                }
                let index = self.tabs.len() - 1;
                if let (Some(watcher), Some(path)) =
                    (&self.watcher, &self.tabs[index].document.path)
                {
                    watcher.watch_file(path.clone());
                }
                if position == shown {
                    active = Some(index);
                }
                continue;
            }
            let Some(path) = &saved.path else {
                continue;
            };
            if !path.is_file() {
                continue;
            }
            if position == shown {
                self.open(hwnd, Some(path.clone()));
                // `open` activates the tab it just opened, so the active
                // index is the tab to position.
                let index = self.active;
                let doc = &self.tabs[index].document;
                let views = saved.views.clone().map(|saved| {
                    let restored = view(&saved);
                    EditorView {
                        cursor: doc.grapheme_position(restored.cursor),
                        selection_anchor: restored.selection_anchor.map(|pos| doc.clamp(pos)),
                        first_line: restored.first_line.min(doc.line_count().saturating_sub(1)),
                        first_row: 0,
                        scroll_x: 0,
                        extra: Vec::new(),
                    }
                });
                self.tabs[index].views = views;
                active = Some(index);
            } else {
                let tab =
                    Tab::unloaded(path.clone(), saved.views.clone().map(|saved| view(&saved)));
                // Until a file opens, the editor's one tab is an empty stand-in.
                if self.tabs.len() == 1 && self.tabs[0].is_placeholder() {
                    self.tabs[0] = tab;
                } else {
                    self.tabs.push(tab);
                }
            }
        }
        if self.tabs.iter().all(Tab::is_placeholder) {
            self.restoring = false;
            return;
        }
        // Normally the file that was showing; if it's gone, the first tab.
        self.welcome = false;
        self.activate_tab(hwnd, active.unwrap_or(0));
        self.keep_cursor_visible(hwnd);
        self.status = if session.tabs.iter().any(|tab| tab.recovery.is_some()) {
            "Restored previous session, including unsaved work".into()
        } else {
            "Restored previous session".into()
        };
        self.restoring = false;
        hwnd.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finders_own_argument_is_no_file() {
        let started = |arguments: &[&str], mac| {
            start_argument(arguments.iter().map(std::ffi::OsString::from), mac)
        };
        let file = Some(PathBuf::from("a.rs"));
        assert_eq!(started(&["lightline"], true), None);
        assert_eq!(started(&["lightline", "a.rs"], true), file);
        assert_eq!(started(&["lightline", "-psn_0_1"], true), None);
        assert_eq!(started(&["lightline", "-psn_0_1", "a.rs"], true), file);
        let named = Some(PathBuf::from("-psn_0_1"));
        assert_eq!(started(&["lightline", "-psn_0_1"], false), named);
    }
}
