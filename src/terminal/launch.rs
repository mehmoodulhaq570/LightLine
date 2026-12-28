#[cfg(not(windows))]
use super::shells;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShellKind {
    #[cfg_attr(windows, default)]
    PowerShell,
    CommandPrompt,
    GitBash,
    Wsl,
    /// The rest are for Linux and macOS. This is whatever `$SHELL` names
    /// when a terminal opens, so another PC, or `chsh`, changes it.
    #[cfg_attr(not(windows), default)]
    UserShell,
    Bash,
    Zsh,
    Fish,
    Sh,
}

impl ShellKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::CommandPrompt => "Command Prompt",
            Self::GitBash => "Git Bash",
            Self::Wsl => "WSL",
            _ => self.tag(),
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            Self::PowerShell => "pwsh",
            Self::CommandPrompt => "cmd",
            Self::GitBash | Self::Bash => "bash",
            Self::Wsl => "wsl",
            #[cfg(windows)]
            Self::UserShell => "shell",
            #[cfg(not(windows))]
            Self::UserShell => shells::user_shell_name(),
            Self::Zsh => "zsh",
            Self::Fish => "fish",
            Self::Sh => "sh",
        }
    }

    /// What `terminalDefaultProfile` in settings.json says for it.
    pub fn setting(&self) -> &'static str {
        match self {
            Self::UserShell => "default",
            _ => self.name(),
        }
    }

    /// The kind `setting` means. One of another system is kept, so saving
    /// settings that several PCs share doesn't change it; `new_terminal`
    /// starts the default for it.
    pub fn from_setting(setting: &str) -> Self {
        let setting = setting.trim().to_ascii_lowercase();
        match setting.as_str() {
            "cmd" | "command prompt" | "commandprompt" => return Self::CommandPrompt,
            "gitbash" | "git bash" => return Self::GitBash,
            "wsl" => return Self::Wsl,
            _ => {}
        }
        #[cfg(windows)]
        match setting.as_str() {
            "bash" => Self::GitBash,
            _ => Self::PowerShell,
        }
        #[cfg(not(windows))]
        match setting.as_str() {
            "powershell" | "pwsh" => Self::PowerShell,
            "bash" => Self::Bash,
            "zsh" => Self::Zsh,
            "fish" => Self::Fish,
            "sh" => Self::Sh,
            _ => Self::UserShell,
        }
    }

    /// The shell that commands LightLine types itself are written for.
    pub fn for_commands() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Sh
        }
    }

    /// The shells to choose from. On Windows those that aren't installed
    /// are listed too, greyed out.
    pub fn all() -> &'static [ShellKind] {
        #[cfg(windows)]
        {
            &[
                ShellKind::PowerShell,
                ShellKind::CommandPrompt,
                ShellKind::GitBash,
                ShellKind::Wsl,
            ]
        }
        #[cfg(not(windows))]
        {
            shells::offered()
        }
    }

    pub fn is_available(&self) -> bool {
        self.resolve().is_ok()
    }

    pub fn resolve(&self) -> Result<PathBuf, String> {
        #[cfg(not(windows))]
        {
            shells::resolve(*self)
        }
        #[cfg(windows)]
        match self {
            Self::PowerShell => resolve_powershell(),
            Self::CommandPrompt => resolve_cmd(),
            Self::GitBash => resolve_git_bash(),
            Self::Wsl => resolve_wsl(),
            _ => Err("it is not a Windows shell".into()),
        }
    }
}

#[derive(Clone, Debug)]
pub enum LaunchRequest {
    Shell {
        cwd: PathBuf,
        shell_kind: ShellKind,
        no_profile: bool,
    },
    /// Only for a live test, so far: Run uses `Run`.
    #[cfg(windows)]
    Python {
        interpreter: PathBuf,
        script: PathBuf,
        cwd: PathBuf,
        no_profile: bool,
    },
    Run {
        cwd: PathBuf,
        /// In PowerShell's language on Windows, in sh's elsewhere (see
        /// `RunPlan::shell_command`).
        command: String,
    },
}

impl LaunchRequest {
    pub fn shell(cwd: PathBuf) -> Self {
        Self::Shell {
            cwd,
            shell_kind: ShellKind::default(),
            no_profile: false,
        }
    }

    pub fn with_shell(cwd: PathBuf, shell_kind: ShellKind) -> Self {
        Self::Shell {
            cwd,
            shell_kind,
            no_profile: false,
        }
    }

    #[cfg(windows)]
    pub fn python(interpreter: PathBuf, script: PathBuf, cwd: PathBuf) -> Self {
        Self::Python {
            interpreter,
            script,
            cwd,
            no_profile: false,
        }
    }

    pub fn without_profile(mut self) -> Self {
        match &mut self {
            Self::Shell { no_profile, .. } => *no_profile = true,
            #[cfg(windows)]
            Self::Python { no_profile, .. } => *no_profile = true,
            Self::Run { .. } => {}
        }
        self
    }
}

#[derive(Clone, Debug)]
pub struct LaunchSpec {
    pub executable: PathBuf,
    pub arguments: Vec<OsString>,
    pub cwd: PathBuf,
    // Child-only overrides. None removes an inherited value (case-insensitively on Windows).
    pub environment: Vec<(OsString, Option<OsString>)>,
    /// Started as a login shell, which reads the files of one.
    #[cfg(not(windows))]
    pub login: bool,
}

// This helper does filesystem discovery. TerminalService calls it on its owner thread.
// An unprovisioned Windows Store execution alias (e.g. a pwsh.exe stub under
// WindowsApps for a user who never actually installed PowerShell 7 from the
// Store) is a 0-byte reparse point. It satisfies is_file() but does not
// reliably launch through CreateProcess with a redirected/ConPTY handle set —
// the process can exit almost immediately instead of running interactively.
// A real PowerShell executable is always well over 0 bytes, so this is a
// cheap, reliable way to tell a working install from a dangling stub.
fn is_real_executable(path: &Path) -> bool {
    path.is_file() && std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0)
}

pub fn resolve_powershell() -> Result<PathBuf, String> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for directory in std::env::split_paths(&paths) {
        // Empty or relative PATH entries must not turn a workspace file into the shell.
        // WindowsApps execution aliases are deliberately eligible, provided they
        // are actually provisioned (see is_real_executable).
        if directory.is_absolute() {
            let path = directory.join("pwsh.exe");
            if is_real_executable(&path) {
                return Ok(path);
            }
        }
    }
    for root in ["ProgramW6432", "ProgramFiles"] {
        if let Some(root) = std::env::var_os(root) {
            let directory = PathBuf::from(root).join("PowerShell");
            if let Ok(entries) = std::fs::read_dir(directory) {
                let mut candidates: Vec<_> = entries
                    .flatten()
                    .map(|entry| entry.path().join("pwsh.exe"))
                    .filter(|path| is_real_executable(path))
                    .collect();
                candidates.sort();
                if let Some(path) = candidates.pop() {
                    return Ok(path);
                }
            }
        }
    }
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR"));
    if let Some(root) = root {
        let path = PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if path.is_absolute() && is_real_executable(&path) {
            return Ok(path);
        }
    }
    Err("PowerShell was not found in PATH, installed PowerShell directories, or System32".into())
}

pub fn resolve_cmd() -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| "C:\\Windows".into());
    let path = PathBuf::from(root).join("System32").join("cmd.exe");
    if is_real_executable(&path) {
        return Ok(path);
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for directory in std::env::split_paths(&paths) {
        if directory.is_absolute() {
            let candidate = directory.join("cmd.exe");
            if is_real_executable(&candidate) {
                return Ok(candidate);
            }
        }
    }
    Err("Command Prompt (cmd.exe) was not found in System32 or PATH".into())
}

pub fn resolve_git_bash() -> Result<PathBuf, String> {
    for root_var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = std::env::var_os(root_var) {
            let candidate = PathBuf::from(&root)
                .join("Git")
                .join("bin")
                .join("bash.exe");
            if is_real_executable(&candidate) {
                return Ok(candidate);
            }
            let candidate_usr = PathBuf::from(&root)
                .join("Git")
                .join("usr")
                .join("bin")
                .join("bash.exe");
            if is_real_executable(&candidate_usr) {
                return Ok(candidate_usr);
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(&local)
            .join("Programs")
            .join("Git")
            .join("bin")
            .join("bash.exe");
        if is_real_executable(&candidate) {
            return Ok(candidate);
        }
    }
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for directory in std::env::split_paths(&paths) {
        if directory.is_absolute() {
            if directory.join("git.exe").is_file()
                && let Some(parent) = directory.parent()
            {
                let candidate = parent.join("bin").join("bash.exe");
                if is_real_executable(&candidate) {
                    return Ok(candidate);
                }
                let candidate_usr = parent.join("usr").join("bin").join("bash.exe");
                if is_real_executable(&candidate_usr) {
                    return Ok(candidate_usr);
                }
            }
            let candidate = directory.join("bash.exe");
            if is_real_executable(&candidate) {
                let lower = candidate.to_string_lossy().to_ascii_lowercase();
                if !lower.contains("system32") {
                    return Ok(candidate);
                }
            }
        }
    }
    Err("Git Bash was not found in standard installation paths or PATH".into())
}

pub fn resolve_wsl() -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| "C:\\Windows".into());
    let path = PathBuf::from(root).join("System32").join("wsl.exe");
    let found = if is_real_executable(&path) {
        Some(path)
    } else {
        let paths = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&paths)
            .filter(|directory| directory.is_absolute())
            .map(|directory| directory.join("wsl.exe"))
            .find(|candidate| is_real_executable(candidate))
    };
    let Some(path) = found else {
        return Err("WSL (wsl.exe) was not found in System32 or PATH".into());
    };
    // wsl.exe ships with Windows even when WSL has never been set up; without
    // an installed distribution it only prints install instructions.
    if !wsl_has_distribution() {
        // Docker Desktop's internal distributions don't count (see
        // is_user_distribution).
        return Err("no Linux distribution installed; run `wsl --install`".into());
    }
    Ok(path)
}

fn wsl_has_distribution() -> bool {
    wsl_distribution_names()
        .iter()
        .any(|name| is_user_distribution(name))
}

// Docker Desktop registers its own internal distributions (docker-desktop,
// docker-desktop-data). A shell there is Docker's minimal VM, not a Linux
// environment the user installed, so it doesn't make WSL "available".
fn is_user_distribution(name: &str) -> bool {
    !name.to_ascii_lowercase().starts_with("docker-desktop")
}

// Installed distributions are registered as subkeys of this key, each with
// a DistributionName value. Reading the registry is instant, unlike running
// `wsl -l`, which matters because availability is checked every time the
// shell menu opens.
#[cfg(windows)]
fn wsl_distribution_names() -> Vec<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
        RegOpenKeyExW,
    };
    let wide = |text: &str| {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let root = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss");
    let value = wide("DistributionName");
    let mut names = Vec::new();
    let mut key: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, root.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return names;
        }
        for index in 0u32.. {
            let mut subkey = [0u16; 256];
            let mut subkey_len = subkey.len() as u32;
            let status = RegEnumKeyExW(
                key,
                index,
                subkey.as_mut_ptr(),
                &mut subkey_len,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if status != 0 {
                break;
            }
            let mut name = [0u16; 256];
            let mut size = std::mem::size_of_val(&name) as u32;
            if RegGetValueW(
                key,
                subkey.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                name.as_mut_ptr().cast(),
                &mut size,
            ) == 0
            {
                // `size` is in bytes and includes the terminating NUL.
                let len = (size as usize / 2).saturating_sub(1);
                names.push(String::from_utf16_lossy(&name[..len]));
            }
        }
        RegCloseKey(key);
    }
    names
}

#[cfg(not(windows))]
fn wsl_distribution_names() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn prepare_launch(request: &LaunchRequest) -> Result<LaunchSpec, String> {
    shells::prepare(request)
}

#[cfg(windows)]
pub fn prepare_launch(request: &LaunchRequest) -> Result<LaunchSpec, String> {
    let shell_kind = match request {
        LaunchRequest::Shell { shell_kind, .. } => *shell_kind,
        LaunchRequest::Python { .. } | LaunchRequest::Run { .. } => ShellKind::PowerShell,
    };
    let executable = shell_kind.resolve()?;
    prepare_with_shell(request, executable, shell_kind)
}

#[cfg(windows)]
fn prepare_with_shell(
    request: &LaunchRequest,
    executable: PathBuf,
    shell_kind: ShellKind,
) -> Result<LaunchSpec, String> {
    let (cwd, no_profile) = match request {
        LaunchRequest::Shell {
            cwd, no_profile, ..
        }
        | LaunchRequest::Python {
            cwd, no_profile, ..
        } => (cwd, *no_profile),
        LaunchRequest::Run { cwd, .. } => (cwd, true),
    };
    let cwd = absolute_existing(cwd, true)?;
    let mut spec = LaunchSpec {
        executable,
        arguments: match shell_kind {
            ShellKind::PowerShell => vec![OsString::from("-NoLogo")],
            ShellKind::CommandPrompt => Vec::new(),
            ShellKind::GitBash => vec![OsString::from("--login"), OsString::from("-i")],
            _ => Vec::new(),
        },
        cwd,
        environment: Vec::new(),
    };
    if no_profile && shell_kind == ShellKind::PowerShell {
        spec.arguments.push(OsString::from("-NoProfile"));
    }
    if let LaunchRequest::Python {
        interpreter,
        script,
        ..
    } = request
    {
        reject_pythonw(interpreter)?;
        let interpreter = absolute_existing(interpreter, false)?;
        let script = absolute_existing(script, false)?;
        let command = python_command(&interpreter, &script, &spec.cwd)?;
        spec.arguments.extend([
            OsString::from("-NoExit"),
            OsString::from("-EncodedCommand"),
            OsString::from(encode_powershell_command(&command)),
        ]);
        spec.environment = python_environment(&interpreter, std::env::var_os("PATH").as_deref())?;
    }
    if let LaunchRequest::Run { command, .. } = request {
        reject_nul(OsStr::new(command))?;
        spec.arguments.extend([
            OsString::from("-EncodedCommand"),
            OsString::from(encode_powershell_command(command)),
        ]);
    }
    Ok(spec)
}

pub(super) fn absolute_existing(path: &Path, directory: bool) -> Result<PathBuf, String> {
    if (directory && !path.is_dir()) || (!directory && !path.is_file()) {
        return Err(format!(
            "{} does not exist or has the wrong type",
            path.display()
        ));
    }
    reject_nul(path.as_os_str())?;
    std::path::absolute(path)
        .map_err(|error| format!("Could not resolve {}: {error}", path.display()))
}

fn reject_pythonw(path: &Path) -> Result<(), String> {
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if stem.starts_with("pythonw") {
        Err("pythonw cannot run in an interactive terminal; select python.exe".into())
    } else {
        Ok(())
    }
}

pub(super) fn os_wide(value: &OsStr) -> Vec<u16> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        value.encode_wide().collect()
    }
    #[cfg(not(windows))]
    {
        value.to_string_lossy().encode_utf16().collect()
    }
}

pub(super) fn reject_nul(value: &OsStr) -> Result<(), String> {
    if os_wide(value).contains(&0) {
        Err("Paths and arguments cannot contain NUL".into())
    } else {
        Ok(())
    }
}

/// `value` as sh reads it back: in single quotes, where nothing but the
/// quote itself means anything.
pub fn sh_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The same for a path or argument, which a command can only hold as UTF-8.
pub fn sh_quoted(value: &OsStr) -> Result<String, String> {
    reject_nul(value)?;
    value
        .to_str()
        .map(sh_literal)
        .ok_or_else(|| format!("{} is not UTF-8", value.to_string_lossy()))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        result.push(ALPHABET[((word >> 18) & 63) as usize] as char);
        result.push(ALPHABET[((word >> 12) & 63) as usize] as char);
        result.push(if chunk.len() > 1 {
            ALPHABET[((word >> 6) & 63) as usize] as char
        } else {
            '='
        });
        result.push(if chunk.len() > 2 {
            ALPHABET[(word & 63) as usize] as char
        } else {
            '='
        });
    }
    result
}

pub fn encode_powershell_command(command: &str) -> String {
    base64(
        &command
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    )
}

// PowerShell treats several smart quotes as syntax too. Encoding each path as
// data avoids *all* quote/dollar/backtick/semicolon interpolation, not just ASCII '.
pub fn powershell_path_expression(path: &Path) -> Result<String, String> {
    reject_nul(path.as_os_str())?;
    let bytes: Vec<_> = os_wide(path.as_os_str())
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(format!(
        "([System.Text.Encoding]::Unicode.GetString([System.Convert]::FromBase64String('{}')))",
        base64(&bytes)
    ))
}

pub fn python_command(interpreter: &Path, script: &Path, cwd: &Path) -> Result<String, String> {
    reject_pythonw(interpreter)?;
    let cwd = powershell_path_expression(cwd)?;
    let interpreter = powershell_path_expression(interpreter)?;
    let script = powershell_path_expression(script)?;
    // -ErrorAction Stop prevents running from a different directory if cd fails.
    // No execution-policy changes, activation script, or Invoke-Expression.
    Ok(format!(
        "Set-Location -LiteralPath {cwd} -ErrorAction Stop; & {interpreter} '-u' {script}"
    ))
}

/// The folder of a virtual environment that holds its programs.
#[cfg(any(windows, test))]
const VENV_PROGRAMS: &str = if cfg!(windows) { "Scripts" } else { "bin" };

#[cfg(any(windows, test))]
fn python_environment(
    interpreter: &Path,
    inherited_path: Option<&OsStr>,
) -> Result<Vec<(OsString, Option<OsString>)>, String> {
    let directory = interpreter
        .parent()
        .ok_or("Python interpreter needs a parent directory")?;
    let is_scripts = directory
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(VENV_PROGRAMS));
    let scripts = if is_scripts {
        directory.to_path_buf()
    } else {
        directory.join(VENV_PROGRAMS)
    };
    let mut paths = vec![directory.to_path_buf()];
    if scripts != directory {
        paths.push(scripts);
    }
    if let Some(path) = inherited_path {
        paths.extend(std::env::split_paths(path));
    }
    let path =
        std::env::join_paths(paths).map_err(|error| format!("Invalid child PATH: {error}"))?;
    let venv = if is_scripts {
        directory
            .parent()
            .filter(|root| root.join("pyvenv.cfg").is_file())
            .map(|root| root.as_os_str().to_os_string())
    } else {
        None
    };
    Ok(vec![
        (OsString::from("PATH"), Some(path)),
        (OsString::from("VIRTUAL_ENV"), venv),
        (OsString::from("PYTHONHOME"), None),
    ])
}

// Quote a single CreateProcess/CommandLineToArgvW argument, including trailing backslashes.
pub fn quote_windows_argument(argument: &OsStr) -> Result<Vec<u16>, String> {
    reject_nul(argument)?;
    let mut result = vec![u16::from(b'"')];
    let mut slashes = 0;
    for unit in os_wide(argument) {
        if unit == u16::from(b'\\') {
            slashes += 1;
            continue;
        }
        if unit == u16::from(b'"') {
            result.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2 + 1));
        } else {
            result.extend(std::iter::repeat_n(u16::from(b'\\'), slashes));
        }
        slashes = 0;
        result.push(unit);
    }
    result.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2));
    result.push(u16::from(b'"'));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_desktop_distributions_do_not_count_as_wsl() {
        assert!(!is_user_distribution("docker-desktop"));
        assert!(!is_user_distribution("docker-desktop-data"));
        assert!(!is_user_distribution("Docker-Desktop"));
        assert!(is_user_distribution("Ubuntu"));
        assert!(is_user_distribution("Ubuntu-22.04"));
        assert!(is_user_distribution("dockerized-dev"));
    }

    #[test]
    fn wsl_availability_matches_the_registered_distributions() {
        // Machine-dependent: whatever is installed here, the availability
        // answer must agree with the names read from the registry.
        let names = wsl_distribution_names();
        eprintln!("registered WSL distributions: {names:?}");
        assert_eq!(
            wsl_has_distribution(),
            names.iter().any(|name| is_user_distribution(name))
        );
    }

    fn decode(encoded: &str) -> String {
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bytes = Vec::new();
        for chunk in encoded.as_bytes().chunks(4) {
            let mut value = 0u32;
            for b in chunk {
                value = (value << 6) | alphabet.iter().position(|v| v == b).unwrap_or(0) as u32;
            }
            bytes.push((value >> 16) as u8);
            if chunk[2] != b'=' {
                bytes.push((value >> 8) as u8);
            }
            if chunk[3] != b'=' {
                bytes.push(value as u8);
            }
        }
        String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    #[test]
    fn terminal_python_paths_are_data_not_powershell_source() {
        let malicious = Path::new("C:\\space ' ‘ ’ “ ” `$(); & 界\\script.py");
        let expression = powershell_path_expression(malicious).unwrap();
        let encoded = expression.split('\'').nth(1).unwrap();
        assert_eq!(decode(encoded), malicious.to_string_lossy());
        let command = python_command(
            Path::new("C:\\Python\\python.exe"),
            malicious,
            Path::new("C:\\work [1]"),
        )
        .unwrap();
        assert!(!command.contains("Invoke-Expression"));
        assert!(!command.contains("script.py"));
        assert!(command.contains("-LiteralPath"));
        assert!(command.contains("'-u'"));
        assert_eq!(decode(&encode_powershell_command(&command)), command);
        assert!(python_command(Path::new("pythonw.exe"), malicious, Path::new(".")).is_err());
    }

    #[test]
    fn terminal_windows_argument_quoting() {
        let quote =
            |s: &str| String::from_utf16(&quote_windows_argument(OsStr::new(s)).unwrap()).unwrap();
        assert_eq!(quote(""), "\"\"");
        assert_eq!(quote("a b\\"), "\"a b\\\\\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert!(quote_windows_argument(OsStr::new("a\0b")).is_err());
    }

    #[test]
    fn terminal_sh_quoting() {
        assert_eq!(sh_literal(""), "''");
        assert_eq!(sh_literal("a b$(x)`\\\"\n"), "'a b$(x)`\\\"\n'");
        assert_eq!(sh_literal("it's"), r"'it'\''s'");
        assert_eq!(sh_quoted(OsStr::new("a b")).unwrap(), "'a b'");
        assert!(sh_quoted(OsStr::new("a\0b")).is_err());
    }

    #[test]
    fn shell_settings_round_trip_and_keep_other_systems() {
        for kind in ShellKind::all().iter().copied().chain([
            ShellKind::default(),
            ShellKind::PowerShell,
            ShellKind::CommandPrompt,
            ShellKind::GitBash,
            ShellKind::Wsl,
        ]) {
            assert_eq!(ShellKind::from_setting(kind.setting()), kind);
        }
        assert_eq!(ShellKind::from_setting(" CMD "), ShellKind::CommandPrompt);
        assert_eq!(ShellKind::from_setting("pwsh"), ShellKind::PowerShell);
        assert_eq!(ShellKind::from_setting("nushell"), ShellKind::default());
    }

    #[test]
    fn terminal_no_profile_is_explicit_recovery() {
        let request = LaunchRequest::shell(PathBuf::from("."));
        assert!(matches!(
            request,
            LaunchRequest::Shell {
                no_profile: false,
                ..
            }
        ));
        assert!(matches!(
            request.without_profile(),
            LaunchRequest::Shell {
                no_profile: true,
                ..
            }
        ));
    }

    #[test]
    fn terminal_venv_requires_config_next_to_scripts() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("lightline-venv-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(root.join(VENV_PROGRAMS)).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let interpreter = root.join(VENV_PROGRAMS).join("python.exe");
        assert_eq!(python_environment(&interpreter, None).unwrap()[1].1, None);
        std::fs::write(root.join("pyvenv.cfg"), "home = C:\\Python\n").unwrap();
        let environment = python_environment(&interpreter, None).unwrap();
        assert_eq!(environment[1].1, Some(root.clone().into_os_string()));
        assert_eq!(
            std::env::split_paths(environment[0].1.as_ref().unwrap()).collect::<Vec<_>>(),
            [root.join(VENV_PROGRAMS)]
        );
    }

    #[test]
    fn terminal_unverified_venv_is_not_inherited() {
        let root = std::env::temp_dir().join("lightline-no-venv-config-for-test");
        let interpreter = root.join("python.exe");
        let environment = python_environment(&interpreter, None).unwrap();
        assert_eq!(environment[1], (OsString::from("VIRTUAL_ENV"), None));
        let path = environment[0].1.as_ref().unwrap();
        assert_eq!(
            std::env::split_paths(path).collect::<Vec<_>>(),
            [root.clone(), root.join(VENV_PROGRAMS)]
        );
    }
}
