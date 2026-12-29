// Help → Check for Updates (and "Help: Check for Updates" in the Command
// Palette). One request to GitHub on a worker, only when chosen; the answer
// is a dialog that says what's new and how this copy is updated (installer,
// portable exe or Scoop). A copy installed with the setup wizard can also
// download the new setup, which is checked against SHA256SUMS.txt and then
// opened for the user to confirm. LightLine never replaces its own exe: that
// waits for signed releases.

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
const DOWNLOAD_AND_INSTALL: DialogButton = DialogButton {
    label: "Download and Install",
    id: dialog::DLG_YES,
    is_default: true,
    is_cancel: false,
};
const OPEN_PAGE_ALT: DialogButton = DialogButton {
    label: "Open Release Page",
    id: DLG_OK,
    is_default: false,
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
    pub(super) fn check_for_updates(&mut self, hwnd: Win) {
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

    // Downloads the new setup on a worker. `update_check_pending` stays set
    // meanwhile, so a second command can't start another download.
    fn download_update(&mut self, hwnd: Win, release: Release) {
        self.update_check_pending = true;
        self.status = format!("Downloading LightLine {}...", release.version);
        self.refresh(hwnd);
        let tx = self.worker_tx.clone();
        std::thread::spawn(move || {
            let result = updates::download_setup(&release, setup_name())
                .map(|path| (path, release.version.clone()));
            tx.send(WorkerMessage::UpdateDownloaded(result));
        });
    }

    pub(super) fn update_downloaded(
        &mut self,
        hwnd: Win,
        result: Result<(std::path::PathBuf, String), String>,
    ) {
        self.update_check_pending = false;
        match result {
            Ok((path, version)) => {
                self.status = format!("Opened the LightLine {version} setup");
                self.refresh(hwnd);
                // The setup's own wizard asks before it changes anything.
                hwnd.open_externally(&path.to_string_lossy());
            }
            Err(reason) => {
                self.status = "Couldn't download the update".into();
                self.refresh(hwnd);
                self.ask(
                    hwnd,
                    Ask {
                        title: "Update".into(),
                        message: format!("Couldn't download the update: {reason}."),
                        icon: DialogIcon::Error,
                        buttons: &[OK],
                        then: Then::Nothing,
                    },
                );
            }
        }
    }

    pub(super) fn update_checked(&mut self, hwnd: Win, result: Result<Release, String>) {
        self.update_check_pending = false;
        let current = release_version().unwrap_or(super::menu_bar::VERSION);
        let release = match result {
            Ok(release) => release,
            Err(reason) => {
                self.status = "Couldn't check for updates".into();
                self.refresh(hwnd);
                self.ask(
                    hwnd,
                    Ask {
                        title: "Check for Updates".into(),
                        message: format!("Couldn't check for updates: {reason}."),
                        icon: DialogIcon::Error,
                        buttons: &[OK],
                        then: Then::Nothing,
                    },
                );
                return;
            }
        };
        if !updates::is_newer(&release.version, current) {
            self.status = format!("LightLine {current} is the latest version");
            self.refresh(hwnd);
            self.ask(
                hwnd,
                Ask {
                    title: "Check for Updates".into(),
                    message: format!("You have the latest version, LightLine {current}."),
                    icon: DialogIcon::Info,
                    buttons: &[OK],
                    then: Then::Nothing,
                },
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
        let (how, buttons): (String, &'static [DialogButton]) = match kind {
            InstallKind::Installer => (
                format!(
                    "Download and Install gets {} from the release, checks it against \
                     SHA256SUMS.txt, and opens it. It updates this copy and keeps your \
                     settings.",
                    setup_name()
                ),
                &[DOWNLOAD_AND_INSTALL, OPEN_PAGE_ALT, LATER],
            ),
            InstallKind::Portable => (by_hand(&exe), &[OPEN_PAGE, LATER]),
            InstallKind::Scoop => (
                "Scoop manages this copy. To update it, run:\n\nscoop update lightline".to_string(),
                &[WHATS_NEW, OK],
            ),
        };
        self.ask(
            hwnd,
            Ask {
                title: "Update Available".into(),
                message: format!("{headline}\n\n{how}"),
                icon: DialogIcon::Info,
                buttons,
                then: Then::Update(release),
            },
        );
    }

    /// Update Available's answer.
    pub(super) fn update_answered(&mut self, hwnd: Win, choice: isize, release: Release) {
        if choice == dialog::DLG_YES {
            self.download_update(hwnd, release);
        } else if choice == DLG_OK {
            hwnd.open_externally(&release.page);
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

/// How to update a copy that nothing else manages, with the name of the file
/// to download: the ones `release.yml` puts into a release.
fn by_hand(exe: &std::path::Path) -> String {
    let arm = cfg!(target_arch = "aarch64");
    if cfg!(target_os = "macos") {
        let name = if arm {
            "lightline-macos-arm64.dmg"
        } else {
            "lightline-macos-x64.dmg"
        };
        return format!(
            "Download {name} from the release page and open it. Then quit LightLine and \
             drag the new one to Applications, replacing the old one."
        );
    }
    if let Some(image) = appimage() {
        return format!(
            "Download lightline-linux-x64.AppImage from the release page, make it executable \
             and replace this copy:\n{}",
            image.display()
        );
    }
    if cfg!(target_os = "linux") {
        return format!(
            "Download lightline-linux-x64.tar.gz from the release page and replace this copy \
             with the lightline in it:\n{}",
            exe.display()
        );
    }
    let name = if arm {
        "lightline-arm64.exe"
    } else {
        "lightline.exe"
    };
    format!(
        "Download {name} from the release page and replace this copy:\n{}",
        exe.display()
    )
}
