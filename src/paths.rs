//! What differs between systems in how a path is written and compared, and in
//! whose a file or folder is.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The same text for every way to write one file's path: Windows takes `/`
/// for `\`, and canonicalize() puts `\\?\` before a path there. Windows and
/// macOS don't tell capitals from small letters in names; Linux does.
pub fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        let text = text.replace('/', "\\");
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase()
    } else if cfg!(target_os = "macos") {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// `path` with `/` between the names, as Git writes it. Elsewhere than on
/// Windows a `\` belongs to a name.
pub fn with_slashes(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// Whether two names are one to the system.
pub fn same_name(a: &str, b: &str) -> bool {
    if cfg!(target_os = "linux") {
        a == b
    } else {
        a.eq_ignore_ascii_case(b)
    }
}

/// LightLine's folder `name` among the temporary files, made if needed.
#[cfg(windows)]
pub fn temp_folder(name: &str) -> io::Result<PathBuf> {
    // Each user has temporary files of their own.
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// LightLine's folder `name` among the temporary files, made if needed.
/// Linux has one place for all users: there it is a folder that no other user
/// can write to, read, or have made in advance.
#[cfg(not(windows))]
pub fn temp_folder(name: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let user = unsafe { libc::getuid() };
    let folder = std::env::temp_dir().join(format!("{name}-{user}"));
    // It is mostly there already; what is there is what counts.
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&folder);
    // A link isn't followed.
    let found = std::fs::symlink_metadata(&folder)?;
    if !found.is_dir() || found.uid() != user || found.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} is open to other users; delete it and try again",
            folder.display()
        )));
    }
    Ok(folder)
}

static WORKSPACE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The folder the user opened, whose programs `may_run_from` allows.
pub fn set_workspace(root: Option<&Path>) {
    *WORKSPACE.lock().unwrap_or_else(|e| e.into_inner()) = root.map(Path::to_path_buf);
}

/// Whether programs in `folder/name` (`.venv`, `node_modules`) may be run
/// when nobody chose them. The search for one goes up from a file, past what
/// the user opened, and a folder such as /tmp belongs to everyone. So, as Git
/// does for a repository, on Linux and macOS both must belong to this user or
/// to the system, unless they are in the workspace.
pub fn may_run_from(folder: &Path, name: &str) -> bool {
    let workspace = WORKSPACE.lock().unwrap_or_else(|e| e.into_inner());
    workspace
        .as_deref()
        .is_some_and(|root| folder.starts_with(root))
        || (is_own(folder) && is_own(&folder.join(name)))
}

#[cfg(windows)]
fn is_own(_path: &Path) -> bool {
    true
}

#[cfg(not(windows))]
fn is_own(path: &Path) -> bool {
    belongs_to(path, unsafe { libc::getuid() })
}

/// Whether `path`, and what it links to, belongs to `user` or to root.
#[cfg(not(windows))]
fn belongs_to(path: &Path, user: libc::uid_t) -> bool {
    use std::os::unix::fs::MetadataExt;
    [std::fs::symlink_metadata(path), std::fs::metadata(path)]
        .into_iter()
        .all(|found| found.is_ok_and(|found| found.uid() == user || found.uid() == 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_as_the_system_does() {
        let same = |a: &str, b: &str| key(Path::new(a)) == key(Path::new(b));
        assert!(same("/work/a.rs", "/work/a.rs"));
        assert_eq!(same("/work/A.rs", "/work/a.rs"), !cfg!(target_os = "linux"));
        assert_eq!(same(r"\\?\C:\work\a.rs", "c:/Work/a.rs"), cfg!(windows));
        let shown = with_slashes(Path::new(r"src\a.rs"));
        assert_eq!(shown == "src/a.rs", cfg!(windows));
    }

    #[cfg(not(windows))]
    #[test]
    fn a_temp_folder_is_this_users_alone() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let name = format!("lightline-private-{}", std::process::id());
        let folder = temp_folder(&name).unwrap();
        assert_eq!(std::fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        assert_eq!(temp_folder(&name).unwrap(), folder);
        // Open to others, or a link to somewhere else.
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(temp_folder(&name).is_err());
        std::fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink("/", &folder).unwrap();
        assert!(temp_folder(&name).is_err());
        std::fs::remove_file(&folder).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn only_folders_of_this_user_or_the_system_are_trusted() {
        let user = unsafe { libc::getuid() };
        let folder = temp_folder(&format!("lightline-own-{}", std::process::id())).unwrap();
        assert!(belongs_to(&folder, user));
        assert!(belongs_to(Path::new("/usr/bin"), user));
        assert!(!belongs_to(&folder.join("missing"), user));
        // Root owns what it makes, and root's is trusted by all.
        assert_eq!(belongs_to(&folder, user + 1), user == 0);
        std::fs::remove_dir(&folder).unwrap();
    }
}
