// Language servers LightLine can download for extensions
// (registry/servers.toml, lightline::extensions::tool_download): asked once
// after a language installs, offered again by the "Set up" link on an
// installed extension's row in Extensions, and removed with the extension
// when the user agrees. Nothing here runs until one of those happens.

use super::*;
use lightline::extensions::language_servers;
use lightline::extensions::tool_download::{self, Release};

/// What the question says a language's server is.
pub(super) fn language_intro(language: &str, release: &Release) -> String {
    format!(
        "{language}'s language server is {}, which isn't installed. It gives completions, \
         problems and more in {language} files.",
        release.command
    )
}

/// The servers an installed extension declares, and the name its messages
/// use: its first language's, or for a checker its server's. Reads its
/// files, so a worker calls it, or a click.
pub(super) fn extension_servers(folder: &Path) -> Option<(String, Vec<String>, bool)> {
    use lightline::extensions::{language, tools};
    let languages = language::language_configs(folder);
    if let Some((_, config)) = languages.first() {
        return Some((
            config.name.clone(),
            language::language_servers(folder),
            false,
        ));
    }
    let tools = tools::tools_of(folder);
    let first = tools.first()?.server.clone();
    Some((
        first,
        tools.into_iter().map(|tool| tool.server).collect(),
        true,
    ))
}

/// The server an installed extension is missing that LightLine can
/// download, as (server, command); for its row in Extensions.
pub(super) fn missing_server(folder: &Path) -> Option<(String, String)> {
    let (name, servers, _) = extension_servers(folder)?;
    language_servers::needs_download(&name, &servers)
        .map(|release| (release.server, release.command))
}

/// What a download that was asked about is for.
pub(super) enum DownloadFor {
    /// A language's server, set up for `language`.
    Server(String),
    /// A checker's program (typos, cspell...).
    Tool,
}

impl App {
    /// Asks before downloading `release`. `intro` says what it is and does.
    /// When it runs on Node.js and that isn't installed, says so instead.
    /// `not_now` is the status shown if it isn't downloaded.
    pub(super) fn ask_to_download(
        &mut self,
        hwnd: Win,
        title: &str,
        intro: &str,
        release: Release,
        download: DownloadFor,
        not_now: Option<String>,
    ) {
        if release.needs_node() && !tool_download::node_available() {
            if let Some(note) = not_now {
                self.say(note);
            }
            self.ask(
                hwnd,
                Ask {
                    title: title.into(),
                    message: format!(
                        "{intro}\n\nIt runs on Node.js, which isn't installed. Install Node.js \
                         from nodejs.org, then press Set up on its row in Extensions."
                    ),
                    icon: dialog::DialogIcon::Info,
                    buttons: &[dialog::DialogButton {
                        label: "OK",
                        id: dialog::DLG_OK,
                        is_default: true,
                        is_cancel: true,
                    }],
                    then: Then::Nothing,
                },
            );
            return;
        }
        let how = if release.needs_node() {
            format!(
                "Download {command} {version} now? It's about {mb} MB of packages from {site}, \
                 and it runs with Node.js. LightLine installs exactly the versions it was tested \
                 with, without running their install scripts, in its own folder; nothing else on \
                 your PC changes.",
                command = release.command,
                version = release.version,
                mb = release.megabytes,
                site = release.site,
            )
        } else {
            format!(
                "Download {command} {version} now? It's about {mb} MB from {site}. LightLine \
                 checks it's the exact file it expects and puts it in its own folder; nothing \
                 else on your PC changes.",
                command = release.command,
                version = release.version,
                mb = release.megabytes,
                site = release.site,
            )
        };
        self.ask(
            hwnd,
            Ask {
                title: title.into(),
                message: format!("{intro}\n\n{how}"),
                icon: dialog::DialogIcon::Question,
                buttons: &[
                    dialog::DialogButton {
                        label: "Download",
                        id: dialog::DLG_YES,
                        is_default: true,
                        is_cancel: false,
                    },
                    dialog::DialogButton {
                        label: "Not Now",
                        id: dialog::DLG_NO,
                        is_default: false,
                        is_cancel: true,
                    },
                ],
                then: Then::Download {
                    release,
                    download,
                    not_now,
                },
            },
        );
    }

    /// The download question was answered.
    pub(super) fn download_answered(
        &mut self,
        hwnd: Win,
        answer: isize,
        release: Release,
        download: DownloadFor,
        not_now: Option<String>,
    ) {
        if answer != dialog::DLG_YES {
            if let Some(note) = not_now {
                self.say(note);
                self.check_status(hwnd);
            }
            return;
        }
        // Asked twice before the first answer: one download is enough.
        if self.tools_downloading.contains(&release.server) {
            return;
        }
        match download {
            DownloadFor::Server(language) => self.download_language_server(hwnd, language, release),
            DownloadFor::Tool => self.download_tool(hwnd, release),
        }
    }

    /// After a language extension installs: its server isn't on this PC
    /// and LightLine can download it, so ask once.
    pub(super) fn offer_language_server(&mut self, hwnd: Win, language: &str, release: Release) {
        if self.tools_downloading.contains(&release.server) {
            return;
        }
        let intro = language_intro(language, &release);
        self.ask_to_download(
            hwnd,
            &format!("Set up {language}"),
            &intro,
            release,
            DownloadFor::Server(language.to_string()),
            None,
        );
    }

    // Downloads `release` on a worker; `language_server_downloaded` follows.
    fn download_language_server(&mut self, hwnd: Win, language: String, release: Release) {
        self.tools_downloading.insert(release.server.clone());
        self.set_server_failure(&release.server, None);
        self.status = format!(
            "Setting up {language}: downloading {} {} (about {} MB)\u{2026}",
            release.command, release.version, release.megabytes
        );
        self.refresh(hwnd);
        hwnd.invalidate();
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = tool_download::download(&release);
            tx.send(WorkerMessage::ServerDownloaded {
                server: release.server.clone(),
                command: release.command.clone(),
                language,
                result,
            });
        });
    }

    /// A language's server finished downloading: its files get it now, or
    /// the status bar says why not.
    pub(super) fn language_server_downloaded(
        &mut self,
        hwnd: Win,
        server: String,
        command: String,
        language: String,
        result: Result<PathBuf, String>,
    ) {
        self.tools_downloading.remove(&server);
        match result {
            Ok(_) => {
                // Looked for again now: a server that wasn't found stays
                // off until this is cleared.
                self.lsp_failed_at
                    .retain(|(language, _), _| !matches!(language, LspLanguage::Extension(_)));
                self.status = format!("{language} is set up: {command} is its language server");
                self.ensure_lsp(hwnd);
            }
            Err(error) => {
                self.status = format!("Couldn't set up {language}'s language server: {error}");
                self.set_server_failure(
                    &server,
                    Some(format!("couldn't set up {command}: {error}")),
                );
            }
        }
        self.scan_installed_extensions();
        self.refresh(hwnd);
        hwnd.invalidate();
    }

    /// Shows or clears why setting up `server` failed, on the rows of the
    /// extensions that miss it.
    pub(super) fn set_server_failure(&mut self, server: &str, failure: Option<String>) {
        for ext in &mut self.extensions {
            if ext
                .missing_server
                .as_ref()
                .is_some_and(|(missing, _)| missing == server)
            {
                ext.failed = failure.clone();
            }
        }
    }

    /// The "Set up" link on an installed extension's row: asks to download
    /// the server it's missing, as after its install.
    pub(super) fn set_up_extension_server(&mut self, hwnd: Win, index: usize) {
        let Some(id) = self.extensions.get(index).map(|ext| ext.id.clone()) else {
            return;
        };
        let Some(folder) = workflow::extensions_dir().map(|dir| dir.join(&id)) else {
            return;
        };
        let Some((name, servers, tool)) = extension_servers(&folder) else {
            return;
        };
        let Some(release) = language_servers::needs_download(&name, &servers) else {
            self.status = format!("{name}'s server is already set up");
            self.scan_installed_extensions();
            return;
        };
        if self.tools_downloading.contains(&release.server) {
            return;
        }
        if tool {
            let intro = format!(
                "{} checks your files with {}, which isn't installed.",
                release.server, release.command
            );
            let title = format!("Set up {}", release.server);
            self.ask_to_download(hwnd, &title, &intro, release, DownloadFor::Tool, None);
        } else {
            self.offer_language_server(hwnd, &name, release);
        }
    }

    /// Before an extension's files go: the programs LightLine downloaded
    /// for its servers, if the user agrees to delete them too. Asked only
    /// when there are some.
    /// Asks whether to delete them, and answers with whether it asked:
    /// `Then::Uninstall` then removes the extension.
    pub(super) fn ask_to_remove_servers(
        &mut self,
        hwnd: Win,
        id: &str,
        name: &str,
        servers: &[String],
    ) -> bool {
        let (releases, megabytes) = tool_download::downloaded(servers);
        if releases.is_empty() {
            return false;
        }
        let programs = releases
            .iter()
            .map(|release| release.command.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        self.ask(
            hwnd,
            Ask {
                title: format!("Remove {name}"),
                message: format!(
                    "LightLine downloaded {programs} for {name} (about {megabytes} MB).\n\n\
                     Delete it too? Keep it if you use it elsewhere; it stays in LightLine's \
                     tools folder."
                ),
                icon: dialog::DialogIcon::Question,
                buttons: &[
                    dialog::DialogButton {
                        label: "Delete",
                        id: dialog::DLG_YES,
                        is_default: true,
                        is_cancel: false,
                    },
                    dialog::DialogButton {
                        label: "Keep",
                        id: dialog::DLG_NO,
                        is_default: false,
                        is_cancel: true,
                    },
                ],
                then: Then::Uninstall(id.to_string()),
            },
        );
        true
    }
}
