//! Dialogs that don't block: asked now, answered later as an event.
//!
//! `dialog::show_dialog` runs its own message loop until it's answered, which
//! winit and macOS don't allow. `App::ask` shows the same dialog and returns
//! at once. The answer comes back as DIALOG_ANSWER_MESSAGE, and `answered`
//! does what the asking code would have done after the dialog: the `Then`.
//!
//! While a dialog is up, the window handles nothing but its paint and the
//! answer (window.rs), as it did while `show_dialog` held `App`: input is
//! off anyway (the window is disabled), and work that arrives waits in its
//! queue until the dialog closes. Dialogs asked meanwhile wait their turn.

use super::*;
use dialog::{DialogButton, DialogIcon};

/// One dialog to show, and what its answer does.
pub(super) struct Ask {
    pub(super) title: String,
    pub(super) message: String,
    pub(super) icon: DialogIcon,
    pub(super) buttons: &'static [DialogButton],
    pub(super) then: Then,
}

/// What happens once a dialog is answered. Each is what the code that
/// asked used to do after `show_dialog` returned.
pub(super) enum Then {
    /// A notice: nothing more.
    Nothing,
    /// A notice after which the window is refreshed (`App::error`).
    Refresh,
}

impl App {
    /// Shows `ask` now, or after the dialogs already waiting.
    pub(super) fn ask(&mut self, hwnd: Win, ask: Ask) {
        self.asks.push_back(ask);
        if self.asking.is_none() {
            self.ask_next(hwnd);
        }
    }

    /// Whether a dialog is up; the window then waits for its answer.
    pub(super) fn awaiting_answer(&self) -> bool {
        self.asking.is_some()
    }

    fn ask_next(&mut self, hwnd: Win) {
        while let Some(ask) = self.asks.pop_front() {
            if dialog::open_dialog(hwnd, &ask.title, &ask.message, ask.icon, ask.buttons) {
                self.asking = Some(ask.then);
                return;
            }
            // No window could be made: answered as if closed, as before.
            let answer = dialog::fallback(ask.buttons);
            self.then(hwnd, ask.then, answer);
        }
    }

    /// The dialog that was up has been answered with button id `answer`.
    pub(super) fn answered(&mut self, hwnd: Win, answer: isize) {
        if let Some(then) = self.asking.take() {
            self.then(hwnd, then, answer);
        }
        if self.asking.is_none() {
            self.ask_next(hwnd);
        }
    }

    fn then(&mut self, hwnd: Win, then: Then, _answer: isize) {
        match then {
            Then::Nothing => {}
            Then::Refresh => self.refresh(hwnd),
        }
    }
}
