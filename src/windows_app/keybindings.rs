//! The user's keyboard shortcuts (`keybindings.json`, read by
//! `lightline::keybindings`) resolved to what LightLine runs.
//!
//! A bound chord runs a Command Palette command, or a menu item's action:
//! its shortcut replayed through `key` (`replayed_modifiers`), as the menu
//! does. Replayed keys skip the table, so a binding can't loop and the
//! default chord a binding replays still works even when it's turned off.
//! The table is empty without the file: one hash lookup per key at most.
//!
//! A two-step shortcut ("ctrl+k ctrl+s") makes its first key wait: the
//! status bar says so, and the next key runs the binding or cancels (Esc, an
//! unbound key, a click, or leaving the window). Nothing is typed meanwhile.

use super::menu_bar::Action;
use super::*;
use lightline::keybindings::{Binding, Chord, pressed_for, shown_chord};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// A shortcut: one chord, or two pressed one after the other.
type Keys = (Chord, Option<Chord>);

/// Command Palette id: Open Keyboard Shortcuts (JSON).
pub(super) const OPEN_KEYBINDINGS: u8 = 80;

#[derive(Default)]
pub(super) struct Keymap {
    // What each shortcut does; None turns it off.
    map: HashMap<Keys, Option<Action>>,
    // The bound shortcuts in file order, for what menus show.
    order: Vec<Keys>,
    // First keys of two-step shortcuts.
    starts: HashSet<Chord>,
}

impl Keymap {
    /// The file's bindings with names resolved; a name that isn't a command
    /// is added to `skipped`. A later entry for the same chord wins. A
    /// one-step key that also starts a two-step one is skipped: the key
    /// waits for its second key instead.
    pub(super) fn resolve(bindings: Vec<Binding>, skipped: &mut Vec<String>) -> Self {
        let mut keymap = Self::default();
        let menu = super::menu_bar::menu_commands();
        for binding in bindings {
            let target = match &binding.command {
                None => None,
                Some(name) => match command_named(name, &menu) {
                    Some(action) => Some(action),
                    None => {
                        skipped.push(format!(
                            "{}: no command named \"{name}\"",
                            shown_chord(binding.chord, binding.then)
                        ));
                        continue;
                    }
                },
            };
            let keys = (binding.chord, binding.then);
            if keymap.map.insert(keys, target).is_none() {
                keymap.order.push(keys);
            }
            if binding.then.is_some() {
                keymap.starts.insert(binding.chord);
            }
        }
        let starts = &keymap.starts;
        let clashes: Vec<Keys> = keymap
            .order
            .iter()
            .filter(|(chord, then)| then.is_none() && starts.contains(chord))
            .copied()
            .collect();
        for keys in clashes {
            let label = shown_chord(keys.0, None);
            skipped.push(format!("{label}: it starts a two-step shortcut"));
            keymap.map.remove(&keys);
            keymap.order.retain(|other| *other != keys);
        }
        keymap
    }

    pub(super) fn get(&self, chord: Chord) -> Option<Option<Action>> {
        self.map.get(&(chord, None)).copied()
    }

    fn get_pair(&self, first: Chord, then: Chord) -> Option<Option<Action>> {
        self.map.get(&(first, Some(then))).copied()
    }

    // Whether the user's file binds or turns off this one-step key, or
    // starts a two-step one with it: then LightLine's own use of it is gone.
    fn takes(&self, chord: Chord) -> bool {
        let chord = pressed_for(chord);
        self.map.contains_key(&(chord, None)) || self.starts.contains(&chord)
    }

    /// The shortcut a menu item shows: the user's key for its action, else
    /// its own unless the user turned that key off or bound it elsewhere.
    pub(super) fn shown(&self, default: &'static str, action: Action) -> Cow<'static, str> {
        if self.map.is_empty() {
            return Cow::Borrowed(default);
        }
        if let Some(chord) = self
            .order
            .iter()
            .rev()
            .find(|keys| self.map.get(keys) == Some(&Some(action)))
        {
            return Cow::Owned(shown_chord(chord.0, chord.1));
        }
        if let Action::Keys {
            key,
            ctrl,
            shift,
            alt,
        } = action
            && self.takes(Chord {
                key,
                ctrl,
                shift,
                alt,
            })
        {
            return Cow::Borrowed("");
        }
        Cow::Borrowed(default)
    }

    /// The keycaps a Command Palette row shows ("" between two shortcuts):
    /// the user's key for the command, or for a menu item replaying one of
    /// its keys; else its own keys less those the user turned off or bound
    /// elsewhere. Keys that aren't chords (Go to Line's ":") always stay.
    pub(super) fn palette_keys(&self, id: u8, default: &[&'static str]) -> Vec<Cow<'static, str>> {
        let borrowed = || default.iter().map(|&key| Cow::Borrowed(key)).collect();
        if self.map.is_empty() {
            return borrowed();
        }
        // The default keys split into shortcuts, each with its chord if it is one.
        let shortcuts: Vec<(&[&'static str], Option<Chord>)> = default
            .split(|key| key.is_empty())
            .map(|keys| (keys, palette_chord(keys)))
            .collect();
        let runs_this = |action: &Action| match *action {
            Action::Command(command) => command == id,
            Action::Keys {
                key,
                ctrl,
                shift,
                alt,
            } => shortcuts.iter().any(|(_, chord)| {
                *chord
                    == Some(Chord {
                        key,
                        ctrl,
                        shift,
                        alt,
                    })
            }),
            _ => false,
        };
        let user = self.order.iter().rev().find(|keys| {
            self.map
                .get(keys)
                .is_some_and(|t| t.as_ref().is_some_and(runs_this))
        });
        // A default chord stays unless the user's key replaces it, or the
        // chord is turned off or bound elsewhere.
        let keeps = |chord: &Option<Chord>| match chord {
            None => true,
            Some(chord) => user.is_none() && !self.takes(*chord),
        };
        if user.is_none() && shortcuts.iter().all(|(_, chord)| keeps(chord)) {
            return borrowed();
        }
        // A two-step key's two chords are keycaps with a gap between.
        let caps = |chord: Chord| {
            shown_chord(chord, None)
                .split('+')
                .map(|key| Cow::Owned(key.to_owned()))
                .collect::<Vec<_>>()
        };
        let mut keys: Vec<Cow<'static, str>> = Vec::new();
        if let Some(&(first, then)) = user {
            keys.extend(caps(first));
            if let Some(then) = then {
                keys.push(Cow::Borrowed(""));
                keys.extend(caps(then));
            }
        }
        for (shortcut, _) in shortcuts.iter().filter(|(_, chord)| keeps(chord)) {
            if !keys.is_empty() {
                keys.push(Cow::Borrowed(""));
            }
            keys.extend(shortcut.iter().map(|&key| Cow::Borrowed(key)));
        }
        keys
    }
}

// A palette shortcut's keycaps as a chord: one with a modifier, or an F key
// alone. A lone ":" is Quick Open's prefix, not a key to press with others.
fn palette_chord(keys: &[&str]) -> Option<Chord> {
    let chord = lightline::keybindings::parse_chord(&keys.join("+"))?;
    let f_key = (0x70..=0x87).contains(&chord.key);
    (chord.ctrl || chord.shift || chord.alt || f_key).then_some(chord)
}

// "Run Active File (Ctrl+Shift+R)" and "Command Palette..." are named
// without the shortcut or dots; case and spaces don't matter.
fn normalized(name: &str) -> String {
    let mut name = name.trim();
    if name.ends_with(')')
        && let Some(open) = name.rfind(" (")
        && name[open..].contains("Ctrl")
    {
        name = &name[..open];
    }
    let name = name.trim().trim_end_matches("...").trim();
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn command_named(name: &str, menu: &[(String, Action)]) -> Option<Action> {
    let wanted = normalized(name);
    let palette = super::panels::QUICK_COMMANDS
        .iter()
        .find(|&&(command, id)| {
            normalized(command) == wanted && super::terminal::command_offered(id)
        })
        .map(|&(_, id)| Action::Command(id));
    palette.or_else(|| {
        menu.iter()
            .find(|(item, _)| normalized(item) == wanted)
            .map(|&(_, action)| action)
    })
}

impl App {
    /// Re-reads keybindings.json: what to say, and whether all of it applied.
    /// A file that can't be used keeps the shortcuts in use.
    pub(super) fn reload_keybindings(&mut self) -> (String, bool) {
        match lightline::keybindings::load() {
            Ok((bindings, mut skipped)) => {
                self.keymap = Keymap::resolve(bindings, &mut skipped);
                match skipped.as_slice() {
                    [] => ("Keyboard shortcuts saved and applied".into(), true),
                    [one] => (format!("keybindings.json: skipped {one}"), false),
                    [first, rest @ ..] => (
                        format!(
                            "keybindings.json: skipped {first} (and {} more)",
                            rest.len()
                        ),
                        false,
                    ),
                }
            }
            Err(error) => (error, false),
        }
    }

    /// At startup: only a file that's there is read, and only a problem
    /// with it is said.
    pub(super) fn load_keybindings_at_start(&mut self) {
        if lightline::keybindings::path().is_some_and(|path| path.exists()) {
            let (said, clean) = self.reload_keybindings();
            if !clean {
                self.status = said;
            }
        }
    }

    /// Runs the user's binding for `key` with the modifiers held, if any.
    /// A key turned off does nothing. The first key of a two-step shortcut
    /// waits for the second; the key after it finishes or cancels.
    pub(super) fn keybinding_key(&mut self, hwnd: Win, key: u32) -> bool {
        if self.replayed_modifiers.is_some() || self.keymap.map.is_empty() {
            return false;
        }
        let held = self.held_chord(key);
        if let Some(first) = self.pending_chord {
            // Shift, Ctrl and Alt on their own are part of the next chord.
            if matches!(key as u16, VK_SHIFT | VK_CONTROL | VK_MENU) {
                return false;
            }
            self.pending_chord = None;
            self.chord_ate_char = true;
            let first_label = shown_chord(first, None);
            match self.keymap.get_pair(first, held) {
                Some(target) => {
                    self.status.clear();
                    self.invalidate_status_bar(hwnd);
                    if let Some(action) = target {
                        self.run_menu_action(hwnd, action, false);
                    }
                }
                None if key == VK_ESCAPE as u32 => {
                    self.status.clear();
                    self.invalidate_status_bar(hwnd);
                }
                None => {
                    let label = shown_chord(held, None);
                    self.status = format!("{first_label} {label} isn't a shortcut");
                    self.invalidate_status_bar(hwnd);
                }
            }
            return true;
        }
        if self.keymap.starts.contains(&held) {
            self.pending_chord = Some(held);
            self.chord_ate_char = true;
            let label = shown_chord(held, None);
            self.status = format!("{label} was pressed. Waiting for the second key...");
            self.invalidate_status_bar(hwnd);
            return true;
        }
        let Some(target) = self.keymap.get(held) else {
            return false;
        };
        if let Some(action) = target {
            self.run_menu_action(hwnd, action, false);
        }
        true
    }

    /// Drops a two-step shortcut's first key (a click, leaving the window).
    pub(super) fn cancel_pending_chord(&mut self, hwnd: Win) {
        if self.pending_chord.take().is_some() {
            self.status.clear();
            self.invalidate_status_bar(hwnd);
        }
    }

    /// Whether the key a two-step shortcut's first key just took must not
    /// also reach the editor as a typed character.
    pub(super) fn take_chord_char(&mut self) -> bool {
        std::mem::take(&mut self.chord_ate_char)
    }

    fn invalidate_status_bar(&self, hwnd: Win) {
        let mut rect = hwnd.client_rect();
        rect.top = rect.bottom - self.scale(STATUS);
        hwnd.invalidate_rect(&rect);
    }

    /// Whether the keys held with `key` are bound, or finish a two-step
    /// shortcut (window.rs routes Alt chords to `key` for them).
    pub(super) fn has_keybinding(&self, key: u32) -> bool {
        if self.keymap.map.is_empty() {
            return false;
        }
        let held = self.held_chord(key);
        self.pending_chord.is_some()
            || self.keymap.map.contains_key(&(held, None))
            || self.keymap.starts.contains(&held)
    }

    /// Whether the held keys do something of the user's own. A key that was
    /// only turned off doesn't: with AltGr its character is still typed.
    pub(super) fn keybinding_does(&self, key: u32) -> bool {
        let held = self.held_chord(key);
        self.pending_chord.is_some()
            || self.keymap.starts.contains(&held)
            || matches!(self.keymap.get(held), Some(Some(_)))
    }

    fn held_chord(&self, key: u32) -> Chord {
        Chord {
            key,
            ctrl: self.modifier_down(VK_CONTROL),
            shift: self.modifier_down(VK_SHIFT),
            alt: self.modifier_down(VK_MENU),
        }
    }

    /// Opens keybindings.json, created with examples the first time.
    pub(super) fn open_keybindings(&mut self, hwnd: Win) {
        let Some(path) = lightline::keybindings::path() else {
            return;
        };
        if !path.exists() {
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, lightline::keybindings::template()));
            if let Err(error) = written {
                self.status = format!("Could not create keybindings.json: {error}");
                hwnd.invalidate();
                return;
            }
        }
        self.open(hwnd, Some(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(key: &str, command: Option<&str>) -> Binding {
        let (chord, then) = lightline::keybindings::parse_keys(key).unwrap();
        Binding {
            chord,
            then,
            command: command.map(str::to_owned),
        }
    }

    fn chord(key: &str) -> Chord {
        lightline::keybindings::parse_chord(key).unwrap()
    }

    // The user's own key as keycaps: one on macOS.
    fn own_caps(key: &str) -> Vec<String> {
        let label = shown_chord(chord(key), None);
        label.split('+').map(str::to_owned).collect()
    }

    #[test]
    fn names_reach_palette_commands_and_menu_items() {
        let mut skipped = Vec::new();
        let keymap = Keymap::resolve(
            vec![
                binding("ctrl+alt+r", Some("run active file")),
                binding("f6", Some("File: Save")),
                binding("ctrl+alt+p", Some("View: Command Palette...")),
                binding("ctrl+shift+r", None),
                binding("ctrl+alt+x", Some("No Such Thing")),
            ],
            &mut skipped,
        );
        assert_eq!(
            keymap.get(chord("ctrl+alt+r")),
            Some(Some(Action::Command(48)))
        );
        assert!(matches!(
            keymap.get(chord("f6")),
            Some(Some(Action::Keys {
                key: 0x53,
                ctrl: true,
                ..
            }))
        ));
        assert!(matches!(
            keymap.get(chord("ctrl+alt+p")),
            Some(Some(Action::Keys { key: 0x50, .. }))
        ));
        assert_eq!(keymap.get(chord("ctrl+shift+r")), Some(None));
        assert_eq!(keymap.get(chord("ctrl+alt+x")), None);
        assert_eq!(skipped.len(), 1);
        assert!(skipped[0].contains("No Such Thing"), "{skipped:?}");
    }

    #[test]
    fn menus_show_the_users_key_and_drop_a_key_turned_off() {
        let mut skipped = Vec::new();
        let keymap = Keymap::resolve(
            vec![
                binding("f6", Some("File: Save")),
                binding("ctrl+shift+r", None),
            ],
            &mut skipped,
        );
        let save = Action::Keys {
            key: 0x53,
            ctrl: true,
            shift: false,
            alt: false,
        };
        let run = Action::Keys {
            key: 0x52,
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert_eq!(keymap.shown("Ctrl+S", save), "F6");
        assert_eq!(keymap.shown("Ctrl+Shift+R", run), "");
        assert_eq!(keymap.shown("Ctrl+F", Action::Command(17)), "Ctrl+F");
        assert_eq!(Keymap::default().shown("Ctrl+S", save), "Ctrl+S");
    }

    #[test]
    fn palette_rows_show_the_users_keys() {
        let keys = |keymap: &Keymap, id: u8, default: &[&'static str]| {
            keymap
                .palette_keys(id, default)
                .iter()
                .map(|key| key.to_string())
                .collect::<Vec<_>>()
        };
        let run = ["Ctrl", "Shift", "R"];
        let go_to_line = ["Ctrl", "G", "", ":"];
        let mut skipped = Vec::new();

        // No file: the name's own keys.
        assert_eq!(keys(&Keymap::default(), 48, &run), run);

        // Bound by palette name, and by a menu item replaying Ctrl+G.
        let keymap = Keymap::resolve(
            vec![
                binding("ctrl+alt+r", Some("Run Active File")),
                binding("f7", Some("Go: Go to Line...")),
            ],
            &mut skipped,
        );
        assert_eq!(keys(&keymap, 48, &run), own_caps("ctrl+alt+r"));
        assert_eq!(keys(&keymap, 62, &go_to_line), ["F7", "", ":"]);

        // Turned off or taken: the key goes, ":" stays.
        let keymap = Keymap::resolve(
            vec![
                binding("ctrl+shift+r", None),
                binding("ctrl+g", Some("File: Save")),
            ],
            &mut skipped,
        );
        assert!(keys(&keymap, 48, &run).is_empty());
        assert_eq!(keys(&keymap, 62, &go_to_line), [":"]);
        assert_eq!(keys(&keymap, 17, &["Ctrl", "F"]), ["Ctrl", "F"]);
    }

    #[test]
    fn two_step_keys_resolve_and_their_first_key_stops_being_one_step() {
        let mut skipped = Vec::new();
        let keymap = Keymap::resolve(
            vec![
                binding("ctrl+k", Some("File: Save")),
                binding("ctrl+k ctrl+s", Some("Open Keyboard Shortcuts (JSON)")),
                binding("ctrl+k z", Some("Run Active File")),
            ],
            &mut skipped,
        );
        assert_eq!(keymap.get(chord("ctrl+k")), None);
        assert!(keymap.starts.contains(&chord("ctrl+k")));
        assert_eq!(
            keymap.get_pair(chord("ctrl+k"), chord("ctrl+s")),
            Some(Some(Action::Command(OPEN_KEYBINDINGS)))
        );
        assert_eq!(
            keymap.get_pair(chord("ctrl+k"), chord("z")),
            Some(Some(Action::Command(48)))
        );
        assert_eq!(keymap.get_pair(chord("ctrl+k"), chord("q")), None);
        assert_eq!(skipped.len(), 1, "{skipped:?}");
        let ctrl_k = shown_chord(chord("ctrl+k"), None);
        assert!(
            skipped[0].starts_with(&format!("{ctrl_k}: it starts")),
            "{skipped:?}"
        );

        // Menus and the palette show both steps.
        let save = Action::Keys {
            key: 0x53,
            ctrl: true,
            shift: false,
            alt: false,
        };
        assert_eq!(
            keymap.shown("", Action::Command(OPEN_KEYBINDINGS)),
            shown_chord(chord("ctrl+k"), Some(chord("ctrl+s")))
        );
        assert_eq!(keymap.shown("Ctrl+S", save), "Ctrl+S");
        let keys = keymap
            .palette_keys(48, &["Ctrl", "Shift", "R"])
            .iter()
            .map(|key| key.to_string())
            .collect::<Vec<_>>();
        let mut wanted = own_caps("ctrl+k");
        wanted.extend(["".to_owned(), "Z".to_owned()]);
        assert_eq!(keys, wanted);

        // A default key that starts a two-step one is no longer shown.
        let keymap = Keymap::resolve(
            vec![binding("ctrl+s ctrl+s", Some("Run Active File"))],
            &mut skipped,
        );
        assert_eq!(keymap.shown("Ctrl+S", save), "");
    }

    #[test]
    fn every_menu_command_name_resolves_to_itself() {
        let menu = super::super::menu_bar::menu_commands();
        assert!(menu.iter().any(|(name, _)| name == "File: Save"));
        for (name, action) in &menu {
            // A palette command of the same name ("View: Problems") wins.
            let in_palette = super::super::panels::QUICK_COMMANDS
                .iter()
                .any(|(command, _)| normalized(command) == normalized(name));
            let found = command_named(name, &menu);
            if in_palette {
                assert!(matches!(found, Some(Action::Command(_))), "{name}");
            } else {
                assert_eq!(found, Some(*action), "{name}");
            }
        }
    }
}
