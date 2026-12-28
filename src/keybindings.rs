//! The user's keyboard shortcuts: `%APPDATA%\LightLine\keybindings.json`.
//!
//! A JSON array, as in VS Code (comments and trailing commas allowed):
//!
//! ```json
//! [
//!   { "key": "ctrl+alt+r", "command": "Run: Run File" },
//!   { "key": "ctrl+shift+r", "command": "-" }
//! ]
//! ```
//!
//! `command` names a Command Palette command or a menu item ("Menu: Item");
//! the UI resolves the names. A command starting with `-` turns the key off.
//! A key is one chord (Ctrl, Shift and Alt with a key, or an F-key alone),
//! or two separated by a space, as in VS Code: `"ctrl+k ctrl+s"` is Ctrl+K,
//! then Ctrl+S. A first key that would type text (a letter with only Shift)
//! is refused, so a binding can never take over typing; the second key of
//! two can be plain (`"ctrl+k z"`).
//!
//! On macOS Ctrl means Command and Alt means Option, in this file too; `cmd`
//! and `option` are other names for them there. `shown_keys` writes shortcuts
//! as macOS does. All of LightLine's own are written the Windows way in the code.
//!
//! Keys are Windows virtual-key numbers, but nothing here calls Windows.

use std::borrow::Cow;
use std::path::PathBuf;

/// One key with its modifiers, as `App::key` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: u32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// One entry of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub chord: Chord,
    /// The second key of a two-step shortcut.
    pub then: Option<Chord>,
    /// The command's name; None turns the key off.
    pub command: Option<String>,
}

/// What a new keybindings.json holds.
pub const TEMPLATE: &str = r#"// LightLine keyboard shortcuts. Save this file to apply it.
//
// Each entry binds a key to a command: a Command Palette name, or a menu
// item written as "Menu: Item" (for example "File: Save").
// A command that starts with "-" turns the key off.
// Keys: ctrl, shift and alt with a letter, digit, F-key, arrow, or one of
// home end pageup pagedown insert delete backspace tab enter escape space
// ` - = [ ] \ ; ' , . /
// Two keys separated by a space are pressed one after the other.
[
  // { "key": "ctrl+alt+r", "command": "Run: Run File" },
  // { "key": "ctrl+k ctrl+s", "command": "Open Keyboard Shortcuts (JSON)" },
  // { "key": "ctrl+shift+r", "command": "-" }
]
"#;

/// The line of `TEMPLATE` that names the modifiers, and what it says on macOS.
const MODIFIERS: (&str, &str) = (
    "// Keys: ctrl, shift and alt with",
    "// Option types characters, so press \"option\" with a letter, a digit or a sign
// as Control+Option.
// cmd+q, cmd+h, cmd+m, cmd+, and cmd+` go to the menu bar or macOS, never here.
// Keys: cmd, shift and option with",
);

/// What a new keybindings.json holds on this system.
pub fn template() -> String {
    if cfg!(target_os = "macos") {
        TEMPLATE
            .replace(MODIFIERS.0, MODIFIERS.1)
            .replace("\"ctrl+alt+", "\"cmd+option+")
            .replace("ctrl+", "cmd+")
    } else {
        TEMPLATE.to_owned()
    }
}

pub fn path() -> Option<PathBuf> {
    crate::settings::Settings::settings_dir().map(|dir| dir.join("keybindings.json"))
}

/// The bindings in the user's file, and what was skipped and why. A
/// missing file is no bindings; a file that can't be read or isn't a JSON
/// array is an error, and the caller keeps what it had.
pub fn load() -> Result<(Vec<Binding>, Vec<String>), String> {
    let Some(path) = path() else {
        return Ok((Vec::new(), Vec::new()));
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), Vec::new())),
        Err(e) => Err(format!("Could not read keybindings.json: {e}")),
    }
}

/// Reads the file's text: the bindings, and a line for each skipped entry.
pub fn parse(text: &str) -> Result<(Vec<Binding>, Vec<String>), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: serde_json::Value = serde_json::from_str(text)
        .or_else(|_| serde_json::from_str(&crate::extensions::snippets::relaxed_json(text)))
        .map_err(|e| format!("keybindings.json is invalid JSON ({e}); shortcuts not changed"))?;
    let serde_json::Value::Array(entries) = value else {
        return Err("keybindings.json must be a list [ ... ]; shortcuts not changed".into());
    };
    let mut bindings = Vec::new();
    let mut skipped = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let n = index + 1;
        let key = entry.get("key").and_then(|v| v.as_str());
        let command = entry.get("command").and_then(|v| v.as_str());
        let (Some(key), Some(command)) = (key, command) else {
            skipped.push(format!("entry {n} needs \"key\" and \"command\""));
            continue;
        };
        let Some((chord, then)) = parse_keys(key) else {
            skipped.push(format!("entry {n}: \"{key}\" isn't a key LightLine knows"));
            continue;
        };
        if types_text(chord) {
            skipped.push(format!(
                "entry {n}: \"{key}\" types text; add Ctrl or Alt, or use an F-key"
            ));
            continue;
        }
        let command = command.trim();
        let command = if command.starts_with('-') {
            None
        } else if command.is_empty() {
            skipped.push(format!("entry {n} has an empty \"command\""));
            continue;
        } else {
            Some(command.to_owned())
        };
        bindings.push(Binding {
            chord,
            then,
            command,
        });
    }
    Ok((bindings, skipped))
}

// Keys that type or edit text without Ctrl or Alt: never bindable.
fn types_text(chord: Chord) -> bool {
    !chord.ctrl && !chord.alt && !(0x70..=0x87).contains(&chord.key)
}

/// One chord, or two pressed one after the other: "ctrl+k ctrl+s". Spaces
/// around a "+" join ("Shift + Ctrl + R" is one chord); others separate.
pub fn parse_keys(text: &str) -> Option<(Chord, Option<Chord>)> {
    let mut steps: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match steps.last_mut() {
            Some(last) if last.ends_with('+') || word.starts_with('+') => last.push_str(word),
            _ => steps.push(word.to_owned()),
        }
    }
    match steps.as_slice() {
        [one] => Some((parse_chord(one)?, None)),
        [first, second] => Some((parse_chord(first)?, Some(parse_chord(second)?))),
        _ => None,
    }
}

/// "ctrl+shift+r", "f5", "alt+up", "ctrl++" (case and spaces don't matter).
pub fn parse_chord(text: &str) -> Option<Chord> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    // A trailing "+" key ("ctrl++") would split into an empty part.
    let (mods, key) = match text.strip_suffix("++") {
        Some(rest) => (rest, "+"),
        None => match text.rsplit_once('+') {
            Some((mods, key)) => (mods, key),
            None => ("", text.as_str()),
        },
    };
    let mut chord = Chord {
        key: key_code(key)?,
        ctrl: false,
        shift: false,
        alt: false,
    };
    if !mods.is_empty() {
        for part in mods.split('+') {
            let flag = match part {
                "cmd" | "command" if cfg!(target_os = "macos") => &mut chord.ctrl,
                "option" if cfg!(target_os = "macos") => &mut chord.alt,
                "ctrl" | "control" => &mut chord.ctrl,
                "shift" => &mut chord.shift,
                "alt" => &mut chord.alt,
                _ => return None,
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
    }
    Some(chord)
}

fn key_code(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        return Some(match c {
            'a'..='z' => c.to_ascii_uppercase() as u32,
            '0'..='9' => c as u32,
            '`' => 0xC0,
            '-' => 0xBD,
            '=' | '+' => 0xBB,
            '[' => 0xDB,
            ']' => 0xDD,
            '\\' => 0xDC,
            ';' => 0xBA,
            '\'' => 0xDE,
            ',' => 0xBC,
            '.' => 0xBE,
            '/' => 0xBF,
            _ => return None,
        });
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    Some(match name {
        "plus" => 0xBB,
        "minus" => 0xBD,
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "escape" | "esc" => 0x1B,
        "space" => 0x20,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        _ => return None,
    })
}

/// How a shortcut is shown in menus: "Ctrl+Shift+R", "Ctrl+K Ctrl+S".
pub fn keys_label(chord: Chord, then: Option<Chord>) -> String {
    match then {
        Some(then) => format!("{} {}", label(chord), label(then)),
        None => label(chord),
    }
}

/// How a chord is shown in menus: "Ctrl+Shift+R".
pub fn label(chord: Chord) -> String {
    let mut text = String::new();
    for (on, name) in [
        (chord.ctrl, "Ctrl+"),
        (chord.shift, "Shift+"),
        (chord.alt, "Alt+"),
    ] {
        if on {
            text.push_str(name);
        }
    }
    let key = match chord.key {
        k @ (0x41..=0x5A | 0x30..=0x39) => char::from_u32(k).unwrap_or('?').to_string(),
        k @ 0x70..=0x87 => format!("F{}", k - 0x6F),
        0xC0 => "`".into(),
        0xBD => "-".into(),
        0xBB => "=".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        0xDC => "\\".into(),
        0xBA => ";".into(),
        0xDE => "'".into(),
        0xBC => ",".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        _ => "?".into(),
    };
    text + &key
}

/// `text` with the shortcuts in it ("Settings (Ctrl+,)") written as this
/// system writes them. Everything that shows one goes through here. On Windows
/// and Linux that is how they are written already.
pub fn shown_keys<'a>(text: impl Into<Cow<'a, str>>) -> Cow<'a, str> {
    let text = text.into();
    if cfg!(target_os = "macos") {
        mac_text(&text).into()
    } else {
        text
    }
}

/// A shortcut's keycaps ("" between two shortcuts), as this system has them.
/// On macOS its modifiers and its key are one: "\u{21E7}\u{2318}R".
pub fn shown_caps(keys: Vec<Cow<'static, str>>) -> Vec<Cow<'static, str>> {
    if !cfg!(target_os = "macos") {
        return keys;
    }
    let mut caps = Vec::new();
    for shortcut in keys.split(|key| key.is_empty()) {
        if shortcut.is_empty() {
            continue;
        }
        if !caps.is_empty() {
            caps.push(Cow::Borrowed(""));
        }
        caps.push(mac_text(&shortcut.join("+")).into());
    }
    caps
}

/// `text` with "Ctrl+Shift+R" as "\u{21E7}\u{2318}R".
fn mac_text(text: &str) -> String {
    // Option doesn't open the menu bar's menus: it types characters.
    let text = text.replace(" (Alt)", "");
    let mut shown = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(letter) = rest.chars().next() {
        let in_a_word = shown.ends_with(|before: char| before.is_alphanumeric() || before == '+');
        if !in_a_word && let Some((chord, length)) = mac_chord(rest) {
            shown.push_str(&chord);
            rest = &rest[length..];
        } else {
            shown.push(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    shown
}

/// The shortcut `text` begins with, as macOS writes it, and how long it is in
/// `text`. What each is there: src/windows_app/platform/portable/mac_keys.rs.
fn mac_chord(text: &str) -> Option<(String, usize)> {
    let (mut ctrl, mut shift, mut alt) = (false, false, false);
    let mut key = text;
    loop {
        let (held, rest) = if let Some(rest) = key.strip_prefix("Ctrl+") {
            (&mut ctrl, rest)
        } else if let Some(rest) = key.strip_prefix("Shift+") {
            (&mut shift, rest)
        } else if let Some(rest) = key.strip_prefix("Alt+") {
            (&mut alt, rest)
        } else {
            break;
        };
        *held = true;
        key = rest;
    }
    if !(ctrl || shift || alt) {
        return None;
    }
    // A name ("PageUp") or one sign ("`").
    let name = key.len()
        - key
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .len();
    let length = match name {
        0 => key
            .chars()
            .next()
            .filter(|c| !c.is_whitespace())?
            .len_utf8(),
        name => name,
    };
    let end = text.len() - key.len() + length;
    let key = &key[..length];
    let (mut control, mut option, mut command) = (false, alt, ctrl);
    let key = match (ctrl, alt, key) {
        // Command+H hides LightLine.
        (true, false, "H") if !shift => {
            option = true;
            "F"
        }
        (true, false, "Y") if !shift => {
            shift = true;
            "Z"
        }
        // With Command these are the system's.
        (true, false, "`" | "Tab" | "Space") => {
            (control, command) = (true, false);
            key
        }
        // By words.
        (true, false, "Left" | "Right" | "Backspace" | "Delete") => {
            (option, command) = (true, false);
            key
        }
        (true, false, "Home") => "Up",
        (true, false, "End") => "Down",
        (false, true, "F4") => {
            (option, command) = (false, true);
            "Q"
        }
        // Option alone types a character with these.
        (false, true, key) if key.len() == 1 => {
            control = true;
            key
        }
        _ => key,
    };
    Some((mac_signs(control, option, shift, command, key), end))
}

/// A chord in macOS' signs and order; `key` is named as in `label`.
fn mac_signs(control: bool, option: bool, shift: bool, command: bool, key: &str) -> String {
    let mut chord = String::new();
    for (held, sign) in [
        (control, '\u{2303}'),
        (option, '\u{2325}'),
        (shift, '\u{21E7}'),
        (command, '\u{2318}'),
    ] {
        if held {
            chord.push(sign);
        }
    }
    chord.push_str(match key {
        "Left" => "\u{2190}",
        "Up" => "\u{2191}",
        "Right" => "\u{2192}",
        "Down" => "\u{2193}",
        "Enter" => "\u{21A9}",
        "Tab" => "\u{21E5}",
        "Backspace" => "\u{232B}",
        key => key,
    });
    chord
}

/// A shortcut from the user's file, as this system writes it: the keys it
/// names, where `shown_keys` says which ones do on macOS what LightLine's own
/// Ctrl+Left does elsewhere.
pub fn shown_chord(chord: Chord, then: Option<Chord>) -> String {
    if !cfg!(target_os = "macos") {
        return keys_label(chord, then);
    }
    match then {
        Some(then) => format!("{} {}", mac_label(chord), mac_label(then)),
        None => mac_label(chord),
    }
}

fn mac_label(chord: Chord) -> String {
    let key = label(Chord {
        ctrl: false,
        shift: false,
        alt: false,
        ..chord
    });
    // With Command these are the system's, and Option alone types.
    let control_for_command = chord.ctrl && !chord.alt && matches!(&*key, "`" | "Tab" | "Space");
    let control_too = chord.alt && !chord.ctrl && (key.len() == 1 || key == "Space");
    mac_signs(
        control_for_command || control_too,
        chord.alt,
        chord.shift,
        chord.ctrl && !control_for_command,
        &key,
    )
}

/// The keys that do on this system what LightLine's own shortcut `chord` does
/// on Windows, where they differ by more than Command for Ctrl.
pub fn pressed_for(chord: Chord) -> Chord {
    if cfg!(target_os = "macos") {
        mac_pressed_for(chord)
    } else {
        chord
    }
}

fn mac_pressed_for(chord: Chord) -> Chord {
    match (chord.key, chord.ctrl, chord.shift, chord.alt) {
        // Replace is Option+Command+F.
        (0x48, true, false, false) => Chord {
            key: 0x46,
            alt: true,
            ..chord
        },
        // Redo is shown as Shift+Command+Z.
        (0x59, true, false, false) => Chord {
            key: 0x5A,
            shift: true,
            ..chord
        },
        _ => chord,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_read_as_macos_writes_them() {
        for (text, wanted) in [
            ("Ctrl+S", "⌘S"),
            ("Ctrl+Shift+R", "⇧⌘R"),
            ("Ctrl+Alt+Up", "⌥⌘↑"),
            ("Shift+Alt+F", "⌃⌥⇧F"),
            ("Alt+Z", "⌃⌥Z"),
            ("Alt+Enter: all", "⌥↩: all"),
            ("Ctrl+H", "⌥⌘F"),
            (
                "Ctrl+Shift+H brings this page back.",
                "⇧⌘H brings this page back.",
            ),
            ("Ctrl+Y", "⇧⌘Z"),
            ("Ctrl+`", "⌃`"),
            ("New Terminal (Ctrl+Shift+`)", "New Terminal (⌃⇧`)"),
            ("Ctrl+Home", "⌘↑"),
            ("Alt+F4", "⌘Q"),
            ("Ctrl++", "⌘+"),
            ("Ctrl+-", "⌘-"),
            ("Settings (Ctrl+,)", "Settings (⌘,)"),
            ("Go to Line (Ctrl+G, :)", "Go to Line (⌘G, :)"),
            ("Quick Fix (Ctrl+.)", "Quick Fix (⌘.)"),
            (
                "Move Editor Left (Ctrl+Shift+PageUp)",
                "Move Editor Left (⇧⌘PageUp)",
            ),
            ("Use Run or Ctrl+Shift+R.", "Use Run or ⇧⌘R."),
            (
                "Ctrl+Z undoes it, Ctrl+S saves it",
                "⌘Z undoes it, ⌘S saves it",
            ),
            ("Ctrl+K Ctrl+S", "⌘K ⌘S"),
            ("Shift+F12", "⇧F12"),
            ("Menu (Alt)", "Menu"),
            ("F5", "F5"),
            ("Shift the Ctrl key", "Shift the Ctrl key"),
            ("é Ctrl+", "é Ctrl+"),
        ] {
            assert_eq!(mac_text(text), wanted, "{text}");
        }
    }

    #[test]
    fn the_users_own_shortcuts_are_the_keys_they_name() {
        let written = |keys: &str| mac_label(parse_chord(keys).unwrap());
        for (keys, wanted) in [
            ("ctrl+left", "⌘←"),
            ("ctrl+home", "⌘Home"),
            ("alt+left", "⌥←"),
            ("ctrl+alt+f", "⌥⌘F"),
            ("alt+shift+z", "⌃⌥⇧Z"),
            ("ctrl+shift+backspace", "⇧⌘⌫"),
            ("ctrl+`", "⌃`"),
            ("f6", "F6"),
        ] {
            assert_eq!(written(keys), wanted, "{keys}");
            // Shown a second time, it stays.
            assert_eq!(mac_text(wanted), wanted);
        }
        let pressed = |keys: &str| mac_label(mac_pressed_for(parse_chord(keys).unwrap()));
        assert_eq!(pressed("ctrl+h"), mac_text("Ctrl+H"));
        assert_eq!(pressed("ctrl+y"), mac_text("Ctrl+Y"));
        assert_eq!(pressed("ctrl+shift+h"), mac_text("Ctrl+Shift+H"));
    }

    #[test]
    fn shortcuts_stay_as_they_are_elsewhere() {
        if !cfg!(target_os = "macos") {
            assert!(matches!(shown_keys("Ctrl+S"), Cow::Borrowed("Ctrl+S")));
            let keys = vec![Cow::Borrowed("Ctrl"), Cow::Borrowed("G")];
            assert_eq!(shown_caps(keys.clone()), keys);
            assert_eq!(template(), TEMPLATE);
        }
        assert!(TEMPLATE.contains(MODIFIERS.0));
        let (_, skipped) = parse(&template()).unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    fn chord(key: u32, ctrl: bool, shift: bool, alt: bool) -> Chord {
        Chord {
            key,
            ctrl,
            shift,
            alt,
        }
    }

    #[test]
    fn chords_are_read_in_any_case_and_order() {
        assert_eq!(
            parse_chord("ctrl+shift+r"),
            Some(chord(0x52, true, true, false))
        );
        assert_eq!(
            parse_chord("Shift + Ctrl + R"),
            Some(chord(0x52, true, true, false))
        );
        assert_eq!(parse_chord("f5"), Some(chord(0x74, false, false, false)));
        assert_eq!(parse_chord("alt+up"), Some(chord(0x26, false, false, true)));
        assert_eq!(parse_chord("ctrl++"), Some(chord(0xBB, true, false, false)));
        assert_eq!(parse_chord("ctrl+`"), Some(chord(0xC0, true, false, false)));
        assert_eq!(
            parse_chord("ctrl+f24"),
            Some(chord(0x87, true, false, false))
        );
    }

    #[test]
    fn unknown_keys_and_repeated_modifiers_are_refused() {
        for bad in [
            "ctrl+",
            "ctrl+foo",
            "win+r",
            "ctrl+ctrl+r",
            "f25",
            "f0",
            "",
            "ctrl+k ctrl+s",
        ] {
            assert_eq!(parse_chord(bad), None, "{bad}");
        }
    }

    #[test]
    fn two_step_keys_are_two_chords_with_a_space() {
        let ctrl_k = chord(0x4B, true, false, false);
        assert_eq!(
            parse_keys("ctrl+k ctrl+s"),
            Some((ctrl_k, Some(chord(0x53, true, false, false))))
        );
        assert_eq!(
            parse_keys("  Ctrl + K   z "),
            Some((ctrl_k, Some(chord(0x5A, false, false, false))))
        );
        assert_eq!(
            parse_keys("shift + ctrl + r"),
            Some((chord(0x52, true, true, false), None))
        );
        assert_eq!(
            parse_keys("ctrl + +"),
            Some((chord(0xBB, true, false, false), None))
        );
        for bad in ["ctrl+k ctrl+s ctrl+d", "ctrl+k nope", "", "   "] {
            assert_eq!(parse_keys(bad), None, "{bad}");
        }
        let (first, then) = parse_keys("ctrl+k ctrl+shift+f5").unwrap();
        assert_eq!(keys_label(first, then), "Ctrl+K Ctrl+Shift+F5");
        assert_eq!(parse_keys(&keys_label(first, then)), Some((first, then)));
    }

    #[test]
    fn a_two_step_key_may_end_in_a_plain_key_but_not_start_with_one() {
        let (bindings, skipped) = parse(
            r#"[
              { "key": "ctrl+k z", "command": "View: Toggle Word Wrap" },
              { "key": "z ctrl+k", "command": "File: Save" }
            ]"#,
        )
        .unwrap();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].then, Some(chord(0x5A, false, false, false)));
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].contains("types text"), "{skipped:?}");
    }

    #[test]
    fn labels_read_like_the_menus() {
        assert_eq!(label(chord(0x52, true, true, false)), "Ctrl+Shift+R");
        assert_eq!(label(chord(0x74, false, true, false)), "Shift+F5");
        assert_eq!(label(chord(0xDC, true, false, false)), "Ctrl+\\");
        for text in ["ctrl+alt+down", "shift+f12", "ctrl+/", "alt+pageup"] {
            let parsed = parse_chord(text).unwrap();
            assert_eq!(parse_chord(&label(parsed)), Some(parsed), "{text}");
        }
    }

    #[test]
    fn the_file_allows_comments_and_skips_bad_entries_with_reasons() {
        let text = r#"// mine
        [
          { "key": "ctrl+alt+r", "command": "Run: Run File" },
          { "key": "ctrl+shift+r", "command": "-Run: Run File" },
          { "key": "shift+a", "command": "File: Save" },
          { "key": "ctrl+nope", "command": "File: Save" },
          { "key": "f6" },
          { "key": "f7", "command": "  " },
        ]"#;
        let (bindings, skipped) = parse(text).unwrap();
        assert_eq!(
            bindings,
            vec![
                Binding {
                    chord: chord(0x52, true, false, true),
                    then: None,
                    command: Some("Run: Run File".into())
                },
                Binding {
                    chord: chord(0x52, true, true, false),
                    then: None,
                    command: None
                },
            ]
        );
        assert_eq!(skipped.len(), 4, "{skipped:?}");
        assert!(skipped[0].contains("types text"));
        assert!(skipped[1].contains("ctrl+nope"));
        assert!(skipped[2].contains("needs"));
        assert!(skipped[3].contains("empty"));
    }

    #[test]
    fn a_file_that_is_not_a_list_is_an_error() {
        assert!(parse("{}").is_err());
        assert!(parse("[ {").is_err());
        assert_eq!(parse(TEMPLATE).unwrap(), (Vec::new(), Vec::new()));
    }
}
