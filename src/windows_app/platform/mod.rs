//! What differs from one system to the next. Each system's folder has the
//! same names, and this file picks one, so the rest of the UI never asks
//! which system it runs on (docs/port/STEP3.md, rule 2). A name missing on
//! one side doesn't compile there, and one that nothing calls is dead code.

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod system;
#[cfg(not(windows))]
#[path = "portable/mod.rs"]
mod system;

pub(super) use system::*;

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
