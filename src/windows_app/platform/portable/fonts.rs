//! Fonts by what they are for (`Face`), and which files they are in.
//!
//! The order at a start: `open_fonts` before anything is measured, the first
//! paint, then `load_other_fonts`, and `take_other_fonts` when that wakes the
//! window. Fonts are never searched for before the first paint.

use super::super::{Face, FontMetrics};
use lightline::settings::Settings;
use lightline::skia_canvas::{self, Font, FontPaths};
pub(in crate::windows_app) use lightline::skia_canvas::{installed_families, load_other_fonts};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A font made with `make_font`. The same one asked for again is the same
/// handle, so none has to be ended.
pub(in crate::windows_app) type FontHandle = Font;

/// The files opened at the start, for `svg_fonts` on any thread.
static OPENED: OnceLock<FontPaths> = OnceLock::new();

/// The font for `face`, `pixels` high. A family that isn't installed is the
/// code font.
pub(in crate::windows_app) fn make_font(
    face: Face,
    pixels: i32,
    weight: i32,
    italic: bool,
) -> FontHandle {
    let weight = weight.clamp(1, 1000) as u16;
    match face {
        Face::Ui | Face::UiSemibold => Font::new(&["sans-serif"], pixels, weight, italic),
        Face::Code(family) => Font::new(&[family, "monospace"], pixels, weight, italic),
    }
}

/// Always: without a single font installed text still takes up room.
pub(in crate::windows_app) fn usable(_font: FontHandle) -> bool {
    true
}

pub(in crate::windows_app) fn free_font(_font: FontHandle) {}

pub(in crate::windows_app) fn font_metrics(font: FontHandle) -> Option<FontMetrics> {
    let metrics = font.metrics();
    Some(FontMetrics {
        height: metrics.height(),
        leading: metrics.leading,
    })
}

/// The code font's family unless `fontFamily` names another: whichever font
/// `open_fonts` opened for it.
pub(in crate::windows_app) fn default_code_family() -> &'static str {
    "monospace"
}

/// Whether a family is installed, as far as is known: before
/// `take_other_fonts` only the fonts of `open_fonts` are.
pub(in crate::windows_app) fn family_installed(name: &str) -> bool {
    skia_canvas::family_available(name)
}

/// Nothing to warm: a font is opened when a character needs it, which takes
/// less than Windows' search.
pub(in crate::windows_app) fn warm_font_fallback() {}

/// Opens the code and UI fonts, and the one `fontFamily` named last time:
/// from the files an earlier run remembered, else from the usual places.
/// Before anything is measured, so before `App::new`.
pub(in crate::windows_app) fn open_fonts() {
    let paths = OPENED.get_or_init(|| {
        let known = remembered_file().and_then(|file| std::fs::read_to_string(file).ok());
        known
            .and_then(|text| remembered(&text))
            .unwrap_or_else(FontPaths::find)
    });
    skia_canvas::open_fonts(paths);
}

/// Uses the fonts `load_other_fonts` found, once its wake came, and
/// remembers which files to open next time. True when everything has to be
/// measured and drawn again, with the fonts made anew: `fontFamily` may only
/// be found now, and characters that were missing have a glyph.
pub(in crate::windows_app) fn take_other_fonts() -> bool {
    let Some(mut paths) = skia_canvas::take_loaded_fonts() else {
        return false;
    };
    let settings = Settings::load();
    paths.others = [settings.font_family, settings.terminal_symbol_font]
        .into_iter()
        .flatten()
        .flat_map(|family| skia_canvas::family_files(family.trim()))
        .collect();
    remember(&paths);
    true
}

/// The paths from the last run, `None` if one of the code or UI font's is
/// gone or the text isn't what `remember` wrote.
fn remembered(text: &str) -> Option<FontPaths> {
    let known: Value = serde_json::from_str(text).ok()?;
    let files = |key: &str| -> Option<Vec<PathBuf>> {
        let files = known.get(key)?.as_array()?.iter();
        files.map(|file| Some(file.as_str()?.into())).collect()
    };
    let there = |files: &Vec<PathBuf>| !files.is_empty() && files.iter().all(|file| file.is_file());
    Some(FontPaths {
        code: files("code").filter(there)?,
        ui: files("ui").filter(there)?,
        others: files("others").unwrap_or_default(),
    })
}

/// Writes `paths` for the next start, if they changed.
fn remember(paths: &FontPaths) {
    let Some(file) = remembered_file() else {
        return;
    };
    // A path that isn't UTF-8 can't be written down: then the usual places
    // are looked at again.
    let texts = |files: &[PathBuf]| -> Vec<String> {
        let texts = files.iter().filter_map(|file| file.to_str());
        texts.map(str::to_owned).collect()
    };
    let text = json!({
        "code": texts(&paths.code),
        "ui": texts(&paths.ui),
        "others": texts(&paths.others),
    })
    .to_string();
    if std::fs::read_to_string(&file).is_ok_and(|known| known == text) {
        return;
    }
    // Beside it and then renamed, so no start reads half of it. Not being
    // able to is no loss: the next start looks again.
    let partial = file.with_extension(format!("{}.part", std::process::id()));
    let folder = file.parent().unwrap_or(Path::new("."));
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&partial, text))
        .and_then(|()| std::fs::rename(&partial, &file));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
}

fn remembered_file() -> Option<PathBuf> {
    Settings::settings_dir().map(|folder| folder.join("fonts.json"))
}

/// The files opened at the start, or those that would be.
pub(super) fn opened_files() -> FontPaths {
    OPENED.get().cloned().unwrap_or_else(FontPaths::find)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_fonts_must_all_be_there() {
        let file = std::env::current_exe().expect("this program's file");
        let file = json!(file.to_str().expect("a path in UTF-8"));
        let text = json!({"code": [file], "ui": [file], "others": ["/gone.ttf"]});
        let paths = remembered(&text.to_string()).expect("both are there");
        assert_eq!(paths.code, paths.ui);
        assert_eq!(paths.others, [PathBuf::from("/gone.ttf")]);

        for wrong in [
            json!({"code": [file, "/gone.ttf"], "ui": [file]}),
            json!({"code": [file], "ui": []}),
            json!({"code": [file]}),
            json!({"code": [1], "ui": [file]}),
            json!([]),
        ] {
            assert_eq!(remembered(&wrong.to_string()), None, "{wrong}");
        }
        assert_eq!(remembered("{"), None);
    }
}
