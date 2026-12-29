use super::*;
use lightline::run_config::Configurations;

impl App {
    pub(super) fn run_configuration_root(&self) -> Option<PathBuf> {
        self.workspace_root
            .clone()
            .or_else(|| {
                self.doc()
                    .path
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
            })
            .map(|root| PathBuf::from(display_path(&root)))
    }

    pub(super) fn prepare_configured_file(
        &mut self,
        file: &Path,
    ) -> Result<lightline::runner::RunPlan, String> {
        use lightline::runner::{RunCommand, RunPlan};
        let file = PathBuf::from(display_path(file));
        let extension = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if extension == "py" || extension == "pyw" {
            let root = workflow::python_project_root(&file, self.workspace_root.as_deref());
            let interpreter = self
                .resolve_python_interpreter(&root)
                .ok_or(super::panels::PYTHON_NOT_FOUND)?;
            return Ok(RunPlan {
                cwd: PathBuf::from(display_path(&root)),
                commands: vec![RunCommand {
                    program: PathBuf::from(display_path(&interpreter)),
                    arguments: vec!["-u".into(), file.into()],
                }],
            });
        }
        if matches!(extension.as_str(), "c" | "cc" | "cpp" | "cxx") {
            let cpp = extension != "c";
            let compiler = workflow::detect_c_compiler(cpp)
                .ok_or_else(|| super::panels::c_compiler_missing(cpp))?;
            let folder = file.parent().ok_or("The file has no parent directory")?;
            let folder = folder.to_path_buf();
            let output_dir =
                lightline::runner::build_output_dir(&file).map_err(|e| e.to_string())?;
            let mut name = file.file_stem().ok_or("Invalid filename")?.to_os_string();
            name.push(std::env::consts::EXE_SUFFIX);
            let output = output_dir.join(name);
            let mut arguments: Vec<std::ffi::OsString> =
                vec![file.into(), "-o".into(), output.clone().into()];
            arguments.extend(lightline::runner::c_link_options());
            return Ok(RunPlan {
                cwd: folder,
                commands: vec![
                    RunCommand {
                        program: workflow::resolve_command(compiler).ok_or("Compiler not found")?,
                        arguments,
                    },
                    RunCommand {
                        program: output,
                        arguments: Vec::new(),
                    },
                ],
            });
        }
        lightline::runner::prepare(&file)
    }

    pub(super) fn run_selected_configuration(&mut self, hwnd: Win) -> bool {
        let Some(root) = self.run_configuration_root() else {
            return false;
        };
        // Where to save, or File changed on disk, is being asked: the run
        // starts once it's saved, so it's handled, and isn't an error yet.
        let mut waiting = false;
        let result = (|| {
            let saved = Configurations::load(&root)?;
            let Some(config) = saved.active() else {
                return Ok(None);
            };
            // A background save, of this tab or the entry's, finishes first.
            self.finish_background_save(hwnd);
            let again: AfterSave = Box::new(|app, hwnd| {
                app.run_selected_configuration(hwnd);
            });
            if self.doc().is_dirty() && !self.tab().read_only() && !self.save_then(hwnd, again) {
                if self.awaiting_answer() {
                    waiting = true;
                    self.status = "Save the file before running this configuration".into();
                    return Ok(None);
                }
                return Err("Save the file before running this configuration".into());
            }
            // Keep unsaved editor changes out of the launch, including an entry tab.
            let entry = config.entry(&root, self.doc().path.as_deref()).ok();
            if let Some(entry) = &entry {
                for index in 0..self.tabs.len() {
                    if self.tabs[index]
                        .document
                        .path
                        .as_deref()
                        .is_some_and(|path| {
                            std::fs::canonicalize(path)
                                .ok()
                                .zip(std::fs::canonicalize(entry).ok())
                                .is_some_and(|(a, b)| a == b)
                        })
                        && self.tabs[index].document.is_dirty()
                    {
                        return Err("Save the entry file before running this configuration".into());
                    }
                }
            }
            let mut plan = match config.command_plan(&root)? {
                Some(plan) => plan,
                None => {
                    self.prepare_configured_file(&config.entry(&root, self.doc().path.as_deref())?)?
                }
            };
            config.apply(&root, &mut plan)?;
            let command = plan.shell_command_with_environment(&config.environment)?;
            Ok(Some((plan.cwd, command, config.name.clone())))
        })();
        if waiting {
            return true;
        }
        match result {
            Ok(None) => false,
            Ok(Some((cwd, command, name))) => {
                self.poll_terminal(hwnd);
                let was_running = self.run_session.is_some();
                self.start_language_run(hwnd, cwd, command);
                if !was_running && self.run_session.is_some() {
                    self.status = format!("Running {name}...");
                }
                self.refresh(hwnd);
                true
            }
            Err(error) => {
                self.show_run_error(hwnd, error);
                true
            }
        }
    }
}
