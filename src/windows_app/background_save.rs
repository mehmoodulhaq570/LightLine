// Saving a large file off the UI thread. Ctrl+S on a file over
// BACKGROUND_SAVE_BYTES copies its text a slice at a time between input and
// paint (`Document::start_save_copy`; an edit meanwhile first copies the lines
// it changes, so the copy stays one revision), and then a worker writes,
// flushes and moves that into place the way a synchronous save does. A second
// Ctrl+S while the text is still being copied starts over with the newer text.
// Until the save finishes the tab stays unsaved, so
// the recovery snapshot keeps the text; once it has, the document is marked
// saved at the revision that was copied, so edits typed meanwhile stay unsaved.
//
// Only one runs at a time. Anything that needs the file on disk, or a true
// answer to "is it saved?", calls `finish_background_save` first, which waits
// for it on the UI thread: another save, closing a tab or the window, Run and
// Debug, workspace edits, Git writes, Explorer delete and rename.

use super::*;
use lightline::document::SaveStamp;
use std::thread::JoinHandle;

/// Files at least this large (in bytes, not counting CRs) save in the
/// background on Ctrl+S and auto save; smaller ones save on the spot. Measured
/// in a release build (UI-thread cycles of the Ctrl+S key, median of five), a
/// synchronous save took 20-30 M cycles at 1 MB, 27-34 M at 2 MB and 37 M at
/// 4 MB, mostly the write and flush; a background one took 5-8 M at 2-4 MB
/// and 10 M at 40 MB, its copy running in slices afterwards.
pub(super) const BACKGROUND_SAVE_BYTES: usize = 1024 * 1024;

/// Lines copied each tick of SAVE_COPY_TIMER.
const SAVE_COPY_LINES: usize = 50_000;

/// Copies the text of a large file being saved, a slice per tick. Timer
/// messages come only once input and paint are handled, so typing and
/// scrolling go first.
pub(super) const SAVE_COPY_TIMER: usize = 32;

pub(super) struct BackgroundSave {
    // Matches the worker's WorkerMessage::Saved.
    id: u64,
    // The saved document (`Document::id`) and the revision copied.
    doc_id: u64,
    revision: u64,
    path: PathBuf,
    // None while the text is still being copied on the UI thread.
    worker: Option<JoinHandle<io::Result<SaveStamp>>>,
}

impl App {
    /// Starts saving the active document to `path`: its text is copied a
    /// slice at a time on SAVE_COPY_TIMER, then written on a worker.
    pub(super) fn start_background_save(&mut self, hwnd: Win, path: &Path) {
        debug_assert!(self.background_save.is_none());
        self.doc_mut().start_save_copy(path);
        self.background_save_serial += 1;
        self.background_save = Some(BackgroundSave {
            id: self.background_save_serial,
            doc_id: self.doc().id(),
            revision: self.doc().revision(),
            path: path.to_owned(),
            worker: None,
        });
        unsafe { SetTimer(hwnd.0, SAVE_COPY_TIMER, USER_TIMER_MINIMUM, None) };
        self.status = format!(
            "Saving {}...",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.update_title(hwnd);
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    // The tab holding the document being saved.
    fn background_save_tab(&self, doc_id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.document.id() == doc_id)
    }

    /// SAVE_COPY_TIMER: copies the next slice, and once it's all copied
    /// starts the worker that writes it.
    pub(super) fn save_copy_timer(&mut self, hwnd: Win) {
        let copying = self
            .background_save
            .as_ref()
            .filter(|save| save.worker.is_none())
            .map(|save| (save.doc_id, save.id));
        let Some((doc_id, id)) = copying else {
            unsafe { KillTimer(hwnd.0, SAVE_COPY_TIMER) };
            return;
        };
        let Some(index) = self.background_save_tab(doc_id) else {
            // Its document is gone, and with it the copy: nothing to write.
            unsafe { KillTimer(hwnd.0, SAVE_COPY_TIMER) };
            self.background_save = None;
            return;
        };
        let document = &mut self.tabs[index].document;
        if !document.continue_save_copy(SAVE_COPY_LINES) {
            return;
        }
        unsafe { KillTimer(hwnd.0, SAVE_COPY_TIMER) };
        let Some(snapshot) = document.take_save_copy() else {
            self.background_save = None;
            return;
        };
        let tx = self.worker_tx.clone();
        let worker = std::thread::Builder::new()
            .name("save".into())
            .spawn(move || {
                let result = snapshot.write();
                drop(snapshot);
                tx.send(WorkerMessage::Saved(id));
                result
            });
        match worker {
            Ok(worker) => {
                if let Some(save) = &mut self.background_save {
                    save.worker = Some(worker);
                }
            }
            Err(error) => {
                self.background_save = None;
                self.error(hwnd, &error);
            }
        }
    }

    /// Ctrl+S again on document `doc_id` while its text is still being
    /// copied. True when nothing was typed since, so that save carries on and
    /// there's nothing more to do. Otherwise it's dropped, since nothing is
    /// written yet and this save writes the newer text.
    pub(super) fn repeat_background_save(&mut self, hwnd: Win, doc_id: u64) -> bool {
        let Some(save) = self
            .background_save
            .as_ref()
            .filter(|save| save.doc_id == doc_id && save.worker.is_none())
        else {
            return false;
        };
        if save.revision == self.doc().revision() && self.doc().id() == doc_id {
            return true;
        }
        unsafe { KillTimer(hwnd.0, SAVE_COPY_TIMER) };
        self.background_save = None;
        if let Some(index) = self.background_save_tab(doc_id) {
            self.tabs[index].document.cancel_save_copy();
        }
        false
    }

    /// The worker said save `id` is done.
    pub(super) fn background_save_done(&mut self, hwnd: Win, id: u64) {
        if self
            .background_save
            .as_ref()
            .is_some_and(|save| save.id == id)
        {
            self.finish_background_save(hwnd);
        }
    }

    /// True while document `doc_id` is being saved in the background.
    pub(super) fn saving_in_background(&self, doc_id: u64) -> bool {
        self.background_save
            .as_ref()
            .is_some_and(|save| save.doc_id == doc_id)
    }

    /// Waits for the background save, if one is running, and applies its
    /// result as a synchronous save would: the document marked saved and the
    /// after-save steps, or the error shown and the document left unsaved.
    /// Returns the saved document's id when it succeeded.
    pub(super) fn finish_background_save(&mut self, hwnd: Win) -> Option<u64> {
        let save = self.background_save.take()?;
        let result = match save.worker {
            Some(worker) => worker.join().unwrap_or_else(|_| {
                Err(io::Error::other(
                    "The save stopped unexpectedly; the file was not changed",
                ))
            }),
            // Still copying: the rest is copied and written here.
            None => {
                unsafe { KillTimer(hwnd.0, SAVE_COPY_TIMER) };
                let index = self.background_save_tab(save.doc_id)?;
                let snapshot = self.tabs[index].document.take_save_copy()?;
                snapshot.write()
            }
        };
        let index = self.tabs.iter().position(|tab| {
            tab.document.id() == save.doc_id
                && tab
                    .document
                    .path
                    .as_deref()
                    .is_some_and(|path| path == save.path)
        });
        match (result, index) {
            (Ok(stamp), Some(index)) => {
                self.tabs[index]
                    .document
                    .finish_save(&save.path, stamp, save.revision);
                self.after_save(hwnd, index, Some(&save.path), &save.path);
                self.update_title(hwnd);
                unsafe { InvalidateRect(hwnd.0, null(), 0) };
                Some(save.doc_id)
            }
            // Written, but its tab was closed or now holds another file:
            // there is nothing to mark saved.
            (Ok(_), None) => {
                self.status = format!(
                    "Saved {}",
                    save.path.file_name().unwrap_or_default().to_string_lossy()
                );
                unsafe { InvalidateRect(hwnd.0, null(), 0) };
                None
            }
            (Err(error), _) => {
                self.error(hwnd, &error);
                None
            }
        }
    }
}
