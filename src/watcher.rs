//! Tells the UI thread when an open file changes on disk or a folder the
//! Explorer shows gains or loses entries. Nothing runs until the system
//! reports a change (`windows.rs`, `unix.rs`); the UI is woken once per burst
//! and reads the events with `poll`.

#[cfg(windows)]
#[path = "watcher/windows.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "watcher/unix.rs"]
mod platform;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Events emitted by the file watcher to the UI thread.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WatchEvent {
    /// A watched file was written, replaced or deleted.
    FileChanged(PathBuf),
    /// A watched folder gained, lost or renamed an entry.
    DirectoryChanged(PathBuf),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct State {
    // `key` of the path -> the path as the caller gave it.
    files: HashMap<String, PathBuf>,
    // Folders whose entries the caller lists.
    listed: HashSet<PathBuf>,
    pending: Vec<WatchEvent>,
}

impl State {
    fn push(&mut self, event: WatchEvent) {
        if !self.pending.contains(&event) {
            self.pending.push(event);
        }
    }
}

/// What a path is looked up by. Names on Windows and macOS are
/// case-insensitive, and change notifications use the case on disk.
fn key(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.into_owned()
    }
}

/// One change the system reported in a folder.
struct Change {
    /// The file or folder it happened to, in that folder.
    name: String,
    /// It was added, removed or renamed, rather than written to.
    entries: bool,
}

/// A handle to the watcher. Dropping it stops every watch thread.
pub struct FileWatcher {
    state: Arc<Mutex<State>>,
    // Before the backend they came from, so they're dropped first.
    watches: Mutex<HashMap<PathBuf, platform::DirectoryWatch>>,
    backend: platform::Backend,
}

impl FileWatcher {
    /// `wake` is called (from a watch thread) when events become available
    /// to `poll` after none were waiting.
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let state = Arc::<Mutex<State>>::default();
        Self {
            backend: platform::Backend::new(state.clone(), Arc::new(wake)),
            state,
            watches: Mutex::default(),
        }
    }

    /// Reports entries added to, removed from or renamed in `path`.
    pub fn watch_directory(&self, path: PathBuf) {
        self.state.lock().unwrap().listed.insert(path.clone());
        self.ensure_watch(path);
    }

    /// Stops listing every folder (the workspace was closed or replaced).
    pub fn unwatch_directories(&self) {
        self.state.lock().unwrap().listed.clear();
        self.drop_unneeded_watches();
    }

    /// Reports changes to `path`, such as an edit made outside LightLine.
    pub fn watch_file(&self, path: PathBuf) {
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            return;
        };
        self.state.lock().unwrap().files.insert(key(&path), path);
        self.ensure_watch(parent);
    }

    /// Stops reporting changes to `path` (e.g. when its tab is closed).
    pub fn unwatch_file(&self, path: PathBuf) {
        self.state.lock().unwrap().files.remove(&key(&path));
        self.drop_unneeded_watches();
    }

    /// The events since the last call, oldest first. Non-blocking.
    pub fn poll(&self) -> Vec<WatchEvent> {
        let events = std::mem::take(&mut self.state.lock().unwrap().pending);
        // After taking the events, so that what this finds wakes the UI again.
        self.backend.repair();
        events
    }

    fn ensure_watch(&self, directory: PathBuf) {
        let mut watches = self.watches.lock().unwrap();
        if watches.contains_key(&directory) {
            return;
        }
        if let Some(watch) = self.backend.watch(&directory) {
            watches.insert(directory, watch);
        }
    }

    // Stops the threads of folders that are neither listed nor hold a
    // watched file.
    fn drop_unneeded_watches(&self) {
        let needed: HashSet<PathBuf> = {
            let state = self.state.lock().unwrap();
            state
                .files
                .values()
                .filter_map(|path| path.parent().map(Path::to_path_buf))
                .chain(state.listed.iter().cloned())
                .collect()
        };
        let stopped: Vec<platform::DirectoryWatch> = {
            let mut watches = self.watches.lock().unwrap();
            let gone: Vec<PathBuf> = watches
                .keys()
                .filter(|directory| !needed.contains(*directory))
                .cloned()
                .collect();
            gone.iter()
                .filter_map(|directory| watches.remove(directory))
                .collect()
        };
        drop(stopped);
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        // Signal every thread first, then wait for them together.
        let watches = std::mem::take(&mut *self.watches.lock().unwrap());
        for watch in watches.values() {
            watch.signal();
        }
        drop(watches);
    }
}

/// Notes the changes in `directory`, and wakes the UI if it had none waiting.
fn report(state: &Mutex<State>, wake: &Wake, directory: &Path, changes: Option<Vec<Change>>) {
    let mut state = state.lock().unwrap();
    let was_empty = state.pending.is_empty();
    record(&mut state, directory, changes);
    if was_empty && !state.pending.is_empty() {
        drop(state);
        wake();
    }
}

// Turns the changes in `directory` into events for the files and folders
// being watched; `None` means the changes were lost and anything may differ.
fn record(state: &mut State, directory: &Path, changes: Option<Vec<Change>>) {
    let listed = state.listed.contains(directory);
    let Some(changes) = changes else {
        let files: Vec<PathBuf> = state
            .files
            .values()
            .filter(|path| path.parent() == Some(directory))
            .cloned()
            .collect();
        for path in files {
            state.push(WatchEvent::FileChanged(path));
        }
        if listed {
            state.push(WatchEvent::DirectoryChanged(directory.to_path_buf()));
        }
        return;
    };
    for change in changes {
        let path = directory.join(&change.name);
        if let Some(file) = state.files.get(&key(&path)).cloned() {
            state.push(WatchEvent::FileChanged(file));
        }
        if listed && change.entries {
            state.push(WatchEvent::DirectoryChanged(directory.to_path_buf()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lightline-watcher-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // Polls until `want` shows up, collecting everything seen.
    fn wait_for(watcher: &FileWatcher, want: &WatchEvent) -> Vec<WatchEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            seen.extend(watcher.poll());
            if seen.contains(want) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        seen
    }

    #[test]
    fn file_edits_and_folder_entries_are_reported_and_wake_once() {
        let dir = temp_dir("events");
        let file = dir.join("Test.txt");
        std::fs::write(&file, "initial").unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let watcher = FileWatcher::start(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        // Registered with different case than on disk, where that's the
        // same file.
        let registered = if cfg!(any(windows, target_os = "macos")) {
            dir.join("test.TXT")
        } else {
            file.clone()
        };
        watcher.watch_file(registered.clone());
        watcher.watch_directory(dir.clone());
        thread::sleep(Duration::from_millis(100));

        std::fs::write(&file, "modified").unwrap();
        let seen = wait_for(&watcher, &WatchEvent::FileChanged(registered.clone()));
        assert!(
            seen.contains(&WatchEvent::FileChanged(registered.clone())),
            "{seen:?}"
        );
        // An edit isn't an entry change. (macOS can report the file's creation
        // along with it.)
        assert!(
            cfg!(target_os = "macos") || !seen.contains(&WatchEvent::DirectoryChanged(dir.clone())),
            "{seen:?}"
        );
        assert!(wakes.load(Ordering::SeqCst) >= 1);

        // Many entries at once: one wake until the events are read. (A write
        // can arrive as two notifications; let the second land first.)
        thread::sleep(Duration::from_millis(200));
        watcher.poll();
        let before = wakes.load(Ordering::SeqCst);
        for index in 0..20 {
            std::fs::write(dir.join(format!("new-{index}.txt")), "x").unwrap();
        }
        thread::sleep(Duration::from_millis(300));
        assert_eq!(wakes.load(Ordering::SeqCst), before + 1);
        let seen = watcher.poll();
        assert_eq!(seen, [WatchEvent::DirectoryChanged(dir.clone())]);

        drop(watcher);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // The system's watch follows a moved folder, not the path it had.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_moved_away_is_watched_again_when_it_is_back() {
        let dir = temp_dir("moved");
        let (folder, away) = (dir.join("src"), dir.join("away"));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        let watcher = FileWatcher::start(|| {});
        let file = folder.join("a.txt");
        watcher.watch_file(file.clone());
        std::fs::rename(&folder, &away).unwrap();
        // Told that the file may be gone.
        let changed = WatchEvent::FileChanged(file.clone());
        assert!(wait_for(&watcher, &changed).contains(&changed));

        // Watching the new path, then dropping the old one, keeps the new.
        let moved = away.join("a.txt");
        watcher.watch_file(moved.clone());
        watcher.unwatch_file(file.clone());
        std::fs::write(&moved, "x").unwrap();
        let changed = WatchEvent::FileChanged(moved.clone());
        assert!(wait_for(&watcher, &changed).contains(&changed));

        // Back, and watched again by itself.
        watcher.unwatch_file(moved);
        watcher.watch_file(file.clone());
        assert!(watcher.watches.lock().unwrap().is_empty());
        std::fs::rename(&away, &folder).unwrap();
        watcher.watch_file(file.clone());
        std::fs::rename(&folder, &away).unwrap();
        std::fs::rename(&away, &folder).unwrap();
        thread::sleep(Duration::from_millis(200));
        watcher.poll();
        watcher.poll();
        std::fs::write(&file, "y").unwrap();
        let changed = WatchEvent::FileChanged(file);
        assert!(wait_for(&watcher, &changed).contains(&changed));

        // So is a folder in it, which the system says nothing about.
        let inner = folder.join("inner").join("b.txt");
        watcher.watch_directory(dir.clone());
        watcher.watch_directory(folder.clone());
        watcher.watch_file(inner.clone());
        std::fs::rename(&folder, &away).unwrap();
        std::fs::rename(&away, &folder).unwrap();
        thread::sleep(Duration::from_millis(200));
        watcher.poll();
        watcher.poll();
        std::fs::write(&inner, "z").unwrap();
        let changed = WatchEvent::FileChanged(inner);
        assert!(wait_for(&watcher, &changed).contains(&changed));
        drop(watcher);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unwatched_paths_stay_quiet_and_drop_stops_threads() {
        let dir = temp_dir("quiet");
        let watcher = FileWatcher::start(|| {});
        watcher.watch_file(dir.join("open.txt"));
        watcher.unwatch_file(dir.join("open.txt"));
        assert!(watcher.watches.lock().unwrap().is_empty());
        watcher.watch_directory(dir.clone());
        watcher.unwatch_directories();
        std::fs::write(dir.join("other.txt"), "x").unwrap();
        thread::sleep(Duration::from_millis(200));
        assert!(watcher.poll().is_empty());
        // A folder that doesn't exist is simply not watched.
        watcher.watch_file(dir.join("missing").join("file.txt"));
        drop(watcher);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
