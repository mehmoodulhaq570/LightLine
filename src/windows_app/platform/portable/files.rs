//! The system's file dialogs, through rfd: the desktop's own on Linux (its
//! portal) and macOS. One is made here, on the window's thread, as macOS
//! wants, and waited for on another.

use super::win::{Message, host, send};
use crate::windows_app::platform::{FileFilter, Pick};
use rfd::{AsyncFileDialog, FileHandle};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How a file dialog ended.
#[derive(Debug)]
pub(super) struct Picked {
    /// Which one: `Host::picking`.
    pub(super) number: u64,
    /// Empty when it was cancelled, or there was none to show.
    pub(super) paths: Vec<PathBuf>,
    /// Faster than anybody cancels: the system showed none.
    pub(super) at_once: bool,
}

/// Shows a file dialog. What was picked, or nothing when it was cancelled,
/// comes as `Message::Picked`.
pub(super) fn pick(pick: Pick) {
    #[cfg(target_os = "macos")]
    super::mac::edit_menu(true);
    match pick {
        Pick::File { filters, selected } => {
            // The first filter is the one chosen.
            let (before, from) = filters.split_at(selected.min(filters.len()));
            let dialog = with_filters(from.iter().chain(before));
            wait_for(dialog.pick_file(), Vec::from_iter);
        }
        Pick::Files(filters) => wait_for(with_filters(filters.iter()).pick_files(), |files| {
            files.unwrap_or_default()
        }),
        Pick::Save { filters, name } => {
            let dialog = with_filters(filters.iter()).set_file_name(name);
            wait_for(dialog.save_file(), Vec::from_iter);
        }
        Pick::Folder { title } => {
            let dialog = new_dialog().set_title(title);
            wait_for(dialog.pick_folder(), Vec::from_iter);
        }
    }
}

fn wait_for<T>(
    dialog: impl Future<Output = T> + Send + 'static,
    files: impl FnOnce(T) -> Vec<FileHandle> + Send + 'static,
) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    host(|host| host.picking = Some(number));
    std::thread::spawn(move || {
        let asked = Instant::now();
        let picked = files(pollster::block_on(dialog));
        let paths: Vec<PathBuf> = picked.into_iter().map(|file| file.path().into()).collect();
        let at_once = paths.is_empty() && asked.elapsed() < Duration::from_millis(300);
        send(Message::Picked(Picked {
            number,
            paths,
            at_once,
        }));
    });
}

/// In front of LightLine's window, not behind it.
fn new_dialog() -> AsyncFileDialog {
    let dialog = AsyncFileDialog::new();
    host(|host| dialog.clone().set_parent(&*host.window)).unwrap_or(dialog)
}

fn with_filters<'a>(filters: impl Iterator<Item = &'a FileFilter>) -> AsyncFileDialog {
    filters.fold(new_dialog(), |dialog, (name, patterns)| {
        dialog.add_filter(*name, &extensions(patterns))
    })
}

/// Windows' patterns (`*.png;*.jpg`, `*.*`) as rfd takes them (`png`, `jpg`,
/// `*`). A whole name (`python.exe`) is no extension: everything is shown.
fn extensions(patterns: &str) -> Vec<&str> {
    let found: Vec<&str> = patterns
        .split(';')
        .filter_map(|pattern| pattern.strip_prefix("*."))
        .collect();
    if found.is_empty() { vec!["*"] } else { found }
}

#[cfg(test)]
mod tests {
    use super::extensions;

    #[test]
    fn patterns_become_extensions() {
        assert_eq!(extensions("*.png;*.jpg"), ["png", "jpg"]);
        assert_eq!(extensions("*.*"), ["*"]);
        assert_eq!(extensions("python.exe;pythonw.exe"), ["*"]);
    }
}
