//! GDI fonts, by what they are for (`Face`).

use super::super::{Face, FontMetrics};
use super::sys::*;
use crate::windows_app::*;

/// A font made with `make_font`, to be ended with `free_font`.
pub(in crate::windows_app) type FontHandle = HFONT;

/// The font for `face`, `pixels` high. Never fails outright: a font Windows
/// can't make isn't `usable`, and drawing with it uses the system's own.
pub(in crate::windows_app) fn make_font(
    face: Face,
    pixels: i32,
    weight: i32,
    italic: bool,
) -> FontHandle {
    let (family, pitch) = match face {
        Face::Ui => ("Segoe UI", 0),
        Face::UiSemibold => ("Segoe UI Semibold", 0),
        Face::Code(family) => (family, FIXED_PITCH as u32 | FF_MODERN as u32),
    };
    // Windows takes names of up to 31 characters.
    let name: Vec<u16> = family.encode_utf16().take(31).chain(Some(0)).collect();
    unsafe {
        CreateFontW(
            -pixels,
            0,
            0,
            0,
            weight,
            u32::from(italic),
            0,
            0,
            1,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            pitch,
            name.as_ptr(),
        )
    }
}

pub(in crate::windows_app) fn usable(font: FontHandle) -> bool {
    !font.is_null()
}

pub(in crate::windows_app) fn free_font(font: FontHandle) {
    if usable(font) {
        unsafe { DeleteObject(font) };
    }
}

pub(in crate::windows_app) fn font_metrics(font: FontHandle) -> Option<FontMetrics> {
    measuring(Some(font), |c| {
        let mut metrics: TEXTMETRICW = unsafe { zeroed() };
        let read = unsafe { GetTextMetricsW(c.0, &mut metrics) } != 0;
        read.then_some(FontMetrics {
            height: metrics.tmHeight,
            leading: metrics.tmExternalLeading,
        })
    })
}

/// The code font's family unless `fontFamily` names another. Cascadia ships
/// with Windows Terminal and recent Windows, but isn't on every Windows 10,
/// so it's looked up once rather than assumed.
pub(in crate::windows_app) fn default_code_family() -> &'static str {
    static FAMILY: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        ["Cascadia Code", "Cascadia Mono"]
            .into_iter()
            .find(|name| family_installed(name))
            .unwrap_or("Consolas")
    })
}

/// Whether a family is really installed, rather than something close to it
/// that Windows would use without saying so.
pub(in crate::windows_app) fn family_installed(name: &str) -> bool {
    // Asked at every start, so the first match ends it.
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        found: LPARAM,
    ) -> i32 {
        unsafe { *(found as *mut bool) = true };
        0
    }
    let mut wanted: LOGFONTW = unsafe { zeroed() };
    let face = wide(name);
    let len = face.len().min(wanted.lfFaceName.len());
    wanted.lfFaceName[..len].copy_from_slice(&face[..len]);
    let mut installed = false;
    enumerate(wanted, found, (&raw mut installed) as LPARAM);
    installed
}

/// The names of all installed families, some more than once (for each
/// character set) and some with an `@` before them (for vertical text).
pub(in crate::windows_app) fn installed_families() -> Vec<String> {
    unsafe extern "system" fn collect(
        logfont: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        names: LPARAM,
    ) -> i32 {
        let names = unsafe { &mut *(names as *mut Vec<String>) };
        let face = unsafe { &(*logfont).lfFaceName };
        let len = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        names.push(String::from_utf16_lossy(&face[..len]));
        1
    }
    let mut names: Vec<String> = Vec::new();
    enumerate(unsafe { zeroed() }, collect, (&raw mut names) as LPARAM);
    names
}

/// Calls `each` with the fonts like `wanted` until it answers 0.
fn enumerate(
    mut wanted: LOGFONTW,
    each: unsafe extern "system" fn(*const LOGFONTW, *const TEXTMETRICW, u32, LPARAM) -> i32,
    argument: LPARAM,
) {
    wanted.lfCharSet = DEFAULT_CHARSET;
    measuring(None, |c| unsafe {
        EnumFontFamiliesExW(c.0, &wanted, Some(each), argument, 0);
    });
}

/// The first character drawn that Segoe UI lacks (the split icon's │, the
/// branch ⑂, ✓, ▾...) makes Windows find and load a fallback font, which
/// took 14 ms of the first paint. Drawn here first, on another thread, that
/// happens while the window is being created and activated instead.
pub(in crate::windows_app) fn warm_font_fallback() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return;
        }
        let font = make_font(Face::Ui, 14, 400, false);
        let old = SelectObject(dc, font);
        let text: Vec<u16> = "\u{2502}\u{2442}\u{2713}\u{25be}\u{2601}"
            .encode_utf16()
            .collect();
        ExtTextOutW(
            dc,
            0,
            0,
            0,
            null(),
            text.as_ptr(),
            text.len() as u32,
            null(),
        );
        SelectObject(dc, old);
        free_font(font);
        DeleteDC(dc);
    }
}
