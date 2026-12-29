//! LightLine's shortcuts on macOS. The handlers know them as on Windows
//! (`Ctrl+S`), and here a press becomes what they know:
//!
//! - Command is Ctrl. Control is the shell's: Control+C reaches it.
//! - Option types characters. With a key that types none it is Alt; with one
//!   that does, Control+Option is.
//! - The arrows, Backspace and Delete move and delete as everywhere on macOS:
//!   by words with Option, to the end of the line or file with Command.
//! - Command+` stays the system's, so the terminal has Control+`, and
//!   Control+Tab and Control+Space are what they are elsewhere. Command+H
//!   hides LightLine: Replace is Option+Command+F.
//!
//! `mac_text` in src/keybindings.rs writes shortcuts by the same rules.

use crate::windows_app::app::Caret;
use crate::windows_app::events::Modifiers;
use crate::windows_app::keys::*;
use lightline::document::Pos;

/// The keys held with another one.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Held {
    pub(super) command: bool,
    pub(super) control: bool,
    pub(super) option: bool,
    pub(super) shift: bool,
}

/// `held` as keybindings.json names it: Command is Ctrl and Option Alt. None
/// for what isn't LightLine's: characters, which come as text, and the
/// system's shortcuts. `types`: `key` makes a character with what is held.
pub(super) fn named(key: u32, held: Held, types: bool) -> Option<Modifiers> {
    let named = Modifiers {
        ctrl: held.command,
        shift: held.shift,
        alt: held.option,
        control: held.control,
        altgr_text: false,
    };
    let code = key as u16;
    match (held.command, held.control, held.option) {
        // A modifier alone does nothing.
        _ if matches!(code, VK_SHIFT | VK_CONTROL | VK_MENU) => None,
        // The system's: full screen, the lock, and its emoji picker, whose
        // choice winit doesn't hand on.
        (true, true, _) => None,
        (true, false, false) if code == VK_OEM_3 => None,
        // Option without Control would type.
        (false, true, true) => Some(Modifiers {
            control: false,
            ..named
        }),
        (false, true, false) if matches!(code, VK_OEM_3 | VK_TAB | VK_SPACE) => Some(Modifiers {
            ctrl: true,
            ..named
        }),
        (false, false, true) if types => None,
        _ => Some(named),
    }
}

/// What pressing `key`, with what `named` says is held, does in LightLine: the
/// key and modifiers that do it elsewhere. `shell`: the terminal has the
/// keyboard.
pub(super) fn press(key: u32, held: Modifiers, shell: bool) -> Option<(u32, Modifiers)> {
    let ctrl = Modifiers {
        ctrl: true,
        alt: false,
        ..held
    };
    let plain = Modifiers {
        ctrl: false,
        ..held
    };
    Some(match (held.ctrl, held.control, held.alt) {
        // The shell gets the arrows its own way (`shell_text`).
        (true, false, false) if !shell => match key as u16 {
            VK_LEFT => (VK_HOME.into(), plain),
            VK_RIGHT => (VK_END.into(), plain),
            VK_UP => (VK_HOME.into(), ctrl),
            VK_DOWN => (VK_END.into(), ctrl),
            _ => (key, held),
        },
        // Option+Command+F: Replace.
        (true, false, true) if key == 0x46 && !held.shift => (0x48, ctrl),
        (false, true, _) if !shell => return None,
        (false, false, true) if !shell => match key as u16 {
            VK_LEFT | VK_RIGHT | VK_BACK | VK_DELETE => (key, ctrl),
            _ => (key, held),
        },
        _ => (key, held),
    })
}

/// `caret` with all before it on its line selected, or what is selected now.
pub(super) fn to_line_start(caret: Caret) -> Caret {
    let selected = caret.anchor.filter(|anchor| *anchor != caret.cursor);
    let start = Pos {
        line: caret.cursor.line,
        byte: 0,
    };
    Caret {
        anchor: Some(selected.unwrap_or(start)),
        ..caret
    }
}

/// What a shell is sent for the keys that move and delete by words and to the
/// ends of the line: what bash, zsh and fish do that with, as Terminal does.
pub(in crate::windows_app) fn shell_text(
    key: u32,
    command: bool,
    option: bool,
) -> Option<&'static str> {
    Some(match (command, option, key as u16) {
        (true, false, VK_LEFT) => "\x01",
        (true, false, VK_RIGHT) => "\x05",
        (true, false, VK_BACK) => "\x15",
        (false, true, VK_LEFT) => "\x1bb",
        (false, true, VK_RIGHT) => "\x1bf",
        (false, true, VK_BACK) => "\x1b\x7f",
        (false, true, VK_DELETE) => "\x1bd",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "ctrl shift key" of what `keys` ("cmd shift left") is to LightLine.
    fn pressed(keys: &str, types: bool, shell: bool) -> Option<String> {
        let mut held = Held::default();
        let mut key = 0;
        for name in keys.split(' ') {
            match name {
                "cmd" => held.command = true,
                "control" => held.control = true,
                "option" => held.option = true,
                "shift" => held.shift = true,
                name => key = lightline::keybindings::parse_chord(name).unwrap().key,
            }
        }
        let (key, held) = press(key, named(key, held, types)?, shell)?;
        let mut names = Vec::new();
        for (is, name) in [
            (held.control, "control"),
            (held.ctrl, "ctrl"),
            (held.shift, "shift"),
            (held.alt, "alt"),
        ] {
            if is {
                names.push(name.to_owned());
            }
        }
        let chord = lightline::keybindings::Chord {
            key,
            ctrl: false,
            shift: false,
            alt: false,
        };
        names.push(lightline::keybindings::label(chord).to_lowercase());
        Some(names.join(" "))
    }

    fn check(rows: &[(&str, Option<&str>)], types: bool, shell: bool) {
        for (keys, wanted) in rows {
            assert_eq!(pressed(keys, types, shell).as_deref(), *wanted, "{keys}");
        }
    }

    #[test]
    fn command_is_ctrl_and_the_arrows_move_as_on_a_mac() {
        check(
            &[
                ("cmd s", Some("ctrl s")),
                ("cmd shift p", Some("ctrl shift p")),
                ("cmd w", Some("ctrl w")),
                ("cmd option up", Some("ctrl alt up")),
                ("cmd left", Some("home")),
                ("cmd shift right", Some("shift end")),
                ("cmd up", Some("ctrl home")),
                ("cmd shift down", Some("ctrl shift end")),
                ("option left", Some("ctrl left")),
                ("option shift right", Some("ctrl shift right")),
                ("option backspace", Some("ctrl backspace")),
                ("option up", Some("alt up")),
                ("cmd option f", Some("ctrl h")),
                ("control `", Some("control ctrl `")),
                ("control shift tab", Some("control ctrl shift tab")),
                ("control option z", Some("alt z")),
                ("control option shift f", Some("shift alt f")),
                ("f5", Some("f5")),
                // Not LightLine's.
                ("cmd `", None),
                ("cmd shift `", None),
                ("control cmd f", None),
                ("control a", None),
            ],
            false,
            false,
        );
    }

    #[test]
    fn the_users_file_names_the_keys_that_are_pressed() {
        let command = Held {
            command: true,
            ..Held::default()
        };
        let option = Held {
            option: true,
            ..Held::default()
        };
        let left = named(VK_LEFT.into(), command, false).unwrap();
        assert!(left.ctrl && !left.alt);
        // Moves by words, as Ctrl+Left does, but isn't it.
        let left = named(VK_LEFT.into(), option, false).unwrap();
        assert!(left.alt && !left.ctrl);
        assert_eq!(named(0x5A, option, true), None);
    }

    #[test]
    fn a_line_is_selected_from_its_very_start() {
        let at = |line, byte| Pos { line, byte };
        let caret = |cursor, anchor| Caret { cursor, anchor };
        let selected = |from: Caret| to_line_start(from).anchor;
        assert_eq!(selected(caret(at(3, 2), None)), Some(at(3, 0)));
        assert_eq!(selected(caret(at(3, 9), Some(at(3, 9)))), Some(at(3, 0)));
        assert_eq!(selected(caret(at(3, 9), Some(at(1, 4)))), Some(at(1, 4)));
    }

    #[test]
    fn option_types_characters() {
        check(
            &[
                ("option l", None),
                ("option shift 7", None),
                ("option space", None),
                ("a", Some("a")),
            ],
            true,
            false,
        );
    }

    #[test]
    fn control_reaches_the_shell_and_command_doesnt() {
        check(
            &[
                ("control c", Some("control c")),
                ("control d", Some("control d")),
                ("control left", Some("control left")),
                ("cmd c", Some("ctrl c")),
                ("cmd left", Some("ctrl left")),
                ("option left", Some("alt left")),
                ("control `", Some("control ctrl `")),
            ],
            false,
            true,
        );
        assert_eq!(shell_text(VK_LEFT.into(), true, false), Some("\x01"));
        assert_eq!(shell_text(VK_LEFT.into(), false, true), Some("\x1bb"));
        assert_eq!(shell_text(VK_LEFT.into(), false, false), None);
        assert_eq!(shell_text(VK_LEFT.into(), true, true), None);
    }
}
