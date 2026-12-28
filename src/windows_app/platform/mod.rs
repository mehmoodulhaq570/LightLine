//! What differs from one system to the next. Each system's folder has the
//! same names, and this file picks one, so the rest of the UI never asks
//! which system it runs on (docs/port/STEP3.md, rule 2). A name missing on
//! one side doesn't compile there, and one that nothing calls is dead code.

use std::path::PathBuf;

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod this_system;
#[cfg(not(windows))]
#[path = "portable/mod.rs"]
mod this_system;

pub(super) use this_system::*;

/// The mouse pointer's shapes LightLine uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cursor {
    Arrow,
    /// Over text that can be selected or typed in.
    Text,
    /// Over a link.
    Hand,
    /// Over an edge that drags sideways.
    ResizeColumn,
    /// Over an edge that drags up and down.
    ResizeRow,
}

/// What the title bar leaves to the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TitleBar {
    /// Room at its left end for the system's own buttons, in pixels.
    pub(super) left: i32,
    /// Whether LightLine draws the window's buttons, at its right end.
    pub(super) buttons: bool,
}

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

/// A name for a kind of file, and its patterns with `;` between them.
pub(super) type FileFilter = (&'static str, &'static str);

pub(super) const ALL_FILES: FileFilter = ("All files", "*.*");

/// One of the system's file dialogs.
pub(super) enum Pick {
    /// One existing file, with filter number `selected` (from 0) chosen.
    File {
        filters: &'static [FileFilter],
        selected: usize,
    },
    /// One or more existing files.
    Files(&'static [FileFilter]),
    /// Where to save, with `name` filled in. It asks before replacing a file.
    Save {
        filters: &'static [FileFilter],
        name: String,
    },
    /// A folder.
    Folder { title: &'static str },
}

/// A popup menu, at `x`, `y` in the window.
pub(super) struct Popup {
    pub(super) items: Vec<MenuItem>,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) place: MenuPlace,
}

/// What the system shows for LightLine, one at a time (ask.rs).
pub(super) enum Show {
    Pick(Pick),
    Popup(Popup),
}

/// What came of a `Show`.
pub(super) enum Shown {
    /// The files or the folder picked, none when it was cancelled.
    Picked(Vec<PathBuf>),
    /// The id of the item chosen from a menu, if one was.
    Chosen(Option<usize>),
}

/// What a font is for. Each system has its own idea of the first two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::windows_app) enum Face<'a> {
    /// The interface.
    Ui,
    /// The interface's headings and names.
    UiSemibold,
    /// Code and terminals: the family with this name, every character as
    /// wide as the next.
    Code(&'a str),
}

/// A font's own measures, in pixels.
#[derive(Clone, Copy, Debug)]
pub(in crate::windows_app) struct FontMetrics {
    /// From the top of the tallest letter to the bottom of the lowest.
    pub(in crate::windows_app) height: i32,
    /// What the font asks for between lines, on top of that.
    pub(in crate::windows_app) leading: i32,
}
