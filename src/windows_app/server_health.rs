//! The language server of the file shown: its state at the status bar's
//! right end (starting, ready, not installed, stopped), starting it again
//! after a crash, and Restart Language Server.

use super::*;

/// After this many crashes within `CRASH_WINDOW`, a server stays off until
/// the user restarts it, instead of being started again and again.
const CRASH_LIMIT: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(180);

#[derive(Clone, PartialEq)]
pub(super) enum ServerPhase {
    /// Started at this time and hasn't answered `initialize` yet.
    Starting(Instant),
    Ready,
    /// Not installed; the message says how to install it.
    Missing(String),
    /// Crashed `CRASH_LIMIT` times; why it stopped the last time.
    GaveUp(String),
}

pub(super) struct ServerHealth {
    pub(super) phase: ServerPhase,
    crashes: Vec<Instant>,
}

/// Short names for the status bar.
pub(super) fn server_name(language: LspLanguage) -> String {
    match language {
        LspLanguage::Rust => "rust-analyzer".into(),
        LspLanguage::Python => "Pyright".into(),
        LspLanguage::C => "clangd".into(),
        LspLanguage::TypeScript => "TypeScript server".into(),
        LspLanguage::Go => "gopls".into(),
        LspLanguage::Extension(_) => format!("{} server", language.name()),
    }
}

impl App {
    /// Sets the status message so it shows again even if it's the same text
    /// as the last one (a server failing twice the same way).
    pub(super) fn say(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.status_seen.borrow_mut().0.clear();
    }

    /// Redraws the status bar when its message changed since it was last
    /// drawn: key handlers (F12, F1...) set it without repainting.
    pub(super) fn check_status(&self, hwnd: Win) {
        if self.status == self.status_seen.borrow().0 {
            return;
        }
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut rect) };
        rect.top = rect.bottom - self.scale(STATUS);
        hwnd.invalidate_rect(&rect);
    }

    /// The state of tab `index`'s server, found without touching the disk
    /// (it is read on every status-bar paint).
    fn health_of(&self, index: usize) -> Option<(&ServerHealth, LspLanguage)> {
        let tab = &self.tabs[index];
        let language = tab.lsp_language()?;
        if tab.lsp_language == Some(language)
            && let Some(root) = tab.lsp_root.as_deref()
            && let Some(health) = self.server_health.get(&(language, root.to_path_buf()))
        {
            return Some((health, language));
        }
        // Not open with a server (it stopped): the deepest root holding it.
        let path = display_path(tab.document.path.as_deref()?);
        self.server_health
            .iter()
            .filter(|((other, root), _)| *other == language && Path::new(&path).starts_with(root))
            .max_by_key(|((_, root), _)| root.as_os_str().len())
            .map(|(_, health)| (health, language))
    }

    /// What the status bar's right end says about the file's server, and
    /// its dot's color; None leaves the plain "Ready".
    pub(super) fn server_indicator(&self) -> Option<(String, u32)> {
        let (health, language) = self.health_of(self.active)?;
        let name = server_name(language);
        Some(match &health.phase {
            ServerPhase::Starting(_) => (format!("Starting {name}…"), ui(245, 184, 95)),
            ServerPhase::Ready => return None,
            ServerPhase::Missing(_) => (format!("{name} not installed"), self.theme.error),
            ServerPhase::GaveUp(_) => (format!("{name} stopped"), self.theme.error),
        })
    }

    pub(super) fn server_starting(&mut self, language: LspLanguage, root: PathBuf) {
        self.server_health
            .entry((language, root))
            .or_insert_with(|| ServerHealth {
                phase: ServerPhase::Ready,
                crashes: Vec::new(),
            })
            .phase = ServerPhase::Starting(Instant::now());
    }

    pub(super) fn server_ready(&mut self, language: LspLanguage, root: PathBuf) {
        if let Some(health) = self.server_health.get_mut(&(language, root)) {
            health.phase = ServerPhase::Ready;
        }
    }

    /// Pyright wasn't downloaded: Python support stays off this session.
    pub(super) fn server_declined(&mut self, root: PathBuf, message: &str) {
        self.server_health.insert(
            (LspLanguage::Python, root),
            ServerHealth {
                phase: ServerPhase::Missing(message.into()),
                crashes: Vec::new(),
            },
        );
    }

    /// The server for (`language`, `root`) stopped (its client is already
    /// dropped). A missing one stays off; a crashed one starts again, unless
    /// it keeps crashing.
    pub(super) fn server_stopped(
        &mut self,
        hwnd: Win,
        language: LspLanguage,
        root: PathBuf,
        message: String,
        missing: bool,
    ) {
        let name = server_name(language);
        let key = (language, root);
        let now = Instant::now();
        let health = self
            .server_health
            .entry(key.clone())
            .or_insert_with(|| ServerHealth {
                phase: ServerPhase::Ready,
                crashes: Vec::new(),
            });
        if missing {
            health.phase = ServerPhase::Missing(message.clone());
            self.lsp_failed_at.insert(key, now);
            self.say(message);
            return;
        }
        health
            .crashes
            .retain(|when| now.duration_since(*when) < CRASH_WINDOW);
        health.crashes.push(now);
        if health.crashes.len() >= CRASH_LIMIT {
            health.phase = ServerPhase::GaveUp(message);
            self.lsp_failed_at.insert(key, now);
            self.say(format!(
                "{name} keeps stopping, so it's off for now. Click \"{name} stopped\" in the \
                 status bar to see why or to restart it."
            ));
            return;
        }
        health.phase = ServerPhase::Starting(now);
        self.lsp_failed_at.remove(&key);
        self.say(format!(
            "{}. Starting it again…",
            message.trim_end_matches(['.', '…'])
        ));
        // The file shown gets it back now; other files when they're shown.
        if self.tab().lsp_language() == Some(language) {
            self.ensure_lsp(hwnd);
        }
    }

    /// Why the file's language server can't answer a request yet.
    pub(super) fn no_server_reason(&self) -> String {
        let tab = self.tab();
        let Some(language) = tab.lsp_language() else {
            return "No language server for this file type".into();
        };
        if tab.document.path.is_none() {
            return "Save the file first: its language server works on saved files".into();
        }
        if tab.document.byte_len() > language::LSP_MAX_FILE_BYTES {
            return "Language support is off for files over 2 MiB".into();
        }
        let name = server_name(language);
        match self.health_of(self.active).map(|(health, _)| &health.phase) {
            Some(ServerPhase::Missing(reason) | ServerPhase::GaveUp(reason)) => reason.clone(),
            Some(ServerPhase::Starting(_)) => format!("Waiting for {name} to start…"),
            _ => format!("{name} isn't ready yet"),
        }
    }

    /// The status for a request just sent: it's answered once the server
    /// has started.
    pub(super) fn asked_server(&self, doing: &str) -> String {
        match self.health_of(self.active) {
            Some((health, language)) if matches!(health.phase, ServerPhase::Starting(_)) => {
                format!("Waiting for {} to start…", server_name(language))
            }
            _ => doing.into(),
        }
    }

    /// Stops the file's language server and starts it again, forgetting
    /// earlier crashes (palette and the status bar).
    pub(super) fn restart_language_server(&mut self, hwnd: Win) {
        let Some(language) = self.tab().lsp_language() else {
            self.say("No language server for this file type");
            return;
        };
        let Some(path) = self.doc().path.clone() else {
            self.say("Save the file first: its language server works on saved files");
            return;
        };
        let root = PathBuf::from(display_path(&self.lsp_root(language, &path)));
        if language == LspLanguage::Python {
            // Restarting asks about downloading Pyright again.
            self.pyright_declined = false;
        }
        self.reset_language_client(language, Some(&root));
        let key = (language, root);
        self.lsp_failed_at.remove(&key);
        self.server_health.remove(&key);
        self.say(format!("Restarting {}…", server_name(language)));
        self.ensure_lsp(hwnd);
        hwnd.invalidate();
    }

    /// A click on the status bar's right end: what the server is doing, and
    /// a Restart button.
    pub(super) fn server_indicator_click(&mut self, hwnd: Win) {
        let Some((phase, language)) = self
            .health_of(self.active)
            .map(|(health, language)| (health.phase.clone(), language))
        else {
            return;
        };
        let name = server_name(language);
        let (message, icon) = match phase {
            ServerPhase::Starting(since) => (
                format!(
                    "{name} has been starting for {} s. A large project can take a minute or \
                     more; if it seems stuck, restart it.",
                    since.elapsed().as_secs()
                ),
                dialog::DialogIcon::Info,
            ),
            ServerPhase::Ready => (format!("{name} is running."), dialog::DialogIcon::Info),
            ServerPhase::Missing(reason) => (reason, dialog::DialogIcon::Error),
            ServerPhase::GaveUp(reason) => (
                format!(
                    "{reason}\n\nIt stopped {CRASH_LIMIT} times in a few minutes, so LightLine left it off."
                ),
                dialog::DialogIcon::Error,
            ),
        };
        self.ask(
            hwnd,
            Ask {
                title: name.to_string(),
                message: format!("{message}\n\nEditing and running work without it."),
                icon,
                buttons: &[
                    dialog::DialogButton {
                        label: "Restart",
                        id: dialog::DLG_YES,
                        is_default: true,
                        is_cancel: false,
                    },
                    dialog::DialogButton {
                        label: "Close",
                        id: dialog::DLG_CANCEL,
                        is_default: false,
                        is_cancel: true,
                    },
                ],
                then: Then::RestartServer,
            },
        );
    }
}
