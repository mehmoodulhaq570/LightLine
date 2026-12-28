//! Linux and macOS: which shells there are, and how a session starts one.

use super::launch::{absolute_existing, python_environment, reject_nul, sh_quoted};
use super::{LaunchRequest, LaunchSpec, ShellKind};
use std::ffi::{CStr, OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SH: &str = "/bin/sh";

/// Set by the terminal LightLine itself was started from. A program in
/// LightLine's terminal would take them for this one's.
const NOT_INHERITED: [&str; 12] = [
    "COLUMNS",
    "ITERM_SESSION_ID",
    "KITTY_WINDOW_ID",
    "LINES",
    "STY",
    "TERMCAP",
    "TERM_SESSION_ID",
    "TMUX",
    "TMUX_PANE",
    "VTE_VERSION",
    "WINDOWID",
    "WT_SESSION",
];

/// The user's own shell: `$SHELL`, else the one in the password database,
/// else sh.
pub(crate) fn user_shell() -> &'static Path {
    static SHELL: OnceLock<PathBuf> = OnceLock::new();
    SHELL.get_or_init(|| {
        std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|shell| usable(shell))
            .or_else(|| password_database_shell().filter(|shell| usable(shell)))
            .unwrap_or_else(|| SH.into())
    })
}

pub(super) fn user_shell_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| file_name(user_shell()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn password_database_shell() -> Option<PathBuf> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut text = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    let result = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            text.as_mut_ptr(),
            text.len(),
            &mut found,
        )
    };
    if result != 0 || found.is_null() || entry.pw_shell.is_null() {
        return None;
    }
    let shell = unsafe { CStr::from_ptr(entry.pw_shell) };
    Some(OsString::from_vec(shell.to_bytes().to_vec()).into())
}

/// Whether `path` is a program a terminal can start. Accounts without a
/// login have one of the two that end at once.
fn usable(path: &Path) -> bool {
    path.is_absolute()
        && !matches!(file_name(path).as_str(), "nologin" | "false")
        && std::fs::metadata(path)
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

/// The first usable `name` in the text of /etc/shells.
fn listed(shells: &str, name: &str, usable: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    shells
        .lines()
        .map(|line| Path::new(line.trim()))
        .find(|path| path.file_name() == Some(OsStr::new(name)) && usable(path))
        .map(Path::to_path_buf)
}

fn find(name: &str) -> Option<PathBuf> {
    if user_shell_name() == name {
        return Some(user_shell().to_path_buf());
    }
    let shells = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    listed(&shells, name, usable).or_else(|| {
        // An empty or relative PATH entry must not turn a file of the
        // workspace into the shell; `usable` refuses those.
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|folder| folder.join(name))
            .find(|path| usable(path))
    })
}

pub(super) fn resolve(kind: ShellKind) -> Result<PathBuf, String> {
    let name = match kind {
        ShellKind::UserShell => return Ok(user_shell().to_path_buf()),
        ShellKind::Sh => return Ok(SH.into()),
        ShellKind::Bash => "bash",
        ShellKind::Zsh => "zsh",
        ShellKind::Fish => "fish",
        ShellKind::PowerShell => "pwsh",
        ShellKind::CommandPrompt | ShellKind::GitBash | ShellKind::Wsl => {
            return Err("it is part of Windows".into());
        }
    };
    find(name).ok_or_else(|| format!("{name} was not found in /etc/shells or PATH"))
}

/// The shells to choose from: the user's own first, then the others that
/// are installed. Looked up once, since menus ask each time they are drawn.
pub(super) fn offered() -> &'static [ShellKind] {
    static OFFERED: OnceLock<Vec<ShellKind>> = OnceLock::new();
    OFFERED.get_or_init(|| {
        let others = [
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::Fish,
            ShellKind::Sh,
            ShellKind::PowerShell,
        ];
        std::iter::once(ShellKind::UserShell)
            .chain(
                others
                    .into_iter()
                    .filter(|kind| kind.tag() != user_shell_name() && resolve(*kind).is_ok()),
            )
            .collect()
    })
}

pub(super) fn prepare(request: &LaunchRequest) -> Result<LaunchSpec, String> {
    let (LaunchRequest::Shell { cwd, .. }
    | LaunchRequest::Python { cwd, .. }
    | LaunchRequest::Run { cwd, .. }) = request;
    let cwd = absolute_existing(cwd, true)?;
    let mut spec = LaunchSpec {
        executable: SH.into(),
        arguments: Vec::new(),
        environment: environment(&cwd),
        cwd,
        login: false,
    };
    match request {
        LaunchRequest::Shell {
            shell_kind,
            no_profile,
            ..
        } => {
            spec.executable = resolve(*shell_kind)?;
            // Terminal on macOS starts login shells, and a program started
            // from the Dock has no other way to the user's PATH.
            spec.login = cfg!(target_os = "macos") && !no_profile;
            let arguments: &[&str] = match file_name(&spec.executable).as_str() {
                "pwsh" if *no_profile => &["-NoLogo", "-NoProfile"],
                "pwsh" => &["-NoLogo"],
                "bash" if *no_profile => &["--noprofile", "--norc"],
                "zsh" if *no_profile => &["-f"],
                "fish" if *no_profile => &["--no-config"],
                _ => &[],
            };
            spec.arguments.extend(arguments.iter().map(OsString::from));
            if *no_profile {
                // What sh reads at its start.
                spec.environment.push(("ENV".into(), None));
            } else {
                // It reads the user's files, and has their PATH from them.
                return Ok(spec);
            }
        }
        LaunchRequest::Run { command, .. } => {
            reject_nul(OsStr::new(command))?;
            spec.arguments = vec!["-c".into(), command.into()];
        }
        LaunchRequest::Python {
            interpreter,
            script,
            ..
        } => {
            let interpreter = absolute_existing(interpreter, false)?;
            let script = absolute_existing(script, false)?;
            // The user's shell stays open after the program.
            let command = format!(
                "{} -u {}; exec {}",
                sh_quoted(interpreter.as_os_str())?,
                sh_quoted(script.as_os_str())?,
                sh_quoted(user_shell().as_os_str())?
            );
            spec.arguments = vec!["-c".into(), command.into()];
            spec.environment.extend(python_environment(
                &interpreter,
                crate::user_path::path().as_deref(),
            )?);
            return Ok(spec);
        }
    }
    if let Some(path) = crate::user_path::for_programs() {
        spec.environment.push(("PATH".into(), Some(path)));
    }
    Ok(spec)
}

fn environment(cwd: &Path) -> Vec<(OsString, Option<OsString>)> {
    let mut environment: Vec<(OsString, Option<OsString>)> = NOT_INHERITED
        .iter()
        .map(|name| (name.into(), None))
        .collect();
    let mut set = |name: &str, value: &OsStr| environment.push((name.into(), Some(value.into())));
    set("TERM", OsStr::new("xterm-256color"));
    set("COLORTERM", OsStr::new("truecolor"));
    set("TERM_PROGRAM", OsStr::new("LightLine"));
    set(
        "TERM_PROGRAM_VERSION",
        OsStr::new(env!("CARGO_PKG_VERSION")),
    );
    // Shells show it as it is written here: a folder opened through a link
    // keeps the link's name.
    set("PWD", cwd.as_os_str());
    // A program started from the Dock has no language set, and without one
    // programs don't read or write UTF-8.
    if cfg!(target_os = "macos")
        && ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .all(|name| std::env::var_os(name).is_none_or(|value| value.is_empty()))
    {
        set("LANG", OsStr::new("en_US.UTF-8"));
    }
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_shells_come_from_etc_shells_once_each() {
        let shells = "# /etc/shells\n\n/bin/sh\n/gone/zsh\n  /usr/bin/zsh \n/usr/local/bin/zsh\n";
        let there = |path: &Path| !path.starts_with("/gone");
        assert_eq!(
            listed(shells, "zsh", there),
            Some(PathBuf::from("/usr/bin/zsh"))
        );
        assert_eq!(listed(shells, "fish", there), None);
        // Machine-dependent: whatever is installed here, no shell is offered
        // twice, and all can be started.
        let offered = offered();
        assert_eq!(offered[0], ShellKind::UserShell);
        let mut names: Vec<_> = offered.iter().map(ShellKind::name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), offered.len(), "{names:?}");
        assert!(offered.iter().all(ShellKind::is_available));
        assert!(!ShellKind::GitBash.is_available());
    }

    #[test]
    fn terminal_shell_must_be_an_absolute_program() {
        assert!(usable(Path::new(SH)));
        assert!(!usable(Path::new("sh")));
        assert!(!usable(Path::new("/bin")));
        assert!(!usable(Path::new("/etc/passwd")));
        assert!(!usable(Path::new("/usr/bin/false")));
        assert!(password_database_shell().is_none_or(|shell| shell.is_absolute()));
    }

    #[test]
    fn terminal_no_profile_skips_the_users_files() {
        let request = LaunchRequest::with_shell(std::env::temp_dir(), ShellKind::Sh);
        let spec = prepare(&request).unwrap();
        assert_eq!(spec.executable, Path::new(SH));
        assert_eq!(spec.login, cfg!(target_os = "macos"));
        let spec = prepare(&request.without_profile()).unwrap();
        assert!(!spec.login);
        assert!(spec.environment.contains(&("ENV".into(), None)));
        let missing = LaunchRequest::shell("/lightline-no-such-folder".into());
        assert!(prepare(&missing).is_err());
    }
}
