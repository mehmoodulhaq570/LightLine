//! Help → Check for Updates: asks GitHub for LightLine's latest release.
//!
//! The network is used only when the user chooses the command: nothing is
//! checked at startup or in the background. The answer says whether a newer
//! version exists and where its release page is; the UI offers to open that
//! page. For a copy installed with the setup wizard, the user can also choose
//! to download the new setup: it is checked against the release's
//! `SHA256SUMS.txt` and only then handed to the user to run. LightLine never
//! replaces its own exe.

use std::path::Path;
use std::time::Duration;

/// GitHub's "latest release" API for LightLine. A debug build can point it
/// elsewhere with `LIGHTLINE_UPDATE_URL`, for testing without GitHub.
const LATEST_URL: &str = "https://api.github.com/repos/mehmoodulhaq570/LightLine/releases/latest";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
// GitHub's answer for one release is a few KB plus the release notes.
const ANSWER_LIMIT: u64 = 256 * 1024;
const SUMS_LIMIT: u64 = 64 * 1024;
const SETUP_LIMIT: u64 = 128 * 1024 * 1024;
// A setup is tens of MB, and a slow connection takes minutes.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Where a release's files live. Nothing else is downloaded.
const DOWNLOAD_PREFIX: &str = "https://github.com/mehmoodulhaq570/LightLine/releases/download/";

/// The newest published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Without the tag's leading `v`, e.g. `0.18.0`.
    pub version: String,
    /// The release's page on GitHub, with its downloads and notes.
    pub page: String,
    /// The release's files: `(name, download address)`.
    pub assets: Vec<(String, String)>,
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
    let assets = json["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|asset| {
            let name = asset["name"].as_str()?;
            let url = asset["browser_download_url"].as_str()?;
            Some((name.to_string(), url.to_string()))
        })
        .collect();
    Ok(Release {
        version,
        page,
        assets,
    })
}

/// Downloads the release's file `name` (a setup) into the temp folder and
/// returns its path, but only if its SHA-256 matches the release's
/// `SHA256SUMS.txt`. Blocks: run it on a worker.
pub fn download_setup(release: &Release, name: &str) -> Result<std::path::PathBuf, String> {
    let find = |wanted: &str| {
        release
            .assets
            .iter()
            .find(|(asset, _)| asset == wanted)
            .map(|(_, url)| url.as_str())
            .filter(|url| trusted_url(url))
            .ok_or_else(|| format!("this release has no {wanted} to download"))
    };
    let (setup_url, sums_url) = (find(name)?, find("SHA256SUMS.txt")?);
    let sums = fetch(sums_url, SUMS_LIMIT)?;
    let setup = fetch(setup_url, SETUP_LIMIT)?;
    check_hash(&setup, &String::from_utf8_lossy(&sums), name)?;
    let folder = std::env::temp_dir().join("LightLine-update");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join(name);
    std::fs::write(&path, &setup).map_err(|error| error.to_string())?;
    Ok(path)
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut response = ureq::get(url)
        .header("User-Agent", "LightLine")
        .config()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build()
        .call()
        .map_err(|error| crate::extensions::network_reason(&error, url))?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|error| crate::extensions::network_reason(&error, url))
}

fn trusted_url(url: &str) -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("LIGHTLINE_UPDATE_URL").is_some() {
        return true;
    }
    url.starts_with(DOWNLOAD_PREFIX)
}

/// The hash `sums` (a `SHA256SUMS.txt`: `<hash>  <name>` per line) lists for `name`.
fn listed_hash<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then_some(hash.trim())
    })
}

/// Errs unless `bytes` hash to the value `sums` lists for `name`.
fn check_hash(bytes: &[u8], sums: &str, name: &str) -> Result<(), String> {
    let expected = listed_hash(sums, name)
        .ok_or_else(|| format!("SHA256SUMS.txt doesn't list {name}, so it wasn't used"))?;
    let actual = crate::sha256::hex(bytes);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "the download didn't match SHA256SUMS.txt (got {actual}), so it wasn't used"
        ))
    }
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
                assets: vec![],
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
    fn a_releases_files_are_listed() {
        let release = parse_release(
            r#"{"tag_name": "v0.19.0", "assets": [
                {"name": "lightline-setup.exe", "browser_download_url": "https://github.com/x/y/a.exe"},
                {"name": "broken"}]}"#,
        )
        .unwrap();
        assert_eq!(
            release.assets,
            vec![(
                "lightline-setup.exe".to_string(),
                "https://github.com/x/y/a.exe".to_string()
            )]
        );
    }

    #[test]
    fn a_download_is_used_only_if_its_hash_is_listed() {
        let data = b"setup bytes";
        let hash = crate::sha256::hex(data);
        let sums = format!("{hash}  lightline-setup.exe\n{hash} *other.exe\n");
        assert!(check_hash(data, &sums, "lightline-setup.exe").is_ok());
        assert!(check_hash(data, &sums, "other.exe").is_ok());
        assert!(check_hash(b"changed", &sums, "lightline-setup.exe").is_err());
        assert!(check_hash(data, &sums, "missing.exe").is_err());
        assert!(check_hash(data, "", "lightline-setup.exe").is_err());
    }

    #[test]
    fn only_the_releases_own_files_are_downloaded() {
        assert!(trusted_url(
            "https://github.com/mehmoodulhaq570/LightLine/releases/download/v1/a.exe"
        ));
        assert!(!trusted_url("https://example.com/a.exe"));
        assert!(!trusted_url(
            "https://github.com/someone-else/LightLine/releases/download/v1/a.exe"
        ));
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
