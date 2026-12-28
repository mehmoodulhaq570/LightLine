//! winit's keys as LightLine's key codes (keys.rs): Windows' numbers.

use crate::windows_app::keys::*;
use winit::event::KeyEvent;
use winit::keyboard::{Key, KeyCode, KeyLocation, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// The code of the key that was pressed, by what it types without Ctrl,
/// Shift or Alt. Where that is no Latin letter (a Cyrillic or Greek layout),
/// by where the key is, as on Windows. None for a key LightLine has no use
/// for.
pub(super) fn code_of(event: &KeyEvent) -> Option<u32> {
    let numpad = event.location == KeyLocation::Numpad;
    // With NumLock on, X11 and Wayland count the number pad's digits as what
    // its keys type with a modifier: without, they are the arrows.
    if numpad && let Some(code) = digit_code(&event.logical_key) {
        return Some(code);
    }
    match event.key_without_modifiers() {
        Key::Named(named) => named_code(named),
        Key::Character(text) => {
            let mut letters = text.chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) => character_code(letter, numpad),
                _ => None,
            }
        }
        _ => None,
    }
    .or_else(|| place_code(event.physical_key))
}

/// The code of a key on the number pad that types a digit or a sign.
fn digit_code(key: &Key) -> Option<u32> {
    let Key::Character(text) = key else {
        return None;
    };
    let mut letters = text.chars();
    let letter = letters.next()?;
    letters
        .next()
        .is_none()
        .then(|| character_code(letter, true))?
}

fn named_code(key: NamedKey) -> Option<u32> {
    let function = |number: u32| u32::from(VK_F1) + number - 1;
    Some(match key {
        NamedKey::Enter => VK_RETURN.into(),
        NamedKey::Tab => VK_TAB.into(),
        NamedKey::Space => VK_SPACE.into(),
        NamedKey::Backspace => VK_BACK.into(),
        NamedKey::Escape => VK_ESCAPE.into(),
        NamedKey::Delete => VK_DELETE.into(),
        NamedKey::Insert => VK_INSERT.into(),
        NamedKey::Home => VK_HOME.into(),
        NamedKey::End => VK_END.into(),
        NamedKey::PageUp => VK_PRIOR.into(),
        NamedKey::PageDown => VK_NEXT.into(),
        NamedKey::ArrowLeft => VK_LEFT.into(),
        NamedKey::ArrowRight => VK_RIGHT.into(),
        NamedKey::ArrowUp => VK_UP.into(),
        NamedKey::ArrowDown => VK_DOWN.into(),
        NamedKey::Control => VK_CONTROL.into(),
        NamedKey::Shift => VK_SHIFT.into(),
        NamedKey::Alt => VK_MENU.into(),
        NamedKey::F1 => function(1),
        NamedKey::F2 => function(2),
        NamedKey::F3 => function(3),
        NamedKey::F4 => function(4),
        NamedKey::F5 => function(5),
        NamedKey::F6 => function(6),
        NamedKey::F7 => function(7),
        NamedKey::F8 => function(8),
        NamedKey::F9 => function(9),
        NamedKey::F10 => function(10),
        NamedKey::F11 => function(11),
        NamedKey::F12 => function(12),
        _ => return None,
    })
}

/// On the number pad the digits and signs are keys of their own.
fn character_code(letter: char, numpad: bool) -> Option<u32> {
    let letter = letter.to_ascii_uppercase();
    if numpad {
        return Some(match letter {
            '0'..='9' => u32::from(VK_NUMPAD0) + (u32::from(letter) - u32::from('0')),
            '*' => 106,
            '+' => VK_ADD.into(),
            '-' => VK_SUBTRACT.into(),
            '.' | ',' => 110,
            '/' => VK_DIVIDE.into(),
            _ => return None,
        });
    }
    Some(match letter {
        'A'..='Z' | '0'..='9' => letter.into(),
        ' ' => VK_SPACE.into(),
        ';' => 186,
        '=' | '+' => VK_OEM_PLUS.into(),
        ',' => VK_OEM_COMMA.into(),
        '-' => VK_OEM_MINUS.into(),
        '.' => VK_OEM_PERIOD.into(),
        '/' => VK_OEM_2.into(),
        '`' => VK_OEM_3.into(),
        '[' => 219,
        '\\' => VK_OEM_5.into(),
        ']' => 221,
        '\'' => 222,
        _ => return None,
    })
}

/// The code of the key in this place on a US keyboard.
fn place_code(key: PhysicalKey) -> Option<u32> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    let letter = match code {
        KeyCode::KeyA => 'A',
        KeyCode::KeyB => 'B',
        KeyCode::KeyC => 'C',
        KeyCode::KeyD => 'D',
        KeyCode::KeyE => 'E',
        KeyCode::KeyF => 'F',
        KeyCode::KeyG => 'G',
        KeyCode::KeyH => 'H',
        KeyCode::KeyI => 'I',
        KeyCode::KeyJ => 'J',
        KeyCode::KeyK => 'K',
        KeyCode::KeyL => 'L',
        KeyCode::KeyM => 'M',
        KeyCode::KeyN => 'N',
        KeyCode::KeyO => 'O',
        KeyCode::KeyP => 'P',
        KeyCode::KeyQ => 'Q',
        KeyCode::KeyR => 'R',
        KeyCode::KeyS => 'S',
        KeyCode::KeyT => 'T',
        KeyCode::KeyU => 'U',
        KeyCode::KeyV => 'V',
        KeyCode::KeyW => 'W',
        KeyCode::KeyX => 'X',
        KeyCode::KeyY => 'Y',
        KeyCode::KeyZ => 'Z',
        KeyCode::Digit0 => '0',
        KeyCode::Digit1 => '1',
        KeyCode::Digit2 => '2',
        KeyCode::Digit3 => '3',
        KeyCode::Digit4 => '4',
        KeyCode::Digit5 => '5',
        KeyCode::Digit6 => '6',
        KeyCode::Digit7 => '7',
        KeyCode::Digit8 => '8',
        KeyCode::Digit9 => '9',
        KeyCode::Backquote => '`',
        KeyCode::Minus => '-',
        KeyCode::Equal => '=',
        KeyCode::BracketLeft => '[',
        KeyCode::BracketRight => ']',
        KeyCode::Backslash => '\\',
        KeyCode::Semicolon => ';',
        KeyCode::Quote => '\'',
        KeyCode::Comma => ',',
        KeyCode::Period => '.',
        KeyCode::Slash => '/',
        _ => return None,
    };
    character_code(letter, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_have_the_codes_windows_gives_them() {
        assert_eq!(character_code('a', false), Some(0x41));
        assert_eq!(character_code('Z', false), Some(0x5A));
        assert_eq!(character_code('7', false), Some(0x37));
        assert_eq!(character_code('7', true), Some(u32::from(VK_NUMPAD0) + 7));
        assert_eq!(character_code('-', false), Some(VK_OEM_MINUS.into()));
        assert_eq!(character_code('-', true), Some(VK_SUBTRACT.into()));
        assert_eq!(character_code('ф', false), None);
        let typed = |text: &str| digit_code(&Key::Character(text.into()));
        assert_eq!(typed("4"), Some(u32::from(VK_NUMPAD0) + 4));
        assert_eq!(typed("."), Some(110));
        assert_eq!(digit_code(&Key::Named(NamedKey::ArrowLeft)), None);
        let place = PhysicalKey::Code(KeyCode::KeyA);
        assert_eq!(place_code(place), Some(0x41), "ф is on the A key");
        assert_eq!(named_code(NamedKey::F12), Some(VK_F12.into()));
    }
}
