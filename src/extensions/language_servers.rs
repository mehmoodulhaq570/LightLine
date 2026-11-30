//! Language servers that language extensions name, started through
//! LightLine's own LSP client (`lsp.rs`).
//!
//! A Zed extension declares its servers in `extension.toml`:
//!
//! ```toml
//! [language_servers.lua-language-server]
//! name = "Lua Language Server"
//! languages = ["Lua"]          # or the older `language = "Lua"`
//! ```
//!
//! Zed then runs the extension's WebAssembly code to find or download the
//! server. LightLine doesn't run that code: a declared name is looked up in
//! LightLine's recipes (`server_recipes.rs`), which give its command, looked
//! for on PATH, and for some servers a pinned download the user can agree
//! to (`tool_download.rs`). The `languageServers` setting can name the
//! command for any server or language.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A command line that starts a language server on stdio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub command: String,
    pub args: Vec<String>,
}

impl ServerCommand {
    #[cfg(test)]
    fn new(command: &str, args: &[&str]) -> Self {
        Self {
            command: command.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
        }
    }

    /// `"taplo lsp stdio"`: the command and its arguments, split on spaces.
    /// A path with spaces needs the `{"command", "args"}` form instead.
    pub fn parse_line(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let command = words.next()?.to_string();
        Some(Self {
            command,
            args: words.map(str::to_string).collect(),
        })
    }
}

/// The command a server starts with, from its recipe
/// (`registry/servers.toml`): what the server's own install puts on PATH.
pub fn known_command(server: &str) -> Option<ServerCommand> {
    super::server_recipes::recipe(server).map(|recipe| ServerCommand {
        command: recipe.command,
        args: recipe.args,
    })
}

// The `languageServers` setting: commands by server or language name.
static OVERRIDES: Mutex<Vec<(String, ServerCommand)>> = Mutex::new(Vec::new());

/// Sets the `languageServers` setting, at load and on reload. Servers
/// already running keep their command until they restart.
pub fn set_overrides(overrides: Vec<(String, ServerCommand)>) {
    if let Ok(mut current) = OVERRIDES.lock() {
        *current = overrides;
    }
}

fn override_for(overrides: &[(String, ServerCommand)], name: &str) -> Option<ServerCommand> {
    overrides
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, command)| command.clone())
}

/// Whether LightLine knows how to start `server`: its recipe or the
/// `languageServers` setting names a command. Zed starts other servers
/// with an extension's own code, which LightLine doesn't run.
pub fn knows_server(server: &str) -> bool {
    known_command(server).is_some()
        || OVERRIDES
            .lock()
            .is_ok_and(|overrides| override_for(&overrides, server).is_some())
}

/// True when a file of `language` has a server to try: the extension
/// declares one, or the setting names one for the language.
pub fn has_server(language: &str, servers: &[String]) -> bool {
    !servers.is_empty()
        || OVERRIDES
            .lock()
            .is_ok_and(|overrides| override_for(&overrides, language).is_some())
}

/// A server to try, in order, and the name the status bar gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub server: String,
    pub command: ServerCommand,
    /// Its recipe's `initializationOptions`.
    pub initialization_options: Option<serde_json::Value>,
}

/// A server LightLine can download (`tool_download.rs`): already done,
/// with how to start it, or not yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Download {
    /// The program and the arguments that go before the recipe's own.
    Installed(PathBuf, Vec<String>),
    Available,
}

/// What a status-bar message from `resolve` says when the program is
/// missing, rather than failing in another way.
pub fn missing_program(message: &str) -> bool {
    message.contains("not found on PATH") || message.contains("isn't installed")
}

// What to try for `language`, whose extension declares `servers` (in the
// order it prefers them): the setting for the language, then each server's
// setting or well-known command. Servers with neither come back separately.
fn candidates_with(
    overrides: &[(String, ServerCommand)],
    language: &str,
    servers: &[String],
) -> (Vec<Candidate>, Vec<String>) {
    let mut found = Vec::new();
    let mut unknown = Vec::new();
    if let Some(command) = override_for(overrides, language) {
        found.push(Candidate {
            server: command.command.clone(),
            command,
            initialization_options: None,
        });
    }
    for server in servers {
        match override_for(overrides, server).or_else(|| known_command(server)) {
            Some(command) => found.push(Candidate {
                server: server.clone(),
                command,
                initialization_options: super::server_recipes::recipe(server)
                    .and_then(|recipe| recipe.initialization_options),
            }),
            None => unknown.push(server.clone()),
        }
    }
    (found, unknown)
}

/// How to start `language`'s server: the first candidate whose command
/// `find` locates, else one LightLine downloaded. When none is found, the
/// message for the status bar says which commands were looked for, and
/// whether LightLine can download one.
pub fn resolve(
    language: &str,
    servers: &[String],
    find: impl Fn(&str) -> Option<PathBuf>,
) -> Result<(Candidate, PathBuf), String> {
    let overrides = OVERRIDES
        .lock()
        .map(|overrides| overrides.clone())
        .unwrap_or_default();
    resolve_with(&overrides, language, servers, find, download)
}

// The download state of `server`'s program.
fn download(server: &str) -> Option<Download> {
    let release = super::tool_download::release_for(server)?;
    Some(match release.launch() {
        Some((program, leading)) => Download::Installed(program, leading),
        None => Download::Available,
    })
}

fn resolve_with(
    overrides: &[(String, ServerCommand)],
    language: &str,
    servers: &[String],
    find: impl Fn(&str) -> Option<PathBuf>,
    download: impl Fn(&str) -> Option<Download>,
) -> Result<(Candidate, PathBuf), String> {
    let (candidates, unknown) = candidates_with(overrides, language, servers);
    for candidate in &candidates {
        if let Some(program) = find(&candidate.command.command) {
            return Ok((candidate.clone(), program));
        }
    }
    let mut downloadable = None;
    for candidate in &candidates {
        match download(&candidate.server) {
            Some(Download::Installed(program, leading)) => {
                let mut candidate = candidate.clone();
                candidate.command.args.splice(0..0, leading);
                candidate.command.command = program.to_string_lossy().into_owned();
                return Ok((candidate, program));
            }
            Some(Download::Available) if downloadable.is_none() => {
                downloadable = Some(candidate.command.command.clone());
            }
            _ => {}
        }
    }
    let quoted = |names: Vec<&str>| {
        names
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    // What matters comes first: the status bar shows the start of it.
    if let Some(command) = downloadable {
        return Err(format!(
            "{language}: `{command}` isn't installed, so its language server isn't running. \
             LightLine can download it: Set up in Extensions. Editing works without it."
        ));
    }
    if candidates.is_empty() {
        return Err(format!(
            "{language}: no command known for its language server ({}): set it under \
             \"languageServers\" in settings.json. Editing works without it.",
            quoted(unknown.iter().map(String::as_str).collect())
        ));
    }
    Err(format!(
        "{language}: {} not found on PATH, so its language server isn't running. Install it, \
         or set its command under \"languageServers\" in settings.json. Editing works without it.",
        quoted(
            candidates
                .iter()
                .map(|candidate| candidate.command.command.as_str())
                .collect()
        )
    ))
}

/// What LightLine can download for `language` (or a checker), whose
/// extension declares `servers`, when none of them can start now: the
/// first server with a download for this PC. None when one starts already.
pub fn needs_download(language: &str, servers: &[String]) -> Option<super::tool_download::Release> {
    if resolve(language, servers, find_command).is_ok() {
        return None;
    }
    servers
        .iter()
        .find_map(|server| super::tool_download::release_for(server))
}

/// Finds `command` the way the language servers are started: a path as
/// given, a name on PATH (with `.exe`, `.cmd`, `.bat`).
pub fn find_command(command: &str) -> Option<PathBuf> {
    let path = Path::new(command);
    if path.is_absolute() || command.contains(['/', '\\']) {
        return path.is_file().then(|| path.to_path_buf()).or_else(|| {
            ["exe", "cmd", "bat"]
                .iter()
                .map(|extension| path.with_extension(extension))
                .find(|candidate| candidate.is_file())
        });
    }
    // A checker's program LightLine downloaded when asked to.
    crate::workflow::resolve_command(command)
        .or_else(|| super::tool_download::installed_command(command))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_path<'a>(names: &'a [&'a str]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
        move |command| {
            names
                .contains(&command)
                .then(|| PathBuf::from(format!(r"C:\bin\{command}.exe")))
        }
    }

    fn none(_: &str) -> Option<Download> {
        None
    }

    #[test]
    fn declared_servers_map_to_their_well_known_commands() {
        assert_eq!(
            known_command("taplo"),
            Some(ServerCommand::new("taplo", &["lsp", "stdio"]))
        );
        assert_eq!(
            known_command("lua-language-server").unwrap().command,
            "lua-language-server"
        );
        assert_eq!(known_command("zls").unwrap().args, Vec::<String>::new());
        assert_eq!(known_command("some-new-server"), None);
    }

    #[test]
    fn the_first_server_found_on_path_is_used() {
        let servers = ["elixir-ls".to_string(), "next-ls".to_string()];
        let (candidate, program) =
            resolve_with(&[], "Elixir", &servers, on_path(&["nextls"]), none).unwrap();
        assert_eq!(candidate.server, "next-ls");
        assert_eq!(candidate.command.args, ["--stdio"]);
        assert_eq!(program, PathBuf::from(r"C:\bin\nextls.exe"));
        let (candidate, _) = resolve_with(
            &[],
            "Elixir",
            &servers,
            on_path(&["nextls", "elixir-ls"]),
            none,
        )
        .unwrap();
        assert_eq!(candidate.server, "elixir-ls");
    }

    #[test]
    fn a_missing_server_says_which_commands_were_looked_for() {
        let servers = ["lua-language-server".to_string()];
        let error = resolve_with(&[], "Lua", &servers, on_path(&[]), none).unwrap_err();
        assert!(
            error.starts_with("Lua: `lua-language-server` not found on PATH"),
            "{error}"
        );
        assert!(error.contains("languageServers"), "{error}");
        let unknown = ["brand-new-ls".to_string()];
        let error = resolve_with(&[], "Brand", &unknown, on_path(&[]), none).unwrap_err();
        assert!(error.starts_with("Brand: no command known"), "{error}");
        assert!(error.contains("`brand-new-ls`"), "{error}");
    }

    #[test]
    fn the_setting_names_a_command_by_server_or_by_language() {
        let overrides = vec![
            (
                "taplo".to_string(),
                ServerCommand::parse_line("taplo-full lsp stdio").unwrap(),
            ),
            (
                "gleam".to_string(),
                ServerCommand::new(r"D:\tools\gleam.exe", &["lsp"]),
            ),
        ];
        let (candidate, _) = resolve_with(
            &overrides,
            "TOML",
            &["taplo".to_string()],
            on_path(&["taplo-full", "taplo"]),
            none,
        )
        .unwrap();
        assert_eq!(candidate.command.command, "taplo-full");
        // A language whose extension declares no server, by its name.
        let (candidate, program) = resolve_with(
            &overrides,
            "Gleam",
            &[],
            |command: &str| Some(PathBuf::from(command)),
            none,
        )
        .unwrap();
        assert_eq!(candidate.command.args, ["lsp"]);
        assert_eq!(program, PathBuf::from(r"D:\tools\gleam.exe"));
        // A setting for the server is tried before the well-known command.
        let unknown = ["brand-new-ls".to_string()];
        let overrides = vec![(
            "brand-new-ls".to_string(),
            ServerCommand::new("brand", &["--stdio"]),
        )];
        let (candidate, _) =
            resolve_with(&overrides, "Brand", &unknown, on_path(&["brand"]), none).unwrap();
        assert_eq!(candidate.server, "brand-new-ls");
    }

    #[test]
    fn a_downloaded_server_is_used_after_path_and_a_missing_one_offered() {
        let servers = ["vscode-html-language-server".to_string()];
        let node = PathBuf::from(r"C:\node\node.exe");
        let script = r"C:\tools\html\bin\vscode-html-language-server";
        let installed = |_: &str| {
            Some(Download::Installed(
                PathBuf::from(r"C:\node\node.exe"),
                vec![script.to_string()],
            ))
        };
        let (candidate, program) =
            resolve_with(&[], "HTML", &servers, on_path(&[]), installed).unwrap();
        assert_eq!(program, node);
        assert_eq!(candidate.command.args, [script, "--stdio"]);
        assert_eq!(
            candidate.initialization_options,
            Some(serde_json::json!({"provideFormatter": true}))
        );
        // PATH still wins.
        let (_, program) = resolve_with(
            &[],
            "HTML",
            &servers,
            on_path(&["vscode-html-language-server"]),
            installed,
        )
        .unwrap();
        assert_eq!(
            program,
            PathBuf::from(r"C:\bin\vscode-html-language-server.exe")
        );
        let error = resolve_with(&[], "TOML", &["taplo".to_string()], on_path(&[]), |_| {
            Some(Download::Available)
        })
        .unwrap_err();
        assert!(
            error.starts_with("TOML: `taplo` isn't installed"),
            "{error}"
        );
        assert!(error.contains("Set up in Extensions"), "{error}");
        assert!(missing_program(&error));
    }

    #[test]
    fn command_lines_split_on_spaces() {
        assert_eq!(
            ServerCommand::parse_line("  taplo lsp stdio "),
            Some(ServerCommand::new("taplo", &["lsp", "stdio"]))
        );
        assert_eq!(ServerCommand::parse_line("   "), None);
    }
}
