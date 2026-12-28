//! The PATH programs are looked up in, and are started with.
//!
//! On Windows, and for a LightLine started from a terminal, that is its own.
//! Started from the Dock or a desktop's menu, on Linux and macOS, it has
//! only the system's folders: what the user's shell adds (Homebrew, nvm,
//! cargo, pyenv) isn't there. The shell itself is then asked, once, by the
//! first thread that needs the answer and may wait for it (`complete`), so
//! nothing starts at launch. Until it has answered, or if it doesn't, the
//! folders such tools are mostly in stand in for it.
//!
//! On Linux and macOS its empty and relative entries are left out wherever it
//! comes from. They mean the folder a program is started in, which is mostly
//! the workspace: a `clangd` in a project someone else made would be run.

use std::ffi::OsString;

/// The PATH as it is known by now. Never waits.
#[cfg(windows)]
pub fn path() -> Option<OsString> {
    std::env::var_os("PATH")
}

/// Whether `path` is the user's own, or as close to it as it will get.
#[cfg(windows)]
pub fn is_complete() -> bool {
    true
}

/// Asks the shell if it is needed and hasn't been done. That can take
/// seconds: never call it on the window's thread.
#[cfg(windows)]
pub fn complete() {}

#[cfg(not(windows))]
pub use shell::{complete, for_programs, is_complete, path};

#[cfg(not(windows))]
mod shell {
    use super::*;
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{OnceLock, mpsc};
    use std::time::Duration;

    /// Loading nvm alone can take a second or two.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// What the shell answered, with the rest of LightLine's own PATH; None
    /// inside when it didn't answer.
    static ANSWER: OnceLock<Option<OsString>> = OnceLock::new();

    /// A terminal says which one it is; a desktop doesn't. `linux` is the
    /// console a desktop may have been started from.
    fn from_terminal() -> bool {
        static FROM: OnceLock<bool> = OnceLock::new();
        *FROM.get_or_init(|| {
            std::env::var_os("TERM")
                .is_some_and(|term| !["", "dumb", "linux"].iter().any(|none| term == *none))
        })
    }

    pub fn path() -> Option<OsString> {
        match ANSWER.get() {
            Some(Some(path)) => Some(path.clone()),
            _ if from_terminal() => own_absolute().clone(),
            _ => Some(stand_in().clone()),
        }
    }

    /// The PATH to start a program with, when LightLine's own won't do: npm's
    /// launchers look for `node` in it, and a bare name is looked up in it.
    pub fn for_programs() -> Option<OsString> {
        path().filter(|path| std::env::var_os("PATH").as_ref() != Some(path))
    }

    pub fn is_complete() -> bool {
        from_terminal() || ANSWER.get().is_some()
    }

    pub fn complete() {
        if !from_terminal() {
            ANSWER.get_or_init(|| {
                let said = ask(crate::terminal::user_shell(), PATIENCE)?;
                Some(merged(said, own()))
            });
        }
    }

    const SYSTEM: &str = "/usr/local/bin:/usr/bin:/bin";

    fn own() -> OsString {
        std::env::var_os("PATH").unwrap_or_else(|| SYSTEM.into())
    }

    /// LightLine's own PATH, without the entries that aren't absolute.
    fn own_absolute() -> &'static Option<OsString> {
        static PATH: OnceLock<Option<OsString>> = OnceLock::new();
        PATH.get_or_init(|| std::env::var_os("PATH").map(absolute))
    }

    /// `path` as it is if all its entries are absolute.
    fn absolute(path: OsString) -> OsString {
        if std::env::split_paths(&path).all(|folder| folder.is_absolute()) {
            path
        } else {
            merged(path, OsString::new())
        }
    }

    /// LightLine's own PATH and the folders tools are mostly in.
    fn stand_in() -> &'static OsString {
        static FOLDERS: OnceLock<OsString> = OnceLock::new();
        FOLDERS.get_or_init(|| {
            let mut folders: Vec<PathBuf> = [
                "/opt/homebrew/bin",
                "/home/linuxbrew/.linuxbrew/bin",
                "/usr/local/bin",
                "/usr/local/go/bin",
            ]
            .map(PathBuf::from)
            .into();
            if let Some(home) = std::env::var_os("HOME") {
                let home = PathBuf::from(home);
                folders.extend(
                    [
                        ".local/bin",
                        ".cargo/bin",
                        "go/bin",
                        ".pyenv/shims",
                        ".asdf/shims",
                        ".local/share/mise/shims",
                        ".volta/bin",
                    ]
                    .map(|folder| home.join(folder)),
                );
            }
            folders.retain(|folder| folder.is_dir());
            let folders = std::env::join_paths(folders).unwrap_or_default();
            merged(own(), folders)
        })
    }

    /// The folders of `first`, then those of `second` that it doesn't have.
    /// Relative ones are left out: they would mean a folder of the workspace.
    fn merged(first: OsString, second: OsString) -> OsString {
        let mut folders: Vec<PathBuf> = Vec::new();
        for path in [&first, &second] {
            for folder in std::env::split_paths(path) {
                if folder.is_absolute() && !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
        if folders.is_empty() {
            // An empty PATH means the current folder.
            return SYSTEM.into();
        }
        std::env::join_paths(folders).unwrap_or_else(|_| SYSTEM.into())
    }

    /// Starts `shell` as a terminal would, with the user's files read, and
    /// has it print its PATH. None if it takes longer than `patience`.
    fn ask(shell: &Path, patience: Duration) -> Option<OsString> {
        // Around the answer: the user's files may print things of their own.
        const MARK: &str = "--lightline-path--";
        // `printenv` shows it in one form, whatever the shell calls a list.
        let question = format!("echo {MARK}; /usr/bin/printenv PATH; echo {MARK}");
        let name = shell.file_name()?.to_string_lossy();
        // nvm and the like are set up in the files of interactive shells,
        // Homebrew in those of login shells.
        let options: &[&str] = match &*name {
            "pwsh" => &["-Login", "-Command"],
            // They take no `-l` beside other options.
            "csh" | "tcsh" => &["-i", "-c"],
            _ => &["-l", "-i", "-c"],
        };
        let mut command = Command::new(shell);
        command
            .args(options)
            .arg(question)
            .env("TERM", "dumb")
            // For files that ask, or start something, in a real terminal only.
            .env("LIGHTLINE_RESOLVING_ENVIRONMENT", "1")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        crate::jobs::background(&mut command);
        command.env("PATH", own());
        let mut child = command.spawn().ok()?;
        let tree = crate::jobs::ProcessTree::new(&child);
        let mut output = child.stdout.take()?;
        let (answered, answers) = mpsc::channel();
        // Not until the end of the output: a daemon that the user's files
        // started may keep it open for good.
        std::thread::spawn(move || {
            let (mut said, mut buffer) = (Vec::new(), [0; 4096]);
            while let Ok(count @ 1..) = output.read(&mut buffer) {
                said.extend_from_slice(&buffer[..count]);
                if let Some(path) = answer(&said, MARK) {
                    let _ = answered.send(path);
                    return;
                }
            }
        });
        let path = answers.recv_timeout(patience).ok();
        tree.kill();
        let _ = child.wait();
        path
    }

    fn answer(said: &[u8], mark: &str) -> Option<OsString> {
        let mut lines = said.split(|&byte| byte == b'\n');
        lines.find(|line| line.ends_with(mark.as_bytes()))?;
        let path = lines.next()?;
        let whole = lines.next()?.starts_with(mark.as_bytes());
        (whole && path.starts_with(b"/")).then(|| OsString::from_vec(path.to_vec()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::ffi::OsStrExt;
        use std::time::Instant;

        /// A "shell" that runs `script` whatever it is asked.
        fn shell(name: &str, script: &str) -> PathBuf {
            use std::io::Write;
            let folder =
                std::env::temp_dir().join(format!("lightline-shell-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let shell = folder.join("sh");
            // Written by another program. A copy of the open file that a test
            // beside this one passes on, starting a program of its own, would
            // make starting this one fail: "Text file busy".
            let mut writer = Command::new("/bin/sh")
                .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
                .arg(&shell)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let mut input = writer.stdin.take().unwrap();
            writeln!(input, "#!/bin/sh\n{script}").unwrap();
            drop(input);
            assert!(writer.wait().unwrap().success());
            shell
        }

        fn remove(shell: &Path) {
            std::fs::remove_dir_all(shell.parent().unwrap()).unwrap();
        }

        #[test]
        fn the_shell_says_its_path_among_other_things() {
            // As a shell does: its own files first, then the command.
            let chatty = shell(
                "chatty",
                "echo Welcome; PATH=/opt/tools/bin:$PATH; export PATH; printf 'no newline'\n\
                 while [ $# -gt 1 ]; do shift; done; eval \"$1\"",
            );
            let path = ask(&chatty, PATIENCE).unwrap();
            assert!(path.as_bytes().starts_with(b"/opt/tools/bin:"), "{path:?}");
            remove(&chatty);
        }

        #[test]
        fn a_shell_that_hangs_or_says_nothing_is_given_up() {
            // What it started holds its output open, and must not hold us.
            let stuck = shell("stuck", "sleep 1000 & sleep 1000");
            let started = Instant::now();
            assert_eq!(ask(&stuck, Duration::from_millis(200)), None);
            assert!(started.elapsed() < Duration::from_secs(60));
            remove(&stuck);
            let silent = shell("silent", "exit 1");
            assert_eq!(ask(&silent, PATIENCE), None);
            remove(&silent);
            assert_eq!(ask(Path::new("/lightline-no-such-shell"), PATIENCE), None);
        }

        #[test]
        fn only_a_whole_answer_counts() {
            let mark = "--m--";
            let path = |said: &str| answer(said.as_bytes(), mark);
            assert_eq!(path("hi --m--\n/a:/b\n--m--\n"), Some("/a:/b".into()));
            assert_eq!(path("--m--\n/a:/b\n"), None);
            assert_eq!(path("--m--\n\n--m--\n"), None);
            assert_eq!(path("/a:/b\n"), None);
        }

        #[test]
        fn paths_are_merged_in_order_without_relative_folders() {
            let merge = |a: &str, b: &str| merged(a.into(), b.into()).into_string().unwrap();
            assert_eq!(merge("/a:.:/b::/a", "/b:/c:bin"), "/a:/b:/c");
            assert_eq!(merge("", "/usr/bin"), "/usr/bin");
            assert_eq!(merge(".:bin", ""), SYSTEM);
            let own = |path: &str| absolute(path.into()).into_string().unwrap();
            assert_eq!(own("/a:/b:/a"), "/a:/b:/a");
            assert_eq!(own("/a:.:/b"), "/a:/b");
            assert_eq!(own("/a:"), "/a");
            assert_eq!(own(""), SYSTEM);
        }
    }
}
