//! LightLine's key codes.
//!
//! A key holds its Windows virtual-key number (handlers take it as a `u32`;
//! these constants are `u16`, cast where compared): these are the names
//! LightLine's handlers use, with the same values, so Windows needs no
//! translation. Other platforms map their keys to these numbers at the window
//! layer (letters and digits are their ASCII capitals, `0x41` = A).

pub(super) const VK_ADD: u16 = 107;
pub(super) const VK_BACK: u16 = 8;
pub(super) const VK_CONTROL: u16 = 17;
pub(super) const VK_DELETE: u16 = 46;
pub(super) const VK_DIVIDE: u16 = 111;
pub(super) const VK_DOWN: u16 = 40;
pub(super) const VK_END: u16 = 35;
pub(super) const VK_ESCAPE: u16 = 27;
pub(super) const VK_F1: u16 = 112;
pub(super) const VK_F10: u16 = 121;
pub(super) const VK_F11: u16 = 122;
pub(super) const VK_F12: u16 = 123;
pub(super) const VK_F2: u16 = 113;
pub(super) const VK_F24: u16 = 135;
pub(super) const VK_F3: u16 = 114;
pub(super) const VK_F4: u16 = 115;
pub(super) const VK_F5: u16 = 116;
pub(super) const VK_F7: u16 = 118;
pub(super) const VK_F9: u16 = 120;
pub(super) const VK_HOME: u16 = 36;
pub(super) const VK_INSERT: u16 = 45;
pub(super) const VK_LEFT: u16 = 37;
pub(super) const VK_MENU: u16 = 18;
pub(super) const VK_NEXT: u16 = 34;
pub(super) const VK_NUMPAD0: u16 = 96;
pub(super) const VK_OEM_2: u16 = 191;
pub(super) const VK_OEM_3: u16 = 192;
pub(super) const VK_OEM_5: u16 = 220;
pub(super) const VK_OEM_COMMA: u16 = 188;
pub(super) const VK_OEM_MINUS: u16 = 189;
pub(super) const VK_OEM_PERIOD: u16 = 190;
pub(super) const VK_OEM_PLUS: u16 = 187;
pub(super) const VK_PRIOR: u16 = 33;
pub(super) const VK_RETURN: u16 = 13;
pub(super) const VK_RIGHT: u16 = 39;
pub(super) const VK_SHIFT: u16 = 16;
pub(super) const VK_SPACE: u16 = 32;
pub(super) const VK_SUBTRACT: u16 = 109;
pub(super) const VK_TAB: u16 = 9;
pub(super) const VK_UP: u16 = 38;

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse as wk;

    // Windows needs no translation only while every code is Windows' own.
    #[test]
    fn key_codes_are_the_windows_virtual_keys() {
        for (ours, windows, name) in [
            (VK_ADD, wk::VK_ADD, "VK_ADD"),
            (VK_BACK, wk::VK_BACK, "VK_BACK"),
            (VK_CONTROL, wk::VK_CONTROL, "VK_CONTROL"),
            (VK_DELETE, wk::VK_DELETE, "VK_DELETE"),
            (VK_DIVIDE, wk::VK_DIVIDE, "VK_DIVIDE"),
            (VK_DOWN, wk::VK_DOWN, "VK_DOWN"),
            (VK_END, wk::VK_END, "VK_END"),
            (VK_ESCAPE, wk::VK_ESCAPE, "VK_ESCAPE"),
            (VK_F1, wk::VK_F1, "VK_F1"),
            (VK_F10, wk::VK_F10, "VK_F10"),
            (VK_F11, wk::VK_F11, "VK_F11"),
            (VK_F12, wk::VK_F12, "VK_F12"),
            (VK_F2, wk::VK_F2, "VK_F2"),
            (VK_F24, wk::VK_F24, "VK_F24"),
            (VK_F3, wk::VK_F3, "VK_F3"),
            (VK_F4, wk::VK_F4, "VK_F4"),
            (VK_F5, wk::VK_F5, "VK_F5"),
            (VK_F7, wk::VK_F7, "VK_F7"),
            (VK_F9, wk::VK_F9, "VK_F9"),
            (VK_HOME, wk::VK_HOME, "VK_HOME"),
            (VK_INSERT, wk::VK_INSERT, "VK_INSERT"),
            (VK_LEFT, wk::VK_LEFT, "VK_LEFT"),
            (VK_MENU, wk::VK_MENU, "VK_MENU"),
            (VK_NEXT, wk::VK_NEXT, "VK_NEXT"),
            (VK_NUMPAD0, wk::VK_NUMPAD0, "VK_NUMPAD0"),
            (VK_OEM_2, wk::VK_OEM_2, "VK_OEM_2"),
            (VK_OEM_3, wk::VK_OEM_3, "VK_OEM_3"),
            (VK_OEM_5, wk::VK_OEM_5, "VK_OEM_5"),
            (VK_OEM_COMMA, wk::VK_OEM_COMMA, "VK_OEM_COMMA"),
            (VK_OEM_MINUS, wk::VK_OEM_MINUS, "VK_OEM_MINUS"),
            (VK_OEM_PERIOD, wk::VK_OEM_PERIOD, "VK_OEM_PERIOD"),
            (VK_OEM_PLUS, wk::VK_OEM_PLUS, "VK_OEM_PLUS"),
            (VK_PRIOR, wk::VK_PRIOR, "VK_PRIOR"),
            (VK_RETURN, wk::VK_RETURN, "VK_RETURN"),
            (VK_RIGHT, wk::VK_RIGHT, "VK_RIGHT"),
            (VK_SHIFT, wk::VK_SHIFT, "VK_SHIFT"),
            (VK_SPACE, wk::VK_SPACE, "VK_SPACE"),
            (VK_SUBTRACT, wk::VK_SUBTRACT, "VK_SUBTRACT"),
            (VK_TAB, wk::VK_TAB, "VK_TAB"),
            (VK_UP, wk::VK_UP, "VK_UP"),
        ] {
            assert_eq!(ours, windows, "{name}");
        }
    }
}
