//! Downloads a language server's program when the user agrees to it, as
//! Pyright is. What to get comes from its recipe (`server_recipes.rs`):
//!
//! - a file of a GitHub release (taplo, lua-language-server, the checkers
//!   typos-lsp, codebook-lsp and harper-ls...), checked against its pinned
//!   SHA-256 before anything is unpacked;
//! - an npm package (the HTML, PHP and Svelte servers...), installed with
//!   `npm ci --ignore-scripts` from a lockfile that pins every package and
//!   its hash, and run with Node.js.
//!
//! Each goes into `%APPDATA%\LightLine\tools\<command>-<version>\`, npm's
//! download cache included, so nothing else on the PC changes. Commands are
//! looked up there after PATH (`language_servers`). Nothing is fetched
//! unless the user says Download.

use super::server_recipes::{self, Recipe};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A pinned download of one server's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The extension's server name (`registry/servers.toml`).
    pub server: String,
    /// The program, without `.exe`.
    pub command: String,
    pub version: String,
    /// Where it comes from, for the question asked first.
    pub site: String,
    /// About how big the download is, in MB, for the question.
    pub megabytes: u32,
    source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    GitHub {
        url: String,
        sha256: String,
        // The file to run, inside the zip.
        program: String,
        // Keep everything in the zip, not just the program.
        whole: bool,
    },
    Npm {
        package: String,
        bin: String,
    },
}

impl Release {
    fn from_recipe(recipe: &Recipe) -> Option<Self> {
        if let Some(github) = &recipe.github {
            let asset = github.asset()?;
            return Some(Self {
                server: recipe.name.clone(),
                command: recipe.command.clone(),
                version: github.version.clone(),
                site: github.site.clone(),
                megabytes: github.megabytes,
                source: Source::GitHub {
                    url: asset.url.clone(),
                    sha256: asset.sha256.clone(),
                    program: github.program(&recipe.command),
                    whole: github.whole,
                },
            });
        }
        let npm = recipe.npm.as_ref()?;
        Some(Self {
            server: recipe.name.clone(),
            command: recipe.command.clone(),
            version: npm.version.clone(),
            site: format!("npmjs.com ({})", npm.package),
            megabytes: npm.megabytes,
            source: Source::Npm {
                package: npm.package.clone(),
                bin: npm.bin.clone(),
            },
        })
    }

    /// True when it runs on Node.js, which LightLine doesn't download.
    pub fn needs_node(&self) -> bool {
        matches!(self.source, Source::Npm { .. })
    }

    // `%APPDATA%\LightLine\tools\<command>-<version>`.
    fn folder(&self) -> Option<PathBuf> {
        Some(
            crate::settings::Settings::settings_dir()?
                .join("tools")
                .join(format!("{}-{}", self.command, self.version)),
        )
    }

    // The file that runs it, inside `folder`.
    fn program_in(&self, folder: &Path) -> PathBuf {
        match &self.source {
            Source::GitHub { program, whole, .. } => {
                if *whole {
                    folder.join(program)
                } else {
                    folder.join(file_name(program))
                }
            }
            Source::Npm { package, bin } => folder.join("node_modules").join(package).join(bin),
        }
    }

    /// The downloaded program (an npm server's script), if it's there.
    pub fn installed(&self) -> Option<PathBuf> {
        let program = self.program_in(&self.folder()?);
        program.is_file().then_some(program)
    }

    /// How to start the downloaded server: the program and the arguments
    /// that go before the recipe's own. An npm server is `node <script>`,
    /// so it needs Node.js on PATH.
    pub fn launch(&self) -> Option<(PathBuf, Vec<String>)> {
        let program = self.installed()?;
        if self.needs_node() {
            let node = crate::workflow::resolve_command("node")?;
            Some((node, vec![program.to_string_lossy().into_owned()]))
        } else {
            Some((program, Vec::new()))
        }
    }
}

// The last part of a path in a recipe (`bin/x.exe` → `x.exe`).
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The pinned download of `server`'s program, when there is one for this
/// PC.
pub fn release_for(server: &str) -> Option<Release> {
    Release::from_recipe(&server_recipes::recipe(server)?)
}

/// The downloaded program for `command` (`typos-lsp`), for command lookup.
/// An npm server isn't a program of its own (see `Release::launch`).
pub fn installed_command(command: &str) -> Option<PathBuf> {
    let release = Release::from_recipe(&server_recipes::by_command(command)?)?;
    if release.needs_node() {
        return None;
    }
    release.installed()
}

/// True when Node.js is on PATH, for npm servers.
pub fn node_available() -> bool {
    crate::workflow::resolve_command("node").is_some()
        && crate::workflow::resolve_command("npm").is_some()
}

const MAX_BYTES: u64 = 128 * 1024 * 1024;
// Some programs are tens of MB, and a slow connection takes minutes.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// Downloads and installs `release`, returning the program. A zip is
/// checked against its pinned hash before anything is unpacked; an npm
/// package is installed from its pinned lockfile. Runs on a worker.
pub fn download(release: &Release) -> Result<PathBuf, String> {
    crate::user_path::complete();
    let folder = release
        .folder()
        .ok_or("could not find LightLine's folder")?;
    match &release.source {
        Source::GitHub {
            url,
            sha256,
            program,
            whole,
        } => {
            let bytes = fetch_checked(url, sha256)?;
            install_archive(url, &bytes, &folder, program, *whole)
        }
        Source::Npm { package, .. } => {
            let recipe = server_recipes::recipe(&release.server).ok_or("no recipe")?;
            let npm = recipe.npm.as_ref().ok_or("no npm recipe")?;
            let lockfile = server_recipes::lockfile(&release.server, npm)?;
            let installed = install_npm(package, &npm.version, &lockfile, &folder)?;
            let program = release.program_in(&folder);
            if program.is_file() {
                Ok(program)
            } else {
                let _ = std::fs::remove_dir_all(&installed);
                Err(format!("{} wasn't in the package", npm.bin))
            }
        }
    }
}

fn fetch_checked(url: &str, sha256: &str) -> Result<Vec<u8>, String> {
    let bytes = fetch(url)?;
    let actual = crate::sha256::hex(&bytes);
    if actual != sha256 {
        return Err(format!(
            "the download didn't match the file LightLine expects (SHA-256 {actual}), \
             so it wasn't used"
        ));
    }
    Ok(bytes)
}

/// A download that isn't a language server's (`debug_tools`), kept whole.
#[cfg(not(windows))]
pub(crate) struct Pinned {
    pub url: &'static str,
    pub sha256: &'static str,
    /// Its folder under `tools`: name and version.
    pub folder: &'static str,
    /// The file in it that shows it is there.
    pub program: &'static str,
}

#[cfg(not(windows))]
impl Pinned {
    fn folder(&self) -> Option<PathBuf> {
        let settings = crate::settings::Settings::settings_dir()?;
        Some(settings.join("tools").join(self.folder))
    }

    pub fn installed(&self) -> Option<PathBuf> {
        let program = self.folder()?.join(self.program);
        program.is_file().then_some(program)
    }

    /// Downloads and unpacks it, returning `program`. Runs on a worker.
    pub fn download(&self) -> Result<PathBuf, String> {
        let folder = self.folder().ok_or("could not find LightLine's folder")?;
        let bytes = fetch_checked(self.url, self.sha256)?;
        install_archive(self.url, &bytes, &folder, self.program, true)
    }
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let mut response = ureq::get(url)
        .config()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .build()
        .call()
        .map_err(|error| super::network_reason(&error, url))?;
    response
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .map_err(|error| super::network_reason(&error, url))
}

// A staging folder beside `folder`, empty.
fn staging_for(folder: &Path) -> Result<PathBuf, String> {
    let parent = folder.parent().ok_or("bad tools folder")?;
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let staging = parent.join(format!(".staging-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    Ok(staging)
}

// Moves a finished `staging` folder into place as `folder`.
fn promote(staging: &Path, folder: &Path) -> Result<(), String> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).map_err(|error| error.to_string())?;
    }
    std::fs::rename(staging, folder).map_err(|error| error.to_string())
}

// Unpacks `bytes` (already checked), the file at `url`, into a staging folder
// beside `folder`. Usually only `program` is kept (found by its file name);
// `whole` keeps the files as they are, for a program that needs those beside
// it.
fn install_archive(
    url: &str,
    bytes: &[u8],
    folder: &Path,
    program: &str,
    whole: bool,
) -> Result<PathBuf, String> {
    let staging = staging_for(folder)?;
    let unpacked = staging.join("unpacked");
    let result = (|| {
        std::fs::create_dir_all(&unpacked).map_err(|error| error.to_string())?;
        unpack(url, bytes, &staging, &unpacked, program)?;
        if whole {
            let target = unpacked.join(program);
            if !target.is_file() {
                return Err(format!("{program} wasn't in the download"));
            }
            make_runnable(&target, &unpacked)?;
            promote(&unpacked, folder)?;
            return Ok(folder.join(program));
        }
        let name = file_name(program);
        let exe = find_file(&unpacked, name, 4)
            .ok_or_else(|| format!("{name} wasn't in the download"))?;
        make_runnable(&exe, &unpacked)?;
        let keep = staging.join("keep");
        std::fs::create_dir_all(&keep).map_err(|error| error.to_string())?;
        std::fs::rename(&exe, keep.join(name)).map_err(|error| error.to_string())?;
        promote(&keep, folder)?;
        Ok(folder.join(name))
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

// The package.json LightLine installs a server's lockfile with; the
// lockfiles in registry/npm were made from exactly this.
fn package_json(package: &str, version: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "name": "lightline-server",
        "version": "1.0.0",
        "private": true,
        "dependencies": { package: version },
    }))
    .unwrap_or_default()
}

// `npm ci` of the pinned lockfile in a staging folder, then moved into
// place as `folder`. Install scripts don't run, and npm's cache stays in
// the staging folder and goes with it.
fn install_npm(
    package: &str,
    version: &str,
    lockfile: &str,
    folder: &Path,
) -> Result<PathBuf, String> {
    let npm = crate::workflow::resolve_command("npm")
        .ok_or("npm isn't installed (it comes with Node.js from nodejs.org)")?;
    let staging = staging_for(folder)?;
    let result = (|| {
        std::fs::write(staging.join("package.json"), package_json(package, version))
            .map_err(|error| error.to_string())?;
        std::fs::write(staging.join("package-lock.json"), lockfile)
            .map_err(|error| error.to_string())?;
        let cache = staging.join(".npm-cache");
        let mut command = std::process::Command::new(npm);
        command
            .args([
                "ci",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
                "--loglevel=error",
                "--cache",
            ])
            .arg(&cache)
            .current_dir(&staging);
        crate::jobs::background(&mut command);
        let output = crate::jobs::output(&mut command)
            .map_err(|error| format!("could not run npm: {error}"))?;
        let _ = std::fs::remove_dir_all(&cache);
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            let line = error
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("it failed");
            return Err(format!("npm couldn't install it: {}", line.trim()));
        }
        promote(&staging, folder)?;
        Ok(folder.to_path_buf())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

#[cfg(windows)]
fn unpack(
    _url: &str,
    bytes: &[u8],
    staging: &Path,
    into: &Path,
    _program: &str,
) -> Result<(), String> {
    let archive = staging.join("download.zip");
    std::fs::write(&archive, bytes).map_err(|error| error.to_string())?;
    untar(&archive, into)?;
    let _ = std::fs::remove_file(&archive);
    Ok(())
}

#[cfg(windows)]
fn make_runnable(_program: &Path, _folder: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
fn unpack(
    url: &str,
    bytes: &[u8],
    staging: &Path,
    into: &Path,
    program: &str,
) -> Result<(), String> {
    if url.contains(".tar.") {
        // macOS' tar needs no help with it.
        if cfg!(target_os = "linux")
            && url.ends_with(".xz")
            && crate::workflow::resolve_command("xz").is_none()
        {
            return Err(
                "unpacking it needs the program xz: install it with your package manager \
                 (xz-utils, or xz), then try again"
                    .into(),
            );
        }
        let archive = staging.join("download.tar");
        std::fs::write(&archive, bytes).map_err(|error| error.to_string())?;
        untar(&archive, into)
    } else if url.ends_with(".gz") {
        // The program itself.
        let mut file = std::fs::File::create(into.join(file_name(program)))
            .map_err(|error| error.to_string())?;
        std::io::copy(&mut flate2::read::GzDecoder::new(bytes), &mut file)
            .map_err(|error| format!("could not unpack it: {error}"))?;
        Ok(())
    } else {
        super::unzip::unzip(bytes, into).map_err(|error| format!("could not unpack it: {error}"))
    }
}

// Lets `program` be run. It must be a file of `folder`, not a link out of it.
//
// macOS asks about a program from the internet only if whoever wrote the file
// marked it so (quarantine), as browsers do. LightLine doesn't: the pinned
// hash has said what it is. Nor is a signature needed that isn't in the file:
// Apple's processors want one, and the builds for them have it.
#[cfg(not(windows))]
fn make_runnable(program: &Path, folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let real = |path: &Path| path.canonicalize().map_err(|error| error.to_string());
    if !real(program)?.starts_with(real(folder)?) {
        return Err("the download has a link out of its folder".into());
    }
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))
        .map_err(|error| error.to_string())
}

// Windows' own tar (bsdtar, in Windows 10 1803 and later) unpacks zips too.
// Every tar refuses entries that would land outside `into`.
fn untar(archive: &Path, into: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new("tar");
    command.arg("-xf").arg(archive).arg("-C").arg(into);
    if cfg!(not(windows)) {
        // Run as root, it would give the files to users of the PC that made
        // them.
        command.arg("--no-same-owner");
    }
    crate::jobs::background(&mut command);
    let output = crate::jobs::output(&mut command)
        .map_err(|error| format!("could not unpack it: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "could not unpack it: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            folders.push(path);
        } else if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(name)
        {
            return Some(path);
        }
    }
    if depth == 0 {
        return None;
    }
    folders
        .iter()
        .find_map(|folder| find_file(folder, name, depth - 1))
}

/// Removes the downloaded programs of `servers` (an uninstalled
/// extension's). A program still running is retried for a few seconds, as
/// its server stops; runs on a worker.
/// The programs LightLine downloaded for `servers` (an uninstalled
/// extension's) that are on this PC, and their total size in MB.
pub fn downloaded(servers: &[String]) -> (Vec<Release>, u64) {
    let releases: Vec<Release> = servers
        .iter()
        .filter_map(|server| release_for(server))
        .filter(|release| release.installed().is_some())
        .collect();
    let bytes = releases
        .iter()
        .filter_map(Release::folder)
        .map(|folder| folder_size(&folder))
        .sum::<u64>();
    (releases, bytes.div_ceil(1024 * 1024))
}

fn folder_size(folder: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_size(&entry.path()),
            Ok(_) => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

/// Removes the downloaded programs of `servers` (an uninstalled
/// extension's). A program still running is retried for a few seconds, as
/// its server stops; runs on a worker.
pub fn remove(servers: &[String]) {
    for release in servers.iter().filter_map(|server| release_for(server)) {
        let Some(folder) = release.folder() else {
            continue;
        };
        for _ in 0..25 {
            if !folder.exists() || std::fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lightline-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn releases_come_from_the_recipes() {
        let typos = release_for("typos").unwrap();
        assert_eq!(typos.command, "typos-lsp");
        assert_eq!(typos.version, "0.1.58");
        assert!(!typos.needs_node());
        let html = release_for("vscode-html-language-server").unwrap();
        assert!(html.needs_node());
        assert_eq!(
            html.site,
            "npmjs.com (@zed-industries/vscode-langservers-extracted)"
        );
        let folder = PathBuf::from(r"C:\tools\x");
        assert_eq!(
            html.program_in(&folder),
            folder
                .join("node_modules")
                .join("@zed-industries/vscode-langservers-extracted")
                .join("bin/vscode-html-language-server")
        );
        // A server LightLine can only find on PATH.
        assert!(release_for("ruby-lsp").is_none());
        assert!(release_for("cspell").is_none(), "cspell needs Node.js");
        if cfg!(target_arch = "x86_64") {
            let lua = release_for("lua-language-server").unwrap();
            let suffix = std::env::consts::EXE_SUFFIX;
            assert_eq!(
                lua.program_in(&folder),
                folder.join(format!("bin/lua-language-server{suffix}"))
            );
            let xml = release_for("lemminx").unwrap();
            let name = if cfg!(windows) {
                "lemminx-win32.exe"
            } else if cfg!(target_os = "macos") {
                "lemminx-osx-x86_64"
            } else {
                "lemminx-linux-x86_64"
            };
            assert_eq!(xml.program_in(&folder), folder.join(name));
        }
    }

    // Whether `tool` is here to test with. On GitHub's runners it must be: a
    // test that skips itself there would never be missed.
    fn have(tool: &str) -> bool {
        let found = crate::workflow::command_available(tool);
        assert!(
            found || std::env::var_os("CI").is_none(),
            "{tool} isn't on this runner"
        );
        found
    }

    // What a demo is downloaded as: Windows' tar makes a zip, any other a
    // .tar.gz.
    const DEMO_URL: &str = if cfg!(windows) {
        "https://example.com/demo.zip"
    } else {
        "https://example.com/demo.tar.gz"
    };

    // An archive with a nested program, a readme and a support file.
    fn demo_zip(dir: &Path) -> Vec<u8> {
        let source = dir.join("source");
        std::fs::create_dir_all(source.join("target/release")).unwrap();
        std::fs::write(source.join("target/release/demo-lsp.exe"), b"MZ demo").unwrap();
        std::fs::write(source.join("target/release/support.dat"), b"data").unwrap();
        std::fs::write(source.join("README.md"), b"readme").unwrap();
        let zip = dir.join(file_name(DEMO_URL));
        let made = crate::jobs::output(
            std::process::Command::new("tar")
                .arg("-a")
                .arg("-cf")
                .arg(&zip)
                .arg("-C")
                .arg(&source)
                .arg("."),
        )
        .unwrap();
        assert!(made.status.success(), "{made:?}");
        std::fs::read(&zip).unwrap()
    }

    #[test]
    fn a_zip_is_unpacked_and_only_the_program_kept() {
        if !have("tar") {
            return;
        }
        let dir = temp_dir("tool-download");
        let zip = demo_zip(&dir);
        let folder = dir.join("tools").join("demo-lsp-1.0");
        let exe = install_archive(DEMO_URL, &zip, &folder, "demo-lsp.exe", false).unwrap();
        assert_eq!(exe, folder.join("demo-lsp.exe"));
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZ demo");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        // The staging folder is gone.
        assert_eq!(std::fs::read_dir(dir.join("tools")).unwrap().count(), 1);
        assert!(
            install_archive(
                DEMO_URL,
                b"not a zip",
                &dir.join("tools/x-1"),
                "x.exe",
                false
            )
            .is_err()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_whole_zip_keeps_the_files_beside_its_program() {
        if !have("tar") {
            return;
        }
        let dir = temp_dir("tool-download-whole");
        let zip = demo_zip(&dir);
        let folder = dir.join("tools").join("demo-lsp-2.0");
        let exe =
            install_archive(DEMO_URL, &zip, &folder, "target/release/demo-lsp.exe", true).unwrap();
        assert_eq!(exe, folder.join("target/release/demo-lsp.exe"));
        assert!(folder.join("target/release/support.dat").is_file());
        assert!(folder.join("README.md").is_file());
        assert!(!folder.join("download.zip").exists());
        // A program missing from the zip leaves nothing behind.
        let missing = dir.join("tools").join("demo-lsp-3.0");
        assert!(install_archive(DEMO_URL, &zip, &missing, "bin/nope.exe", true).is_err());
        assert!(!missing.exists());
        assert_eq!(std::fs::read_dir(dir.join("tools")).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn a_program_can_be_run_whatever_it_came_in() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("tool-download-kinds");
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(b"program").unwrap();
        let gz = gz.finish().unwrap();
        // From a PC that doesn't say what may be run.
        let zip = super::super::unzip::tests::zip_of(&[("a/demo-lsp", 0, b"program")]);
        for (index, (url, bytes)) in [("https://example.com/demo.gz", gz), ("x/demo.zip", zip)]
            .iter()
            .enumerate()
        {
            let folder = dir.join(format!("tools/demo-{index}"));
            let program = install_archive(url, bytes, &folder, "demo-lsp", false).unwrap();
            assert_eq!(program, folder.join("demo-lsp"));
            assert_eq!(std::fs::read(&program).unwrap(), b"program");
            let mode = std::fs::metadata(&program).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "{url}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn a_program_must_not_be_a_link_out_of_the_download() {
        let dir = temp_dir("tool-download-link");
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/bin/sh", dir.join("tool")).unwrap();
        assert!(make_runnable(&dir.join("tool"), &dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn npm_installs_use_the_package_json_the_lockfiles_were_made_with() {
        let json: serde_json::Value =
            serde_json::from_str(&package_json("@scope/server", "1.2.3")).unwrap();
        assert_eq!(json["name"], "lightline-server");
        assert_eq!(json["dependencies"]["@scope/server"], "1.2.3");
        // The lockfiles' root says the same.
        let recipe = server_recipes::recipe("dockerfile-language-server").unwrap();
        let npm = recipe.npm.unwrap();
        let lock: serde_json::Value =
            serde_json::from_str(&server_recipes::lockfile(&recipe.name, &npm).unwrap()).unwrap();
        assert_eq!(lock["name"], "lightline-server");
        assert_eq!(
            lock["packages"][""]["dependencies"][&npm.package],
            npm.version
        );
    }

    #[test]
    #[ignore = "hits the real network; run explicitly with --ignored"]
    fn the_pinned_downloads_match_their_hashes() {
        let dir = temp_dir("pinned");
        for recipe in server_recipes::all().iter() {
            let Some(release) = Release::from_recipe(recipe) else {
                continue;
            };
            let Source::GitHub {
                url,
                sha256,
                program,
                whole,
            } = &release.source
            else {
                continue;
            };
            let bytes = fetch_checked(url, sha256).unwrap_or_else(|error| panic!("{url}: {error}"));
            let folder = dir.join(&release.command);
            install_archive(url, &bytes, &folder, program, *whole)
                .unwrap_or_else(|error| panic!("{url}: {error}"));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "hits npm's registry and needs Node.js; run explicitly with --ignored"]
    fn every_npm_server_installs_from_its_lockfile() {
        if !(have("node") && have("npm")) {
            return;
        }
        let dir = temp_dir("npm-install");
        for recipe in server_recipes::all().iter() {
            let Some(npm) = &recipe.npm else {
                continue;
            };
            let release = Release::from_recipe(recipe).unwrap();
            let lockfile = server_recipes::lockfile(&recipe.name, npm).unwrap();
            let folder = dir.join(&recipe.name);
            install_npm(&npm.package, &npm.version, &lockfile, &folder)
                .unwrap_or_else(|error| panic!("{}: {error}", recipe.name));
            assert!(release.program_in(&folder).is_file(), "{}", recipe.name);
            assert!(!folder.join(".npm-cache").exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
