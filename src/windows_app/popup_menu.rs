//! The system's own popup menus: the Explorer's right-click menu, the color
//! theme list and the .editorconfig rules. (The menu bar, the editor's
//! right-click menu and the ⋯ menu are drawn by LightLine itself.)
//!
//! The caller lists the items as data and gets the chosen id back. Only
//! `Win::popup_menu` knows how the system shows them.

use super::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
};

/// One row of a popup menu.
pub(super) enum MenuItem {
    /// Chosen by `id`, which is never 0.
    Command {
        id: usize,
        label: String,
        checked: bool,
    },
    /// Grayed text that can't be chosen.
    Note(String),
    Separator,
}

impl MenuItem {
    pub(super) fn command(id: usize, label: impl Into<String>) -> Self {
        Self::checked(id, label, false)
    }

    pub(super) fn checked(id: usize, label: impl Into<String>, checked: bool) -> Self {
        Self::Command {
            id,
            label: label.into(),
            checked,
        }
    }
}

/// How a popup menu opens from its point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuPlace {
    /// Down from the point.
    Below,
    /// Up from the point, for the status bar.
    Above,
    /// A right-click menu: down from the pointer, and the right button
    /// chooses too.
    Context,
}

impl Win {
    /// Shows a popup menu at `x`, `y` in the window and waits for a choice:
    /// the item's id, or None when it was closed without one.
    pub(super) fn popup_menu(
        self,
        items: &[MenuItem],
        x: i32,
        y: i32,
        place: MenuPlace,
    ) -> Option<usize> {
        let flags = TPM_RETURNCMD
            | TPM_LEFTALIGN
            | match place {
                MenuPlace::Below => 0,
                MenuPlace::Above => TPM_BOTTOMALIGN,
                MenuPlace::Context => TPM_RIGHTBUTTON,
            };
        let chosen = unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            for item in items {
                match item {
                    MenuItem::Command { id, label, checked } => {
                        let check = if *checked { MF_CHECKED } else { 0 };
                        AppendMenuW(menu, MF_STRING | check, *id, wide(label).as_ptr());
                    }
                    MenuItem::Note(label) => {
                        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(label).as_ptr());
                    }
                    MenuItem::Separator => {
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    }
                }
            }
            let mut point = Point { x, y };
            ClientToScreen(self.0, point.win32_mut());
            let chosen = TrackPopupMenu(menu, flags, point.x, point.y, 0, self.0, null());
            DestroyMenu(menu);
            chosen as usize
        };
        (chosen != 0).then_some(chosen)
    }
}
