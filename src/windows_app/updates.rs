// Help → Check for Updates (and "Help: Check for Updates" in the Command
// Palette). One request to GitHub on a worker, only when chosen; the answer
// is a dialog that says what's new and how this copy is updated (installer,
// portable exe or Scoop). Nothing is downloaded or replaced here: that waits
// for signed releases.

use super::dialog::{self, DLG_OK, DialogButton, DialogIcon};
use super::*;
use lightline::updates::{self, InstallKind, Release};

/// The command's id in `QUICK_COMMANDS`.
pub(super) const CHECK_FOR_UPDATES: u8 = 79;

const OPEN_PAGE: DialogButton = DialogButton {
    label: "Open Release Page",
    id: DLG_OK,
    is_default: true,
    is_cancel: false,
};
const WHATS_NEW: DialogButton = DialogButton {
    label: "What's New",
    id: DLG_OK,
    is_default: false,
    is_cancel: false,
};
const LATER: DialogButton = DialogButton {
    label: "Later",
    id: dialog::DLG_CANCEL,
    is_default: false,
    is_cancel: true,
};
const OK: DialogButton = DialogButton {
    label: "OK",
    id: dialog::DLG_CANCEL,
    is_default: true,
    is_cancel: true,
};

/// The version this build reports, when it's a release build. A local build
/// has no release to compare with; a debug build pointed at a test server
/// (`LIGHTLINE_UPDATE_URL`) uses Cargo.toml's version instead.
fn release_version() -> Option<&'static str> {
    if let Some(version) = option_env!("LIGHTLINE_VERSION") {
        return Some(version);
    }
    if cfg!(debug_assertions) && std::env::var_os("LIGHTLINE_UPDATE_URL").is_some() {
        return Some(env!("CARGO_PKG_VERSION"));
    }
    None
}

impl App {
    pub(super) fn check_for_updates(&mut self, hwnd: HWND) {
        if release_version().is_none() {
            self.status = format!(
                "This is a development build ({}), so there's no release to compare it with",
                super::menu_bar::VERSION
            );
            self.refresh(hwnd);
            return;
        }
        if self.update_check_pending {
            self.status = "Already checking for updates...".into();
            self.refresh(hwnd);
            return;
        }
        self.update_check_pending = true;
        self.status = "Checking for updates...".into();
        self.refresh(hwnd);
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            tx.send(WorkerMessage::UpdateChecked(updates::latest_release()));
        });
    }

    pub(super) fn update_checked(&mut self, hwnd: HWND, result: Result<Release, String>) {
        self.update_check_pending = false;
        let current = release_version().unwrap_or(super::menu_bar::VERSION);
        let release = match result {
            Ok(release) => release,
            Err(reason) => {
                self.status = "Couldn't check for updates".into();
                self.refresh(hwnd);
                dialog::show_dialog(
                    hwnd,
                    "Check for Updates",
                    &format!("Couldn't check for updates: {reason}."),
                    DialogIcon::Error,
                    &[OK],
                );
                return;
            }
        };
        if !updates::is_newer(&release.version, current) {
            self.status = format!("LightLine {current} is the latest version");
            self.refresh(hwnd);
            dialog::show_dialog(
                hwnd,
                "Check for Updates",
                &format!("You have the latest version, LightLine {current}."),
                DialogIcon::Info,
                &[OK],
            );
            return;
        }
        self.status = format!("LightLine {} is available", release.version);
        self.refresh(hwnd);
        let exe = std::env::current_exe().unwrap_or_default();
        let kind = updates::install_kind(&exe);
        let headline = format!(
            "LightLine {} is available. You have {current}.",
            release.version
        );
        let (how, buttons): (String, &[DialogButton]) = match kind {
            InstallKind::Installer => (
                format!(
                    "Download {} from the release page and run it. It updates this \
                     copy and keeps your settings.",
                    setup_name()
                ),
                &[OPEN_PAGE, LATER],
            ),
            InstallKind::Portable => (
                format!(
                    "Download {} from the release page and replace this copy:\n{}",
                    exe_name(),
                    exe.display()
                ),
                &[OPEN_PAGE, LATER],
            ),
            InstallKind::Scoop => (
                "Scoop manages this copy. To update it, run:\n\nscoop update lightline".to_string(),
                &[WHATS_NEW, OK],
            ),
        };
        let choice = dialog::show_dialog(
            hwnd,
            "Update Available",
            &format!("{headline}\n\n{how}"),
            DialogIcon::Info,
            buttons,
        );
        if choice == DLG_OK {
            super::ai_provider::open_in_browser(hwnd, &release.page);
            self.status = format!("Opened LightLine {}'s release page", release.version);
            self.refresh(hwnd);
        }
    }
}

// The files a release offers for this build's architecture.
fn setup_name() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "lightline-setup-arm64.exe"
    } else {
        "lightline-setup.exe"
    }
}

fn exe_name() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "lightline-arm64.exe"
    } else {
        "lightline.exe"
    }
}
