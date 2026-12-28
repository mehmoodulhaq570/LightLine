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

use crate::windows_app::events::Modifiers;
use crate::windows_app::keys::*;

/// The keys held with another one.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Held {
    pub(super) command: bool,
    pub(super) control: bool,
    pub(super) option: bool,
    pub(super) shift: bool,
}

/// What pressing `key` is to LightLine: a key and what is held with it. None
/// for what isn't LightLine's: characters, which come as text, and the
/// system's shortcuts. `types`: the key makes a character with what is held.
/// `shell`: the terminal has the keyboard.
pub(super) fn press(key: u32, held: Held, types: bool, shell: bool) -> Option<(u32, Modifiers)> {
    let Held {
        command,
        control,
        option,
        shift,
    } = held;
    let as_is = Modifiers {
        ctrl: command,
        shift,
        alt: option,
        control,
        altgr_text: false,
    };
    let ctrl = Modifiers {
        ctrl: true,
        alt: false,
        ..as_is
    };
    let plain = Modifiers {
        ctrl: false,
        alt: false,
        ..as_is
    };
    let code = key as u16;
    match (command, control, option) {
        // A modifier alone does nothing.
        _ if matches!(code, VK_SHIFT | VK_CONTROL | VK_MENU) => None,
        // Control+Command is the system's (full screen, emoji, lock).
        (true, true, _) => None,
        (true, false, false) => match code {
            VK_OEM_3 => None,
            // The shell gets these its own way (`shell_text`).
            _ if shell => Some((key, as_is)),
            VK_LEFT => Some((VK_HOME.into(), plain)),
            VK_RIGHT => Some((VK_END.into(), plain)),
            VK_UP => Some((VK_HOME.into(), ctrl)),
            VK_DOWN => Some((VK_END.into(), ctrl)),
            _ => Some((key, as_is)),
        },
        // Option+Command+F: Replace.
        (true, false, true) if key == 0x46 && !shift => Some((0x48, ctrl)),
        (true, false, true) => Some((key, as_is)),
        (false, true, true) => Some((
            key,
            Modifiers {
                control: false,
                ..as_is
            },
        )),
        (false, true, false) => match code {
            VK_OEM_3 | VK_TAB | VK_SPACE => Some((key, ctrl)),
            _ => shell.then_some((key, as_is)),
        },
        (false, false, true) => match code {
            _ if types => None,
            VK_LEFT | VK_RIGHT | VK_BACK | VK_DELETE if !shell => Some((key, ctrl)),
            _ => Some((key, as_is)),
        },
        (false, false, false) => Some((key, as_is)),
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
        let (key, held) = press(key, held, types, shell)?;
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
