//! What differs between systems in how a path is written and compared.

use std::path::Path;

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
}
