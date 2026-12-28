//! Linux and macOS: one watcher (inotify, FSEvents) for all folders, since a
//! Linux user can have only so many, started with the first folder.

use super::{Change, State, Wake, report};
use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The folders by their real path, each with the paths callers gave for it.
/// The system reports real paths (macOS: /private/var for /var).
#[derive(Default)]
struct Folders {
    watched: HashMap<PathBuf, Vec<PathBuf>>,
    /// Moved or deleted while they were watched. The system watches the
    /// folder rather than its path, so nothing is reported for the path
    /// until `Backend::repair`.
    gone: HashMap<PathBuf, Gone>,
}

#[derive(Default)]
struct Gone {
    given: Vec<PathBuf>,
    /// What was left of the system's watch on it has been removed.
    unwatched: bool,
}

impl Folders {
    /// `path` went away, and the watched folders in it with it: the system
    /// says nothing about those.
    fn lose(&mut self, path: &Path) {
        let lost: Vec<PathBuf> = self
            .watched
            .keys()
            .filter(|real| real.starts_with(path))
            .cloned()
            .collect();
        for real in lost {
            let given = self.watched.remove(&real).unwrap_or_default();
            let gone = self.gone.entry(real).or_default();
            gone.given.extend(given);
            gone.unwatched = false;
        }
    }

    /// Takes the given path `directory` off the folder `real`. Whether the
    /// system can stop watching it: no other path for it is left.
    fn forget(&mut self, real: &Path, directory: &Path) -> bool {
        if let Some(given) = self.watched.get_mut(real) {
            given.retain(|path| path != directory);
            if given.is_empty() {
                self.watched.remove(real);
            }
        }
        if let Some(gone) = self.gone.get_mut(real) {
            gone.given.retain(|path| path != directory);
            if gone.given.is_empty() {
                self.gone.remove(real);
            }
        }
        !self.watched.contains_key(real) && !self.gone.contains_key(real)
    }

    /// The given paths of the folders that are gone, at or in `path`.
    fn gone_in(&self, path: &Path) -> Vec<PathBuf> {
        self.gone
            .iter()
            .filter(|(real, _)| real.starts_with(path))
            .flat_map(|(_, gone)| gone.given.iter().cloned())
            .collect()
    }
}

pub(super) struct Backend {
    state: Arc<Mutex<State>>,
    wake: Wake,
    folders: Arc<Mutex<Folders>>,
    system: Arc<Mutex<Option<RecommendedWatcher>>>,
}

// `folders` is never held while calling the system: its thread takes it to
// report, and answers the call.
impl Backend {
    pub(super) fn new(state: Arc<Mutex<State>>, wake: Wake) -> Self {
        Self {
            state,
            wake,
            folders: Arc::default(),
            system: Arc::default(),
        }
    }

    /// None when the folder can't be watched: it doesn't exist, or the
    /// system's limit is reached.
    pub(super) fn watch(&self, directory: &Path) -> Option<DirectoryWatch> {
        // A moved folder's old watch would be shared with its new path, and
        // end with it.
        self.repair();
        let real = directory.canonicalize().ok()?;
        let mut system = self.system.lock().unwrap();
        if system.is_none() {
            let (state, wake) = (self.state.clone(), self.wake.clone());
            let folders = self.folders.clone();
            *system = notify::recommended_watcher(move |event: notify::Result<Event>| {
                if let Ok(event) = event {
                    changed(&event, &folders, &state, &wake);
                }
            })
            .ok();
        }
        let system = system.as_mut()?;
        // Noted first, so its removal isn't missed while the watch starts.
        let known = {
            let mut folders = self.folders.lock().unwrap();
            let given = folders.watched.entry(real.clone()).or_default();
            given.push(directory.to_path_buf());
            given.len() > 1
        };
        if !known && system.watch(&real, RecursiveMode::NonRecursive).is_err() {
            self.folders.lock().unwrap().forget(&real, directory);
            return None;
        }
        Some(DirectoryWatch {
            directory: directory.to_path_buf(),
            real,
            folders: self.folders.clone(),
            system: self.system.clone(),
        })
    }

    /// Watches the folders that were moved or deleted and are back. The
    /// system is only called for a folder that has just gone or is back: on
    /// macOS every call starts its one stream of changes anew.
    pub(super) fn repair(&self) {
        let gone: Vec<(PathBuf, bool)> = {
            let folders = self.folders.lock().unwrap();
            let gone = folders.gone.iter();
            gone.map(|(real, gone)| (real.clone(), gone.unwatched))
                .collect()
        };
        if gone.is_empty() {
            return;
        }
        let mut system = self.system.lock().unwrap();
        let Some(system) = system.as_mut() else {
            return;
        };
        for (real, unwatched) in gone {
            if !unwatched {
                let _ = system.unwatch(&real);
                if let Some(gone) = self.folders.lock().unwrap().gone.get_mut(&real) {
                    gone.unwatched = true;
                }
            }
            if !real.is_dir() {
                continue;
            }
            // Noted first, as in `watch`.
            let given = {
                let mut folders = self.folders.lock().unwrap();
                let given = folders.gone.remove(&real).unwrap_or_default().given;
                let watched = folders.watched.entry(real.clone()).or_default();
                watched.extend(given.iter().cloned());
                given
            };
            if system.watch(&real, RecursiveMode::NonRecursive).is_err() {
                let mut folders = self.folders.lock().unwrap();
                if let Some(given) = folders.watched.remove(&real) {
                    let gone = folders.gone.entry(real).or_default();
                    gone.given.extend(given);
                    gone.unwatched = true;
                }
                continue;
            }
            // Anything may have changed while it wasn't watched.
            for directory in &given {
                report(&self.state, &self.wake, directory, None);
            }
        }
    }
}

/// A watched folder, until this is dropped.
pub(super) struct DirectoryWatch {
    directory: PathBuf,
    real: PathBuf,
    folders: Arc<Mutex<Folders>>,
    system: Arc<Mutex<Option<RecommendedWatcher>>>,
}

impl DirectoryWatch {
    /// Nothing to ask ahead of time: folders have no threads of their own.
    pub(super) fn signal(&self) {}
}

impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        let mut system = self.system.lock().unwrap();
        let unused = self
            .folders
            .lock()
            .unwrap()
            .forget(&self.real, &self.directory);
        if unused && let Some(system) = system.as_mut() {
            // Fails when the folder is gone, which stopped the watch.
            let _ = system.unwatch(&self.real);
        }
    }
}

/// Reports what `event` says about the watched folders.
fn changed(event: &Event, folders: &Mutex<Folders>, state: &Mutex<State>, wake: &Wake) {
    if event.need_rescan() {
        // Changes were lost: anything may differ, and a folder may have gone.
        // The UI's next `poll` watches them all again.
        let given = {
            let mut folders = folders.lock().unwrap();
            folders.lose(Path::new("/"));
            folders.gone_in(Path::new("/"))
        };
        for directory in &given {
            report(state, wake, directory, None);
        }
        return;
    }
    let entries = match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            true
        }
        EventKind::Any | EventKind::Modify(_) => false,
        // Read, opened or closed.
        EventKind::Access(_) | EventKind::Other => return,
    };
    for path in &event.paths {
        if entries {
            // Watched folders went away, or ones that had are back: the UI's
            // next `poll` repairs them.
            let given = {
                let mut folders = folders.lock().unwrap();
                if !matches!(event.kind, EventKind::Create(_)) {
                    folders.lose(path);
                }
                folders.gone_in(path)
            };
            for directory in &given {
                report(state, wake, directory, None);
            }
        }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            continue;
        };
        let given = {
            let folders = folders.lock().unwrap();
            folders.watched.get(parent).cloned().unwrap_or_default()
        };
        for directory in &given {
            let change = Change {
                name: name.to_string_lossy().into_owned(),
                entries,
            };
            report(state, wake, directory, Some(vec![change]));
        }
    }
}
