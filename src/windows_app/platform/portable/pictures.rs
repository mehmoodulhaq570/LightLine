//! Pictures, icons and smooth shapes are `lightline::skia_canvas`'s own.

use super::fonts::opened_files;
pub(in crate::windows_app) use lightline::skia_canvas::{
    AppIcon, IconPage, Picture, smooth_pill, smooth_radio,
};
use resvg::usvg::{FontdbResolver, fontdb::Database};
use std::path::Path;
use std::sync::LazyLock;

/// A decoded picture handed from a worker to the window.
pub(in crate::windows_app) struct SentPicture(pub(in crate::windows_app) Picture);

/// Fonts that pictures often name, where systems keep them.
const COMMON: &[&str] = if cfg!(target_os = "macos") {
    &[
        "/System/Library/Fonts/Supplemental/Verdana.ttf",
        "/System/Library/Fonts/Supplemental/Verdana Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
    ]
} else {
    // Badges ask for Verdana, then DejaVu Sans.
    &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
    ]
};

/// The fonts SVG text (a badge's label) is drawn with: LightLine's own two
/// and a few common ones, loaded once, when a picture first has text. Without
/// any, resvg silently drops all text; reading every installed font instead
/// would stall the first SVG.
pub(in crate::windows_app) fn svg_fonts() -> &'static FontdbResolver {
    static FONTS: LazyLock<FontdbResolver> = LazyLock::new(|| {
        FontdbResolver::new(|| {
            let mut fonts = Database::new();
            let files = opened_files();
            // The family of the first file, as its name for "sans-serif" and
            // the like.
            let mut open = |files: &mut dyn Iterator<Item = &Path>| {
                let before = fonts.len();
                for file in files {
                    let _ = fonts.load_font_file(file);
                }
                let first = fonts.faces().nth(before)?;
                Some(first.families.first()?.0.clone())
            };
            let ui = open(&mut files.ui.iter().map(|file| file.as_path()));
            let code = open(&mut files.code.iter().map(|file| file.as_path()));
            open(&mut COMMON.iter().map(Path::new));
            if let Some(ui) = ui.or_else(|| code.clone()) {
                fonts.set_sans_serif_family(&ui);
                fonts.set_serif_family(ui);
            }
            if let Some(code) = code {
                fonts.set_monospace_family(code);
            }
            fonts
        })
    });
    &FONTS
}
