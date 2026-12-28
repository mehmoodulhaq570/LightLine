// Auto save (`autoSave` setting): files save without Ctrl+S, either a moment
// after the last edit ("afterDelay") or on leaving a tab or LightLine
// ("onFocusChange").
//
// It never asks anything: untitled files wait for Ctrl+S, and a file that
// changed on disk since it was read stays unsaved with a note in the status
// bar (Ctrl+S then asks which version to keep). A save after a delay writes
// the text as it is, so format-on-save and .editorconfig's whitespace trim
// don't change lines under the caret mid-typing; a focus-change save of the
// tab being left runs them as Ctrl+S does. Each edit costs one SetTimer call,
// only while "afterDelay" is on; nothing repeats, so idle stays at zero
// wakeups.

use super::*;
use lightline::settings::AutoSave;

pub(super) const AUTO_SAVE_TIMER: usize = 31;

/// Command Palette id of "File: Toggle Auto Save".
pub(super) const TOGGLE_AUTO_SAVE: u8 = 75;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AutoSaveReason {
    /// The "afterDelay" timer fired.
    Delay,
    /// Another tab or pane is about to be shown.
    TabSwitch,
    /// Another program was activated.
    WindowSwitch,
}

impl App {
    /// After an edit to the active document: (re)starts the "afterDelay" wait.
    pub(super) fn schedule_auto_save(&self) {
        if self.settings.auto_save == AutoSave::AfterDelay && self.doc().path.is_some() {
            unsafe {
                SetTimer(
                    self.hwnd.0,
                    AUTO_SAVE_TIMER,
                    self.settings.auto_save_delay,
                    None,
                )
            };
        }
    }

    pub(super) fn auto_save_timer(&mut self, hwnd: Win) {
        unsafe { KillTimer(hwnd.0, AUTO_SAVE_TIMER) };
        if self.settings.auto_save == AutoSave::AfterDelay {
            self.auto_save(hwnd, AutoSaveReason::Delay);
        }
    }

    /// The active tab is about to be left (another tab, a new tab, the other
    /// pane) or LightLine lost activation to another program.
    pub(super) fn auto_save_on_focus_change(&mut self, hwnd: Win, reason: AutoSaveReason) {
        if self.settings.auto_save == AutoSave::OnFocusChange && !self.restoring {
            self.auto_save(hwnd, reason);
        }
    }

    /// File > Toggle Auto Save and the palette: "off" <-> the last mode that
    /// was on ("afterDelay" the first time).
    pub(super) fn toggle_auto_save(&mut self, hwnd: Win) {
        self.settings.auto_save = match self.settings.auto_save {
            AutoSave::Off => AutoSave::AfterDelay,
            _ => AutoSave::Off,
        };
        self.auto_save_mode_changed(hwnd);
        self.status = match self.settings.auto_save {
            AutoSave::Off => "Auto save is off".into(),
            _ => format!("Auto save is on: {}", self.auto_save_label().to_lowercase()),
        };
        if let Err(error) = self.settings.save() {
            self.status = error;
        }
        unsafe { InvalidateRect(hwnd.0, null(), 0) };
    }

    /// After `autoSave` changed (toggle, Settings panel, settings.json):
    /// turning "afterDelay" on saves what's unsaved after the delay, as if
    /// it had just been edited; turning it off cancels a pending save.
    pub(super) fn auto_save_mode_changed(&mut self, hwnd: Win) {
        unsafe { KillTimer(hwnd.0, AUTO_SAVE_TIMER) };
        if self.settings.auto_save == AutoSave::AfterDelay
            && self
                .tabs
                .iter()
                .any(|tab| auto_saveable(tab) && tab.document.is_dirty())
        {
            unsafe { SetTimer(hwnd.0, AUTO_SAVE_TIMER, self.settings.auto_save_delay, None) };
        }
    }

    /// The Settings panel's words for the mode.
    pub(super) fn auto_save_label(&self) -> String {
        match self.settings.auto_save {
            AutoSave::Off => "Off".into(),
            AutoSave::AfterDelay => format!("After {}", seconds(self.settings.auto_save_delay)),
            AutoSave::OnFocusChange => "On focus change".into(),
        }
    }

    fn auto_save(&mut self, hwnd: Win, reason: AutoSaveReason) {
        // A large file being written on a worker: try again later rather
        // than wait for it here.
        if self.background_save.is_some() && reason == AutoSaveReason::Delay {
            self.schedule_auto_save();
            return;
        }
        let mut changed_on_disk = Vec::new();
        let mut failed = None;
        let mut saved = false;
        for index in 0..self.tabs.len() {
            let tab = &self.tabs[index];
            if !auto_saveable(tab)
                || !tab.document.is_dirty()
                || self.saving_in_background(tab.document.id())
            {
                continue;
            }
            let name = tab
                .document
                .path
                .as_deref()
                .and_then(Path::file_name)
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if tab.document.changed_on_disk() {
                changed_on_disk.push(name);
                continue;
            }
            match self.auto_save_tab(hwnd, index, reason) {
                Ok(()) => saved = true,
                Err(error) => failed = Some(format!("Auto save couldn't write {name}: {error}")),
            }
        }
        // Repeats of the same note stay quiet (a status counts as shown once),
        // so a file left unsaved isn't announced after every pause.
        let note = failed.or_else(|| {
            (!changed_on_disk.is_empty()).then(|| {
                format!(
                    "Not auto-saved: {} changed on disk. Press Ctrl+S to choose which version to keep",
                    changed_on_disk.join(", ")
                )
            })
        });
        let noted = note.is_some();
        if let Some(note) = note {
            self.status = note;
        }
        if saved || noted {
            self.update_title(hwnd);
            unsafe { InvalidateRect(hwnd.0, null(), 0) };
        }
    }

    fn auto_save_tab(
        &mut self,
        hwnd: Win,
        index: usize,
        reason: AutoSaveReason,
    ) -> Result<(), String> {
        let Some(path) = self.tabs[index].document.path.clone() else {
            return Ok(());
        };
        let active = index == self.active;
        // Ctrl+S's steps before the write, for the tab being left. An
        // external formatter answers after the switch, when its result would
        // be dropped as stale, so a tab switch runs only the built-in ones.
        let mut format_after = false;
        if active && reason != AutoSaveReason::Delay {
            self.apply_editorconfig_on_save(&path);
            format_after = self.format_before_save(&path) && reason == AutoSaveReason::WindowSwitch;
        }
        if active
            && self.doc().byte_len() >= super::background_save::BACKGROUND_SAVE_BYTES
            && self.background_save.is_none()
        {
            self.start_background_save(hwnd, &path);
            return Ok(());
        }
        lightline::local_history::set_auto_saving(true);
        let written = self.tabs[index].document.save(&path);
        lightline::local_history::set_auto_saving(false);
        written.map_err(|error| error.to_string())?;
        // No "Saved X" for each auto save: the tab's unsaved dot going away
        // says it. Other notes after_save writes (settings applied) stay.
        let status = std::mem::take(&mut self.status);
        self.after_save(hwnd, index, Some(&path), &path);
        if self.status.starts_with("Saved ") {
            self.status = status;
        }
        if format_after {
            self.format_with_external_formatter(hwnd, true);
        }
        Ok(())
    }
}

/// `ms` as seconds for the Settings panel: "1 s", "0.5 s".
pub(super) fn seconds(ms: u32) -> String {
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{:.1} s", f64::from(ms) / 1000.0)
    }
}

// A tab auto save may write: a real file whose text has been read, not a
// preview.
fn auto_saveable(tab: &Tab) -> bool {
    tab.document.path.is_some()
        && !tab.unloaded
        && !tab.is_placeholder()
        && !tab.read_only()
        && tab.markdown.is_none()
        && tab.image.is_none()
        && !tab.binary_preview
}
