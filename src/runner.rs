//! Direct language runners shared by the editor and live terminal tests.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    JavaScript,
    TypeScript,
    Go,
    Rust,
}

impl Language {
    pub fn for_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "js" | "mjs" | "cjs" => Some(Self::JavaScript),
            "ts" | "mts" | "cts" | "tsx" | "jsx" => Some(Self::TypeScript),
            "go" => Some(Self::Go),
            "rs" => Some(Self::Rust),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RunCommand {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

#[derive(Clone, Debug)]
pub struct RunPlan {
    pub cwd: PathBuf,
    pub commands: Vec<RunCommand>,
}

impl RunPlan {
    /// The plan as `LaunchRequest::Run` takes it: in PowerShell's language
    /// on Windows, in sh's elsewhere.
    pub fn shell_command(&self) -> Result<String, String> {
        self.shell_command_with_environment(&BTreeMap::new())
    }

    pub fn shell_command_with_environment(
        &self,
        environment: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        if cfg!(windows) {
            self.powershell_command_with_environment(environment)
        } else {
            self.sh_command_with_environment(environment)
        }
    }

    /// The same promises as `powershell_command`. It doesn't change to
    /// `cwd`: the session starts there. The last program takes sh's place,
    /// so a signal that ends it is reported as such.
    pub fn sh_command_with_environment(
        &self,
        environment: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        use crate::terminal::sh_quoted as quoted;
        let mut script = String::new();
        for (index, command) in self.commands.iter().enumerate() {
            let last = index + 1 == self.commands.len();
            if last {
                script.push_str("exec ");
            }
            if !environment.is_empty() {
                // sh itself drops names it couldn't use, such as `a.b`.
                script.push_str("/usr/bin/env ");
                for (name, value) in environment {
                    check_variable(name, value)?;
                    script.push_str(&quoted(OsStr::new(&format!("{name}={value}")))?);
                    script.push(' ');
                }
                if command
                    .program
                    .as_os_str()
                    .as_encoded_bytes()
                    .contains(&b'=')
                {
                    // `env` would take the program for another variable.
                    script.push_str("/bin/sh -c 'exec \"$@\"' sh ");
                }
            }
            script.push_str(&quoted(command.program.as_os_str())?);
            for argument in &command.arguments {
                script.push(' ');
                script.push_str(&quoted(argument)?);
            }
            if !last {
                script.push_str(" || exit $?; ");
            }
        }
        Ok(script)
    }

    /// Paths and arguments are encoded as data, never interpolated as shell
    /// syntax. A failed compile exits before the old executable can run.
    pub fn powershell_command(&self) -> Result<String, String> {
        self.powershell_command_with_environment(&BTreeMap::new())
    }

    pub fn powershell_command_with_environment(
        &self,
        environment: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        use crate::terminal::powershell_path_expression as quoted;
        let mut script = format!(
            "$ErrorActionPreference = 'Stop'; try {{ Set-Location -LiteralPath {} -ErrorAction Stop; ",
            quoted(&self.cwd)?
        );
        for (name, value) in environment {
            check_variable(name, value)?;
            script.push_str(&format!(
                "[Environment]::SetEnvironmentVariable({}, {}, 'Process'); ",
                quoted(Path::new(name))?,
                quoted(Path::new(value))?
            ));
        }
        for command in &self.commands {
            script.push_str(&format!("& {}", quoted(&command.program)?));
            for argument in &command.arguments {
                script.push(' ');
                script.push_str(&quoted(Path::new(argument))?);
            }
            script.push_str("; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; ");
        }
        script.push_str("exit 0 } catch { Write-Error $_ -ErrorAction Continue; exit 1 }");
        Ok(script)
    }
}

fn check_variable(name: &str, value: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
        return Err("Invalid environment variable name or value".into());
    }
    Ok(())
}

fn normal_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

fn nearest(file: &Path, markers: &[&str]) -> Option<PathBuf> {
    file.parent()?
        .ancestors()
        .find(|directory| {
            markers
                .iter()
                .any(|marker| directory.join(marker).is_file())
        })
        .map(Path::to_path_buf)
}

#[cfg(windows)]
fn run_folder() -> std::io::Result<PathBuf> {
    Ok(std::env::temp_dir().join("lightline-run"))
}

/// Linux has one temp folder for all users, and what is in this one gets
/// run: it must be this user's alone.
#[cfg(not(windows))]
fn run_folder() -> std::io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let user = unsafe { libc::getuid() };
    let folder = std::env::temp_dir().join(format!("lightline-run-{user}"));
    // It is mostly there already; what is there is what counts.
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&folder);
    let found = std::fs::symlink_metadata(&folder)?;
    if !found.is_dir() || found.uid() != user || found.mode() & 0o077 != 0 {
        return Err(std::io::Error::other(format!(
            "{} is open to other users; delete it and run again",
            folder.display()
        )));
    }
    Ok(folder)
}

/// Where Run puts the program built from the C or C++ file `source`: beside
/// it on Windows. Elsewhere its name would have no extension, and could be
/// that of a file or folder of the project.
pub fn c_program(source: &Path) -> std::io::Result<PathBuf> {
    if cfg!(windows) {
        return Ok(source.with_extension("exe"));
    }
    Ok(build_output_dir(source)?.join(source.file_stem().unwrap_or_default()))
}

/// What else the C or C++ compiler needs to be told. On Linux the functions
/// of math.h are in a library of their own.
pub fn c_link_options() -> Vec<OsString> {
    if cfg!(windows) {
        Vec::new()
    } else {
        vec!["-lm".into()]
    }
}

/// Where the program built from one source file goes: its own folder under
/// the system temp directory, so running a file never adds files to the
/// project beside it.
pub fn build_output_dir(source: &Path) -> std::io::Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    let directory = run_folder()?.join(format!("{stem}-{:016x}", hasher.finish()));
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

pub fn prepare(file: &Path) -> Result<RunPlan, String> {
    prepare_with(file, crate::workflow::resolve_command)
}

/// Runs `file` as `language`, whatever its name says: the language chosen
/// for it in the status bar's language picker.
pub fn prepare_as(file: &Path, language: Language) -> Result<RunPlan, String> {
    prepare_language(file, Some(language), crate::workflow::resolve_command)
}

fn prepare_with(file: &Path, resolve: impl Fn(&str) -> Option<PathBuf>) -> Result<RunPlan, String> {
    prepare_language(file, None, resolve)
}

fn prepare_language(
    file: &Path,
    language: Option<Language>,
    resolve: impl Fn(&str) -> Option<PathBuf>,
) -> Result<RunPlan, String> {
    let file = normal_path(&std::path::absolute(file).map_err(|error| error.to_string())?);
    if !file.is_file() {
        return Err("Save the file before running it".into());
    }
    let named = Language::for_path(&file);
    let language = language.or(named).ok_or("This file type cannot be run")?;
    // `go run` and tsx decide how to read a file from its name, so these two
    // can't run a file under another name.
    if language == Language::Go && named != Some(Language::Go) {
        return Err(
            "Go runs only files whose names end in .go. Rename the file to run it as Go.".into(),
        );
    }
    if language == Language::TypeScript
        && !matches!(named, Some(Language::TypeScript | Language::JavaScript))
    {
        return Err("TypeScript runs only .ts, .tsx, .mts, .cts and JavaScript files. Rename the file to run it as TypeScript.".into());
    }
    let cwd = file
        .parent()
        .ok_or("The file has no parent directory")?
        .to_path_buf();
    let require = |name: &str, hint: &str| {
        resolve(name).ok_or_else(|| format!("{name} was not found on PATH. {hint}"))
    };
    let single = |cwd, program, arguments| RunPlan {
        cwd,
        commands: vec![RunCommand { program, arguments }],
    };
    match language {
        Language::JavaScript | Language::TypeScript => {
            let project = nearest(&file, &["package.json"]);
            if let Some(root) = &project {
                let package = std::fs::read(root.join("package.json"))
                    .map_err(|error| format!("Could not read package.json: {error}"))?;
                let package: serde_json::Value = serde_json::from_slice(&package)
                    .map_err(|error| format!("Invalid package.json: {error}"))?;
                for task in ["start", "dev"] {
                    if package
                        .get("scripts")
                        .and_then(|scripts| scripts.get(task))
                        .and_then(|value| value.as_str())
                        .is_some_and(|value| !value.trim().is_empty())
                    {
                        return Ok(single(
                            root.clone(),
                            require(
                                "npm",
                                "Install Node.js from https://nodejs.org/ (includes node and npm), then restart LightLine.",
                            )?,
                            vec!["run".into(), task.into()],
                        ));
                    }
                }
            }
            if language == Language::JavaScript {
                Ok(single(
                    cwd,
                    require(
                        "node",
                        "Install Node.js from https://nodejs.org/ (includes node and npm), then restart LightLine.",
                    )?,
                    vec![file.into()],
                ))
            } else {
                require(
                    "node",
                    "Install Node.js from https://nodejs.org/ (includes node and npm), then restart LightLine.",
                )?;
                // Search every enclosing package: a monorepo often hoists tsx.
                let local =
                    file.parent()
                        .into_iter()
                        .flat_map(Path::ancestors)
                        .find_map(|root| {
                            let executable = root
                                .join("node_modules/.bin")
                                .join(if cfg!(windows) { "tsx.cmd" } else { "tsx" });
                            executable.is_file().then_some(executable)
                        });
                let tsx = local.or_else(|| resolve("tsx"))
                    .ok_or("tsx was not found. Install it in the project with `npm install --save-dev tsx`, or globally with `npm install -g tsx`.")?;
                Ok(single(project.unwrap_or(cwd), tsx, vec![file.into()]))
            }
        }
        Language::Go => {
            let go = require(
                "go",
                "Install Go from https://go.dev/dl/, then restart LightLine.",
            )?;
            let target = if nearest(&file, &["go.mod", "go.work"]).is_some() {
                OsString::from(".")
            } else {
                file.into_os_string()
            };
            Ok(single(cwd, go, vec!["run".into(), target]))
        }
        Language::Rust => {
            if let Some(root) = nearest(&file, &["Cargo.toml"]) {
                let manifest = root.join("Cargo.toml");
                let content =
                    std::fs::read_to_string(&manifest).map_err(|error| error.to_string())?;
                let config: toml::Value = toml::from_str(&content)
                    .map_err(|error| format!("Invalid Cargo.toml: {error}"))?;
                let relative = file.strip_prefix(&root).unwrap_or(&file);
                let mut target = Vec::new();
                let mut belongs = relative.starts_with("src") || relative.starts_with("examples");
                for (table, flag) in [("bin", "--bin"), ("example", "--example")] {
                    if let Some(entries) = config.get(table).and_then(toml::Value::as_array) {
                        for entry in entries {
                            if entry
                                .get("path")
                                .and_then(toml::Value::as_str)
                                .is_some_and(|path| root.join(path) == file)
                                && let Some(name) = entry.get("name").and_then(toml::Value::as_str)
                            {
                                target = vec![flag.into(), OsString::from(name)];
                                belongs = true;
                            }
                        }
                    }
                }
                if belongs {
                    if target.is_empty() {
                        for (directory, flag) in [
                            (root.join("src/bin"), "--bin"),
                            (root.join("examples"), "--example"),
                        ] {
                            if let Ok(relative) = file.strip_prefix(directory) {
                                let mut components = relative.components();
                                if let Some(first) = components.next() {
                                    let name = if components.next().is_some() {
                                        first.as_os_str()
                                    } else {
                                        file.file_stem().unwrap_or_default()
                                    };
                                    target = vec![flag.into(), name.into()];
                                }
                            }
                        }
                    }
                    let mut arguments =
                        vec!["run".into(), "--manifest-path".into(), manifest.into()];
                    arguments.extend(target);
                    return Ok(single(
                        root,
                        require(
                            "cargo",
                            "Install Rust through https://rustup.rs/ (includes cargo and rustc), then restart LightLine.",
                        )?,
                        arguments,
                    ));
                }
            }
            let rustc = require(
                "rustc",
                "Install Rust through https://rustup.rs/ (includes cargo and rustc), then restart LightLine.",
            )?;
            let directory = build_output_dir(&file)
                .map_err(|error| format!("Could not create run output directory: {error}"))?;
            let mut output_name = file
                .file_stem()
                .ok_or("Invalid Rust filename")?
                .to_os_string();
            if cfg!(windows) {
                output_name.push(".exe");
            }
            let output = directory.join(output_name);
            Ok(RunPlan {
                cwd,
                commands: vec![
                    RunCommand {
                        program: rustc,
                        arguments: vec![
                            "--edition=2024".into(),
                            "--crate-name".into(),
                            "lightline_run".into(),
                            file.into(),
                            "-o".into(),
                            output.clone().into(),
                        ],
                    },
                    RunCommand {
                        program: output,
                        arguments: Vec::new(),
                    },
                ],
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    /// A test's own folder under target/, deleted when the test ends, pass
    /// or fail: every run used to leave five behind.
    struct Fixture(PathBuf);

    impl std::ops::Deref for Fixture {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> Fixture {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!(
                "runner-unit-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&root).unwrap();
        Fixture(root)
    }

    fn write(root: &Path, name: &str, text: &str) -> PathBuf {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn tool(name: &str) -> Option<PathBuf> {
        Some(PathBuf::from(format!("{name}.exe")))
    }

    #[test]
    fn sh_commands_quote_every_word() {
        let mut plan = RunPlan {
            cwd: "/work".into(),
            commands: vec![
                RunCommand {
                    program: "/usr/bin/cc".into(),
                    arguments: vec!["it's $HOME.c".into()],
                },
                RunCommand {
                    program: "/tmp/a b".into(),
                    arguments: Vec::new(),
                },
            ],
        };
        assert_eq!(
            plan.sh_command_with_environment(&BTreeMap::new()).unwrap(),
            r"'/usr/bin/cc' 'it'\''s $HOME.c' || exit $?; exec '/tmp/a b'"
        );
        plan.commands.remove(0);
        let environment = BTreeMap::from([("a.b".to_string(), "1 2".to_string())]);
        assert_eq!(
            plan.sh_command_with_environment(&environment).unwrap(),
            "exec /usr/bin/env 'a.b=1 2' '/tmp/a b'"
        );
        plan.commands[0].program = "/tmp/a=b".into();
        assert_eq!(
            plan.sh_command_with_environment(&environment).unwrap(),
            r#"exec /usr/bin/env 'a.b=1 2' /bin/sh -c 'exec "$@"' sh '/tmp/a=b'"#
        );
        let invalid = BTreeMap::from([("a=b".to_string(), String::new())]);
        assert!(plan.sh_command_with_environment(&invalid).is_err());
    }

    #[test]
    fn package_scripts_take_precedence_and_use_project_root() {
        let root = fixture();
        write(
            &root,
            "package.json",
            r#"{"scripts":{"start":"node entry.js","dev":"tsx watch entry.ts"}}"#,
        );
        let file = write(&root, "src/helper.ts", "export const value = 42;");
        let plan = prepare_with(&file, tool).unwrap();
        assert_eq!(plan.cwd, *root);
        assert_eq!(plan.commands[0].program, Path::new("npm.exe"));
        assert_eq!(plan.commands[0].arguments, ["run", "start"]);
    }

    #[test]
    fn typescript_prefers_project_local_tsx_and_javascript_uses_node() {
        let root = fixture();
        write(&root, "package.json", "{}");
        let executable = write(
            &root,
            if cfg!(windows) {
                "node_modules/.bin/tsx.cmd"
            } else {
                "node_modules/.bin/tsx"
            },
            "",
        );
        let ts = write(&root, "src/main.tsx", "const element = <div/>;");
        let plan = prepare_with(&ts, tool).unwrap();
        assert_eq!(plan.commands[0].program, executable);
        assert_eq!(plan.cwd, *root);
        let js = write(&root, "main.mjs", "console.log(42)");
        assert_eq!(
            prepare_with(&js, tool).unwrap().commands[0].program,
            Path::new("node.exe")
        );
    }

    #[test]
    fn go_runs_whole_package_in_a_module_and_standalone_file_otherwise() {
        let root = fixture();
        let file = write(&root, "cmd/tool/main.go", "package main");
        let standalone = prepare_with(&file, tool).unwrap();
        assert_eq!(Path::new(&standalone.commands[0].arguments[1]), file);
        write(&root, "go.mod", "module example.com/tool\n");
        let package = prepare_with(&file, tool).unwrap();
        assert_eq!(package.cwd, file.parent().unwrap());
        assert_eq!(package.commands[0].arguments, ["run", "."]);
    }

    #[test]
    fn rust_uses_cargo_targets_but_compiles_loose_files_separately() {
        let root = fixture();
        write(
            &root,
            "Cargo.toml",
            "[package]\nname = 'runner-test'\nversion = '0.1.0'\n",
        );
        for (name, flag, target) in [
            ("src/bin/tool.rs", "--bin", "tool"),
            ("examples/demo/main.rs", "--example", "demo"),
        ] {
            let file = write(&root, name, "fn main() {}");
            let plan = prepare_with(&file, tool).unwrap();
            assert_eq!(plan.commands[0].program, Path::new("cargo.exe"));
            assert_eq!(
                &plan.commands[0].arguments[3..],
                [OsString::from(flag), OsString::from(target)]
            );
        }
        let loose = write(&root, "loose file.test.rs", "fn main() {}");
        let plan = prepare_with(&loose, tool).unwrap();
        assert_eq!(plan.commands.len(), 2);
        assert_eq!(plan.commands[0].program, Path::new("rustc.exe"));
        assert_eq!(
            plan.commands[1].program.file_name().unwrap(),
            if cfg!(windows) {
                "loose file.test.exe"
            } else {
                "loose file.test"
            }
        );
        // Built outside the project, in a folder of its own.
        let built_in = plan.commands[1].program.parent().unwrap();
        assert_eq!(built_in, build_output_dir(&loose).unwrap());
        assert!(built_in.starts_with(std::env::temp_dir()));
        assert!(!root.join(".lightline-run").exists());
        let other = write(&root, "other.rs", "fn main() {}");
        assert_ne!(build_output_dir(&other).unwrap(), built_in);
    }

    #[test]
    fn a_chosen_language_runs_files_of_any_name_its_tool_accepts() {
        let root = fixture();
        let script = write(&root, "build", "console.log(42)");
        assert!(prepare_with(&script, tool).is_err());
        let plan = prepare_language(&script, Some(Language::JavaScript), tool).unwrap();
        assert_eq!(plan.commands[0].program, Path::new("node.exe"));
        assert_eq!(plan.commands[0].arguments, [script.as_os_str()]);
        let rust = prepare_language(&script, Some(Language::Rust), tool).unwrap();
        assert_eq!(rust.commands[0].program, Path::new("rustc.exe"));
        for language in [Language::Go, Language::TypeScript] {
            assert!(
                prepare_language(&script, Some(language), tool)
                    .unwrap_err()
                    .contains("Rename the file")
            );
        }
        let js = write(&root, "main.js", "console.log(42)");
        assert!(prepare_language(&js, Some(Language::TypeScript), tool).is_ok());
    }

    #[test]
    fn unsupported_files_and_missing_tools_report_errors() {
        let root = fixture();
        let json = write(&root, "data.json", "{}");
        assert!(
            prepare_with(&json, tool)
                .unwrap_err()
                .contains("cannot be run")
        );
        let js = write(&root, "main.js", "console.log(42)");
        assert!(
            prepare_with(&js, |_| None)
                .unwrap_err()
                .contains("node was not found")
        );
        assert!(
            prepare_with(&root.join("missing.ts"), tool)
                .unwrap_err()
                .contains("Save")
        );
    }
}
