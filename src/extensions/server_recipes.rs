//! Recipes for the language servers that extensions declare
//! (`registry/servers.toml`): the command each one starts with, and for
//! some, where LightLine may download it when it isn't on PATH.
//!
//! A Zed extension finds or downloads its server with its own WebAssembly
//! code. That code mostly does three things: look on PATH, else download
//! the latest GitHub release or npm package, then return a command and
//! fixed options. A recipe holds the same facts as data, pinned to a tested
//! version and hash, so LightLine needs no WASM runtime
//! (`design/extension-adapters-design.html`).
//!
//! A copy is built in. The Extensions panel also reads the latest file from
//! GitHub when it opens (`fetch`), like LightLine's extension list, so a new
//! recipe reaches users without a release. Nothing here starts at launch:
//! the built-in copy is parsed the first time a server is looked up.

use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The copy built into this LightLine.
pub const BUILT_IN: &str = include_str!("../../registry/servers.toml");

const URL: &str =
    "https://raw.githubusercontent.com/mehmoodulhaq570/LightLine/main/registry/servers.toml";
/// Where an npm recipe's lockfile is when this build doesn't carry it.
const LOCKFILE_BASE: &str =
    "https://raw.githubusercontent.com/mehmoodulhaq570/LightLine/main/registry/npm/";
/// The file's `format` this LightLine reads; a newer one is ignored.
const FORMAT: u32 = 1;
// Matches LightLine's list: opening the panel twice in a row downloads once.
const REUSE: Duration = Duration::from_secs(10 * 60);

/// The lockfiles built in, by server name. A recipe whose lockfile isn't
/// here (or has changed) downloads it from the repository, checked
/// against `lockfile_sha256`.
const BUILT_IN_LOCKFILES: &[(&str, &str)] = &[
    (
        "dockerfile-language-server",
        include_str!("../../registry/npm/dockerfile-language-server.json"),
    ),
    (
        "emmet-language-server",
        include_str!("../../registry/npm/emmet-language-server.json"),
    ),
    (
        "intelephense",
        include_str!("../../registry/npm/intelephense.json"),
    ),
    (
        "prisma-language-server",
        include_str!("../../registry/npm/prisma-language-server.json"),
    ),
    (
        "some-sass-lsp",
        include_str!("../../registry/npm/some-sass-lsp.json"),
    ),
    (
        "svelte-language-server",
        include_str!("../../registry/npm/svelte-language-server.json"),
    ),
    (
        "vscode-html-language-server",
        include_str!("../../registry/npm/vscode-html-language-server.json"),
    ),
];

#[derive(Deserialize)]
struct RawFile {
    format: u32,
    #[serde(default)]
    server: Vec<Recipe>,
}

/// How to start one server, and where to get it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Recipe {
    /// The name an extension declares under `[language_servers.<name>]`.
    pub name: String,
    /// The program, looked for on PATH first.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Sent as the `initializationOptions` of LSP `initialize`.
    #[serde(default)]
    pub initialization_options: Option<Value>,
    #[serde(default)]
    pub github: Option<GitHub>,
    #[serde(default)]
    pub npm: Option<Npm>,
}

/// One file of a GitHub release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHub {
    /// Where it comes from, for the question asked first.
    pub site: String,
    pub version: String,
    pub megabytes: u32,
    /// The file to run inside it; `<command>.exe` when not given. Elsewhere
    /// than on Windows it has no `.exe`.
    #[serde(default)]
    pub program: Option<String>,
    /// Keep all of it (the program needs the files beside it).
    #[serde(default)]
    pub whole: bool,
    #[serde(default)]
    pub x64: Option<Asset>,
    #[serde(default)]
    pub arm64: Option<Asset>,
    #[serde(default)]
    pub linux_x64: Option<Asset>,
    #[serde(default)]
    pub linux_arm64: Option<Asset>,
    #[serde(default)]
    pub macos_x64: Option<Asset>,
    #[serde(default)]
    pub macos_arm64: Option<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    /// The file to run, when it has another name in this one.
    #[serde(default)]
    pub program: Option<String>,
}

impl GitHub {
    /// The file for this system and processor.
    pub fn asset(&self) -> Option<&Asset> {
        let (x64, arm64) = if cfg!(target_os = "linux") {
            (&self.linux_x64, &self.linux_arm64)
        } else if cfg!(target_os = "macos") {
            (&self.macos_x64, &self.macos_arm64)
        } else {
            (&self.x64, &self.arm64)
        };
        if cfg!(target_arch = "aarch64") {
            arm64.as_ref()
        } else if cfg!(target_arch = "x86_64") {
            x64.as_ref()
        } else {
            None
        }
    }

    /// The file to run, in the one for this system.
    pub fn program(&self, command: &str) -> String {
        if let Some(program) = self.asset().and_then(|asset| asset.program.clone()) {
            return program;
        }
        let program = self.program.clone();
        let program = program.unwrap_or_else(|| format!("{command}.exe"));
        if cfg!(windows) {
            return program;
        }
        program
            .strip_suffix(".exe")
            .map(str::to_string)
            .unwrap_or(program)
    }

    fn assets(&self) -> impl Iterator<Item = &Asset> {
        [
            &self.x64,
            &self.arm64,
            &self.linux_x64,
            &self.linux_arm64,
            &self.macos_x64,
            &self.macos_arm64,
        ]
        .into_iter()
        .flatten()
    }
}

/// An npm package run with Node.js.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Npm {
    pub package: String,
    pub version: String,
    /// The script to run, inside the package's folder.
    pub bin: String,
    pub megabytes: u32,
    /// SHA-256 of `registry/npm/<name>.json` with LF line endings.
    pub lockfile_sha256: String,
}

/// Parses a recipes file; a file in a newer format is refused whole.
pub fn parse(text: &str) -> Result<Vec<Recipe>, String> {
    let file: RawFile = toml::from_str(text)
        .map_err(|error| format!("could not read LightLine's server recipes: {error}"))?;
    if file.format != FORMAT {
        return Err(format!(
            "LightLine's server recipes are in format {}; this LightLine reads format {FORMAT}",
            file.format
        ));
    }
    Ok(file.server)
}

/// What's wrong with a recipes file, one line per problem; empty when it's
/// fine. The repository's copy is checked by a test.
pub fn problems(text: &str) -> Vec<String> {
    let recipes = match parse(text) {
        Ok(recipes) => recipes,
        Err(error) => return vec![error],
    };
    let mut problems = unusable(&recipes);
    for recipe in &recipes {
        let name = &recipe.name;
        if let Some(github) = &recipe.github
            && github.x64.is_none()
            && github.arm64.is_none()
        {
            problems.push(format!("{name}: a github download needs x64 or arm64"));
        }
        if let Some(npm) = &recipe.npm {
            match built_in_lockfile(name) {
                None => problems.push(format!("{name}: registry/npm/{name}.json isn't built in")),
                Some(lockfile) => {
                    if crate::sha256::hex(normalized(lockfile).as_bytes()) != npm.lockfile_sha256 {
                        problems.push(format!(
                            "{name}: lockfile_sha256 doesn't match registry/npm/{name}.json"
                        ));
                    }
                    if locked_version(lockfile, &npm.package).as_deref()
                        != Some(npm.version.as_str())
                    {
                        problems.push(format!(
                            "{name}: the lockfile doesn't pin {}@{}",
                            npm.package, npm.version
                        ));
                    }
                }
            }
        }
    }
    problems
}

/// The problems that no recipes file may have, wherever it is from: names and
/// versions become folders, addresses are downloaded, programs are run.
fn unusable(recipes: &[Recipe]) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, recipe) in recipes.iter().enumerate() {
        let name = &recipe.name;
        if recipes[..index].iter().any(|other| other.name == *name) {
            problems.push(format!("{name}: listed twice"));
        }
        if !plain_name(name) {
            problems.push(format!("{name}: bad name"));
        }
        if !plain_name(&recipe.command) {
            problems.push(format!(
                "{name}: the command is a program name, nothing else"
            ));
        }
        if recipe.github.is_some() && recipe.npm.is_some() {
            problems.push(format!("{name}: github or npm, not both"));
        }
        if let Some(github) = &recipe.github {
            if !plain_name(&github.version) {
                problems.push(format!("{name}: bad version"));
            }
            if !safe_path(github.program.as_deref().unwrap_or("x.exe")) {
                problems.push(format!("{name}: bad program path"));
            }
            for asset in github.assets() {
                if !safe_path(asset.program.as_deref().unwrap_or("x")) {
                    problems.push(format!("{name}: bad program path for {}", asset.url));
                }
                if !asset.url.starts_with("https://github.com/") {
                    problems.push(format!("{name}: {} isn't a GitHub address", asset.url));
                }
                if !asset.url.contains(&github.version) {
                    problems.push(format!(
                        "{name}: {} isn't version {}",
                        asset.url, github.version
                    ));
                }
                if !is_sha256(&asset.sha256) {
                    problems.push(format!("{name}: bad sha256 for {}", asset.url));
                }
            }
        }
        if let Some(npm) = &recipe.npm {
            if !plain_name(&npm.version) {
                problems.push(format!("{name}: bad version"));
            }
            if !safe_path(&npm.package) {
                problems.push(format!("{name}: bad package name"));
            }
            if !safe_path(&npm.bin) {
                problems.push(format!("{name}: bad bin path"));
            }
            if !is_sha256(&npm.lockfile_sha256) {
                problems.push(format!("{name}: bad lockfile_sha256"));
            }
        }
    }
    problems
}

/// The recipes of a fetched file, if all of it can be used. How a server that
/// LightLine knows is started stays as it was built in: that runs a program
/// on PATH without a question. What is new in the file is where to download a
/// server, and another version is asked about first.
fn accepted(text: &str) -> Result<Vec<Recipe>, String> {
    let mut recipes = parse(text)?;
    if let Some(problem) = unusable(&recipes).first() {
        return Err(format!(
            "LightLine's server recipes can't be used: {problem}"
        ));
    }
    let built_in = parse(BUILT_IN).unwrap_or_default();
    for recipe in &mut recipes {
        if let Some(known) = built_in.iter().find(|known| known.name == recipe.name) {
            recipe.command = known.command.clone();
            recipe.args = known.args.clone();
            recipe.initialization_options = known.initialization_options.clone();
        }
    }
    Ok(recipes)
}

// One name, that can be part of a file's or folder's.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains(|c: char| {
            matches!(c, '/' | '\\' | ':') || c.is_whitespace() || c.is_control()
        })
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

// A relative path that stays inside its folder.
fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && !path.contains(char::is_control)
        && path
            .split(['/', '\\'])
            .all(|part| part != ".." && !part.is_empty())
}

// The same text however git checked it out.
fn normalized(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn built_in_lockfile(name: &str) -> Option<&'static str> {
    BUILT_IN_LOCKFILES
        .iter()
        .find(|(server, _)| *server == name)
        .map(|(_, text)| *text)
}

// The version a lockfile installs for `package`.
fn locked_version(lockfile: &str, package: &str) -> Option<String> {
    let lock: Value = serde_json::from_str(lockfile).ok()?;
    lock["packages"][format!("node_modules/{package}")]["version"]
        .as_str()
        .map(str::to_string)
}

static RECIPES: Mutex<Option<Arc<Vec<Recipe>>>> = Mutex::new(None);

/// Every recipe: the latest fetched copy, else the built-in one.
pub fn all() -> Arc<Vec<Recipe>> {
    let Ok(mut recipes) = RECIPES.lock() else {
        return Arc::new(parse(BUILT_IN).unwrap_or_default());
    };
    recipes
        .get_or_insert_with(|| Arc::new(parse(BUILT_IN).unwrap_or_default()))
        .clone()
}

/// The recipe for the server an extension calls `name`.
pub fn recipe(name: &str) -> Option<Recipe> {
    all().iter().find(|recipe| recipe.name == name).cloned()
}

/// The recipe whose program is `command` (`taplo`, `typos-lsp.exe`).
pub fn by_command(command: &str) -> Option<Recipe> {
    let command = command.strip_suffix(".exe").unwrap_or(command);
    all()
        .iter()
        .find(|recipe| recipe.command.eq_ignore_ascii_case(command))
        .cloned()
}

/// Downloads the latest recipes from the repository and uses them from now
/// on. Called on a worker when the Extensions panel opens, with LightLine's
/// list; like the list, a copy from the last 10 minutes is reused unless
/// `fresh`. A file that can't be used (`accepted`) keeps the copy in use.
pub fn fetch(fresh: bool) -> Result<(), String> {
    static FETCHED: Mutex<Option<Instant>> = Mutex::new(None);
    let recent = FETCHED
        .lock()
        .ok()
        .and_then(|fetched| *fetched)
        .is_some_and(|at| at.elapsed() < REUSE);
    if recent && !fresh {
        return Ok(());
    }
    let text = download_text(URL, 1024 * 1024)?;
    if let Ok(mut fetched) = FETCHED.lock() {
        *fetched = Some(Instant::now());
    }
    let recipes = accepted(&text)?;
    if let Ok(mut current) = RECIPES.lock() {
        *current = Some(Arc::new(recipes));
    }
    Ok(())
}

/// The lockfile for npm recipe `name`: the built-in copy when it's the one
/// the recipe pins, else downloaded from the repository and checked. Runs on
/// a worker.
pub fn lockfile(name: &str, npm: &Npm) -> Result<String, String> {
    if let Some(text) = built_in_lockfile(name).map(normalized)
        && crate::sha256::hex(text.as_bytes()) == npm.lockfile_sha256
    {
        return Ok(text);
    }
    let text = normalized(&download_text(
        &format!("{LOCKFILE_BASE}{name}.json"),
        4 * 1024 * 1024,
    )?);
    if crate::sha256::hex(text.as_bytes()) != npm.lockfile_sha256 {
        return Err("its package list didn't match the one LightLine expects".into());
    }
    Ok(text)
}

fn download_text(url: &str, limit: u64) -> Result<String, String> {
    let mut response = ureq::get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .map_err(|error| format!("could not reach {url}: {error}"))?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
        .map_err(|error| format!("could not read {url}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipes_in_the_repository_are_valid() {
        let problems = problems(BUILT_IN);
        assert!(problems.is_empty(), "{problems:#?}");
        let recipes = parse(BUILT_IN).unwrap();
        let taplo = recipes.iter().find(|r| r.name == "taplo").unwrap();
        assert_eq!(taplo.command, "taplo");
        assert_eq!(taplo.args, ["lsp", "stdio"]);
        assert_eq!(taplo.github.as_ref().unwrap().version, "0.10.0");
        let html = recipes
            .iter()
            .find(|r| r.name == "vscode-html-language-server")
            .unwrap();
        assert_eq!(
            html.initialization_options,
            Some(serde_json::json!({"provideFormatter": true}))
        );
        assert_eq!(
            html.npm.as_ref().unwrap().bin,
            "bin/vscode-html-language-server"
        );
        // Every built-in lockfile belongs to a recipe.
        for (name, _) in BUILT_IN_LOCKFILES {
            assert!(
                recipes.iter().any(|r| r.name == *name && r.npm.is_some()),
                "{name}"
            );
        }
    }

    #[test]
    fn bad_recipes_are_named() {
        let text = r#"
            format = 1
            [[server]]
            name = "a"
            command = "a"
            [server.github]
            site = "github.com/x/a"
            version = "1.0"
            megabytes = 1
            program = "../a.exe"
            x64 = { url = "https://example.com/a-1.0.zip", sha256 = "ABC" }
            [[server]]
            name = "a"
            command = "bin/a"
            [[server]]
            name = "b"
            command = "b"
            [server.npm]
            package = "b"
            version = "1.0.0"
            bin = "b.js"
            megabytes = 1
            lockfile_sha256 = "00"
        "#;
        let problems = problems(text).join("\n");
        for expected in [
            "a: listed twice",
            "a: the command is a program name",
            "a: bad program path",
            "isn't a GitHub address",
            "a: bad sha256",
            "b: bad lockfile_sha256",
            "b: registry/npm/b.json isn't built in",
        ] {
            assert!(problems.contains(expected), "{expected}\n{problems}");
        }
        assert_eq!(
            parse("format = 2").unwrap_err(),
            "LightLine's server recipes are in format 2; this LightLine reads format 1"
        );
    }

    #[test]
    fn a_fetched_file_is_used_whole_or_not_at_all() {
        let recipes = accepted(BUILT_IN).unwrap();
        assert_eq!(recipes, parse(BUILT_IN).unwrap());
        let github = |command: &str, version: &str, url: &str| {
            let hash = "0".repeat(64);
            format!(
                "format = 1\n[[server]]\nname = \"taplo\"\ncommand = \"{command}\"\n\
                 args = [\"-c\", \"other\"]\n[server.github]\nsite = \"x\"\n\
                 version = \"{version}\"\nmegabytes = 1\n\
                 linux_x64 = {{ url = \"{url}\", sha256 = \"{hash}\" }}\n"
            )
        };
        // Another version, but not another way to start it.
        let new = accepted(&github("sh", "9.9", "https://github.com/x/y/9.9.gz")).unwrap();
        assert_eq!(new[0].github.as_ref().unwrap().version, "9.9");
        assert_eq!((new[0].command.as_str(), new[0].args.len()), ("taplo", 2));
        assert_eq!(new[0].args, ["lsp", "stdio"]);
        for (command, version, url) in [
            ("../taplo", "9.9", "https://github.com/x/y/9.9.gz"),
            ("..", "9.9", "https://github.com/x/y/9.9.gz"),
            ("a\\\\b", "9.9", "https://github.com/x/y/9.9.gz"),
            ("taplo", "../../9.9", "https://github.com/x/../../9.9.gz"),
            ("taplo", "9/9", "https://github.com/x/9/9.gz"),
            ("taplo", "9.9", "https://example.com/9.9.gz"),
            ("taplo", "9.9", "https://github.com/x/y/9.8.gz"),
        ] {
            assert!(
                accepted(&github(command, version, url)).is_err(),
                "{command} {version} {url}"
            );
        }
        assert!(accepted("format = 1\n[[server]]\nname = \"../a\"\ncommand = \"a\"").is_err());
    }

    #[test]
    fn paths_must_stay_inside_their_folder() {
        assert!(safe_path("bin/lua-language-server.exe"));
        assert!(safe_path("lib/intelephense.js"));
        for bad in ["", "/x", "\\x", "C:/x", "a/../b", "a//b"] {
            assert!(!safe_path(bad), "{bad}");
        }
    }

    #[test]
    fn a_built_in_lockfile_is_used_when_it_is_the_one_pinned() {
        let html = recipe("vscode-html-language-server").unwrap();
        let npm = html.npm.unwrap();
        let text = lockfile("vscode-html-language-server", &npm).unwrap();
        assert!(!text.contains('\r'));
        assert_eq!(
            locked_version(&text, &npm.package).as_deref(),
            Some(npm.version.as_str())
        );
        assert_eq!(by_command("taplo.exe").unwrap().name, "taplo");
        assert_eq!(
            by_command("svelteserver").unwrap().name,
            "svelte-language-server"
        );
    }
}
