//! Help → Check for Updates: asks GitHub for LightLine's latest release.
//!
//! The network is used only when the user chooses the command: nothing is
//! checked at startup or in the background, and nothing is downloaded or
//! replaced. The answer says whether a newer version exists and where its
//! release page is; the UI offers to open that page.

use std::path::Path;
use std::time::Duration;

/// GitHub's "latest release" API for LightLine. A debug build can point it
/// elsewhere with `LIGHTLINE_UPDATE_URL`, for testing without GitHub.
const LATEST_URL: &str = "https://api.github.com/repos/mehmoodulhaq570/LightLine/releases/latest";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
// GitHub's answer for one release is a few KB plus the release notes.
const ANSWER_LIMIT: u64 = 256 * 1024;

/// The newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Without the tag's leading `v`, e.g. `0.18.0`.
    pub version: String,
    /// The release's page on GitHub, with its downloads and notes.
    pub page: String,
}

/// How this copy of LightLine was installed, which decides how to update it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// The setup wizard (`lightline-setup.exe`): its uninstaller sits beside
    /// the exe. A newer setup updates it in place.
    Installer,
    /// Scoop manages the file; `scoop update lightline` updates it.
    Scoop,
    /// A downloaded exe kept anywhere; the user replaces it.
    Portable,
}

/// Asks GitHub for the latest release. Blocks: run it on a worker.
pub fn latest_release() -> Result<Release, String> {
    let url = latest_url();
    let mut response = ureq::get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "LightLine")
        .config()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .call()
        .map_err(|error| crate::extensions::network_reason(&error, &url))?;
    let text = response
        .body_mut()
        .with_config()
        .limit(ANSWER_LIMIT)
        .read_to_string()
        .map_err(|error| crate::extensions::network_reason(&error, &url))?;
    parse_release(&text)
}

fn latest_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("LIGHTLINE_UPDATE_URL") {
        return url;
    }
    LATEST_URL.to_string()
}

/// Reads the tag and page from GitHub's release JSON.
pub fn parse_release(text: &str) -> Result<Release, String> {
    let json: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| "GitHub's answer about the latest release couldn't be read".to_string())?;
    let tag = json["tag_name"]
        .as_str()
        .ok_or("GitHub's answer has no release version")?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    if version.is_empty() || !version.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(format!(
            "GitHub's latest release has an unexpected version: {tag}"
        ));
    }
    let page = json["html_url"]
        .as_str()
        .filter(|page| page.starts_with("https://github.com/"))
        .map(str::to_string)
        .unwrap_or_else(|| {
            format!("https://github.com/mehmoodulhaq570/LightLine/releases/tag/{tag}")
        });
    Ok(Release { version, page })
}

/// Whether `latest` is a newer version than `current` (`0.18.0` > `0.17.2`).
/// A release is newer than its own pre-release (`0.18.0` > `0.18.0-rc.1`).
pub fn is_newer(latest: &str, current: &str) -> bool {
    use crate::extensions::lightline_list::newer;
    newer(latest, current)
        || (!newer(current, latest) && current.contains('-') && !latest.contains('-'))
}

/// How the exe at `exe` was installed, from where it lives.
pub fn install_kind(exe: &Path) -> InstallKind {
    let lower = exe.to_string_lossy().to_lowercase().replace('/', "\\");
    if lower.contains("\\scoop\\apps\\") {
        return InstallKind::Scoop;
    }
    let installed = exe
        .parent()
        .is_some_and(|dir| dir.join("unins000.exe").is_file());
    if installed {
        InstallKind::Installer
    } else {
        InstallKind::Portable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_read_from_githubs_answer() {
        let answer = r#"{"tag_name": "v0.18.0", "name": "LightLine 0.18.0",
            "html_url": "https://github.com/mehmoodulhaq570/LightLine/releases/tag/v0.18.0",
            "body": "notes", "assets": []}"#;
        assert_eq!(
            parse_release(answer),
            Ok(Release {
                version: "0.18.0".into(),
                page: "https://github.com/mehmoodulhaq570/LightLine/releases/tag/v0.18.0".into(),
            })
        );
    }

    #[test]
    fn an_odd_answer_is_an_error_or_a_safe_page() {
        assert!(parse_release("not json").is_err());
        assert!(parse_release(r#"{"message": "Not Found"}"#).is_err());
        assert!(parse_release(r#"{"tag_name": "nightly"}"#).is_err());
        // A page that isn't on GitHub is never opened; the tag's page is used.
        let release =
            parse_release(r#"{"tag_name": "v1.2.3", "html_url": "https://example.com/x"}"#)
                .unwrap();
        assert_eq!(
            release.page,
            "https://github.com/mehmoodulhaq570/LightLine/releases/tag/v1.2.3"
        );
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.18.0", "0.17.0"));
        assert!(is_newer("0.17.10", "0.17.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.17.0", "0.17.0"));
        assert!(!is_newer("0.16.5", "0.17.0"));
        assert!(is_newer("0.18.0", "0.18.0-rc.1"));
        assert!(!is_newer("0.18.0-rc.1", "0.18.0"));
        assert!(!is_newer("0.18.0-rc.1", "0.18.0-rc.1"));
        assert!(!is_newer("0.17.0", "0.18.0-rc.1"));
    }

    #[test]
    fn the_install_kind_comes_from_where_the_exe_lives() {
        assert_eq!(
            install_kind(Path::new(
                r"C:\Users\me\scoop\apps\lightline\current\lightline.exe"
            )),
            InstallKind::Scoop
        );
        let dir = std::env::temp_dir().join(format!("lightline-kind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("lightline.exe");
        assert_eq!(install_kind(&exe), InstallKind::Portable);
        std::fs::write(dir.join("unins000.exe"), b"").unwrap();
        assert_eq!(install_kind(&exe), InstallKind::Installer);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Hits the real GitHub API: `cargo test --lib updates -- --ignored`.
    #[test]
    #[ignore]
    fn the_real_latest_release_can_be_read() {
        let release = latest_release().unwrap();
        assert!(release.version.starts_with(|c: char| c.is_ascii_digit()));
        assert!(release.page.starts_with("https://github.com/"));
    }
}
