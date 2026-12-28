//! Which font files are opened, and when.
//!
//! Reading every installed font takes 70 to 600 ms, so it never happens
//! before the first paint. The code and UI fonts are opened by path: from
//! the paths an earlier run remembered, or else from the lists here. The
//! rest load on a worker (`load_rest`), which also finds the fonts the
//! desktop is set to, for the next start.

use cosmic_text::fontdb::{Database, FaceInfo, Family, Source, Stretch, Style};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The font files to open at the start. Remember what `take_loaded_fonts`
/// gives and hand it back the next time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontPaths {
    /// The files of the font that "monospace" stands for.
    pub code: Vec<PathBuf>,
    /// The files of the font that "sans-serif" stands for.
    pub ui: Vec<PathBuf>,
    /// Files of other fonts, such as the settings' `fontFamily`
    /// (`family_files`).
    pub others: Vec<PathBuf>,
}

/// A font as systems install it: folders it may be in, and its files, the
/// upright one first.
type Installed = (&'static [&'static str], &'static [&'static str]);

#[cfg(target_os = "macos")]
const CODE: &[Installed] = &[(&["/System/Library/Fonts"], &["Menlo.ttc"])];

#[cfg(target_os = "macos")]
const UI: &[Installed] = &[
    // The system's own, one file for all weights.
    (&["/System/Library/Fonts"], &["SFNS.ttf", "SFNSItalic.ttf"]),
    (&["/System/Library/Fonts"], &["HelveticaNeue.ttc"]),
];

// Debian and Ubuntu, Fedora, Arch, openSUSE and Alpine each have their own
// folders.
#[cfg(not(target_os = "macos"))]
const CODE: &[Installed] = &[
    (
        &[
            "/usr/share/fonts/truetype/cascadia-code",
            "/usr/share/fonts/cascadia-code-fonts",
            "/usr/share/fonts/cascadia-fonts",
            "/usr/share/fonts/TTF",
        ],
        &["CascadiaCode.ttf", "CascadiaCodeItalic.ttf"],
    ),
    (
        &[
            "/usr/share/fonts/adwaita-mono-fonts",
            "/usr/share/fonts/Adwaita",
            "/usr/share/fonts/truetype/adwaita",
        ],
        &[
            "AdwaitaMono-Regular.ttf",
            "AdwaitaMono-Bold.ttf",
            "AdwaitaMono-Italic.ttf",
            "AdwaitaMono-BoldItalic.ttf",
        ],
    ),
    (
        &["/usr/share/fonts/truetype/ubuntu"],
        &[
            "UbuntuSansMono[wght].ttf",
            "UbuntuSansMono-Italic[wght].ttf",
        ],
    ),
    (
        &[
            "/usr/share/fonts/truetype/ubuntu",
            "/usr/share/fonts/ubuntu",
            "/usr/share/fonts/TTF",
        ],
        &[
            "UbuntuMono-R.ttf",
            "UbuntuMono-B.ttf",
            "UbuntuMono-RI.ttf",
            "UbuntuMono-BI.ttf",
        ],
    ),
    (
        &["/usr/share/fonts/google-noto-vf"],
        &["NotoSansMono[wght].ttf"],
    ),
    (
        &[
            "/usr/share/fonts/truetype/noto",
            "/usr/share/fonts/google-noto",
            "/usr/share/fonts/noto",
            "/usr/share/fonts/truetype",
        ],
        &["NotoSansMono-Regular.ttf", "NotoSansMono-Bold.ttf"],
    ),
    (
        &[
            "/usr/share/fonts/truetype/dejavu",
            "/usr/share/fonts/dejavu-sans-mono-fonts",
            "/usr/share/fonts/TTF",
            "/usr/share/fonts/dejavu",
            "/usr/share/fonts/truetype",
        ],
        &[
            "DejaVuSansMono.ttf",
            "DejaVuSansMono-Bold.ttf",
            "DejaVuSansMono-Oblique.ttf",
            "DejaVuSansMono-BoldOblique.ttf",
        ],
    ),
];

#[cfg(not(target_os = "macos"))]
const UI: &[Installed] = &[
    (
        &[
            "/usr/share/fonts/adwaita-sans-fonts",
            "/usr/share/fonts/Adwaita",
            "/usr/share/fonts/truetype/adwaita",
        ],
        &["AdwaitaSans-Regular.ttf", "AdwaitaSans-Italic.ttf"],
    ),
    (
        &["/usr/share/fonts/truetype/ubuntu"],
        &[
            "UbuntuSans[wdth,wght].ttf",
            "UbuntuSans-Italic[wdth,wght].ttf",
        ],
    ),
    (
        &[
            "/usr/share/fonts/truetype/ubuntu",
            "/usr/share/fonts/ubuntu",
            "/usr/share/fonts/TTF",
        ],
        &[
            "Ubuntu-R.ttf",
            "Ubuntu-B.ttf",
            "Ubuntu-RI.ttf",
            "Ubuntu-BI.ttf",
        ],
    ),
    (
        &["/usr/share/fonts/google-noto-vf"],
        &["NotoSans[wght].ttf", "NotoSans-Italic[wght].ttf"],
    ),
    (
        &[
            "/usr/share/fonts/truetype/noto",
            "/usr/share/fonts/google-noto",
            "/usr/share/fonts/noto",
            "/usr/share/fonts/truetype",
        ],
        &[
            "NotoSans-Regular.ttf",
            "NotoSans-SemiBold.ttf",
            "NotoSans-Bold.ttf",
            "NotoSans-Italic.ttf",
            "NotoSans-BoldItalic.ttf",
        ],
    ),
    (
        &[
            "/usr/share/fonts/truetype/dejavu",
            "/usr/share/fonts/dejavu-sans-fonts",
            "/usr/share/fonts/TTF",
            "/usr/share/fonts/dejavu",
            "/usr/share/fonts/truetype",
        ],
        &[
            "DejaVuSans.ttf",
            "DejaVuSans-Bold.ttf",
            "DejaVuSans-Oblique.ttf",
            "DejaVuSans-BoldOblique.ttf",
        ],
    ),
];

impl FontPaths {
    /// The first installed font of each list: a few file checks, nothing is
    /// read. Empty where nothing is in the usual place; text then shows once
    /// the other fonts are loaded.
    pub fn find() -> Self {
        Self {
            code: first_installed(CODE),
            ui: first_installed(UI),
            others: Vec::new(),
        }
    }
}

fn first_installed(fonts: &[Installed]) -> Vec<PathBuf> {
    for (folders, files) in fonts {
        for folder in *folders {
            let folder = Path::new(folder);
            if folder.join(files[0]).is_file() {
                return files
                    .iter()
                    .map(|file| folder.join(file))
                    .filter(|path| path.is_file())
                    .collect();
            }
        }
    }
    Vec::new()
}

/// Opens the files of `paths`, and names its fonts "monospace" and
/// "sans-serif".
pub(super) fn open(paths: &FontPaths) -> Database {
    let mut fonts = Database::new();
    let code = open_family(&mut fonts, &paths.code);
    let ui = open_family(&mut fonts, &paths.ui);
    open_family(&mut fonts, &paths.others);
    name_generics(&mut fonts, code, ui);
    fonts
}

/// Opens `files` and returns the family of the first.
fn open_family(fonts: &mut Database, files: &[PathBuf]) -> Option<String> {
    for file in files {
        // A file that is gone or broken leaves the others.
        let _ = fonts.load_font_file(file);
    }
    fonts
        .faces()
        .find(|face| path_of(face).is_some_and(|path| Some(path) == files.first().map(|f| &**f)))
        .and_then(first_family)
}

fn first_family(face: &FaceInfo) -> Option<String> {
    face.families.first().map(|(name, _)| name.clone())
}

fn path_of(face: &FaceInfo) -> Option<&Path> {
    match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => Some(path),
        Source::Binary(_) => None,
    }
}

/// Makes `code` and `ui` the fonts "monospace" and "sans-serif" stand for,
/// or the best there is where one is missing.
fn name_generics(fonts: &mut Database, code: Option<String>, ui: Option<String>) {
    let any = |monospaced: bool| {
        fonts
            .faces()
            .filter(|face| face.monospaced == monospaced)
            .find(|face| face.style == Style::Normal && !face.post_script_name.contains("Emoji"))
            .and_then(first_family)
    };
    let code = code.or_else(|| any(true));
    let ui = ui.or_else(|| any(false));
    if let Some(name) = code.as_ref().or(ui.as_ref()) {
        fonts.set_monospace_family(name.clone());
    }
    if let Some(name) = ui.as_ref().or(code.as_ref()) {
        fonts.set_sans_serif_family(name.clone());
    }
}

/// `family` as the fonts spell it, "monospace" and "sans-serif" being the
/// fonts named so. `None` if it isn't there.
pub(super) fn family_named(fonts: &Database, family: &str) -> Option<String> {
    let wanted = match family {
        "monospace" => fonts.family_name(&Family::Monospace),
        "sans-serif" => fonts.family_name(&Family::SansSerif),
        _ => family,
    };
    fonts
        .faces()
        .flat_map(|face| &face.families)
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .map(|(name, _)| name.clone())
}

/// The files `family` is in that LightLine draws with: the normal width, in
/// the weights its text uses, the upright regular one first.
pub(super) fn files_of(fonts: &Database, family: &str) -> Vec<PathBuf> {
    let Some(family) = family_named(fonts, family) else {
        return Vec::new();
    };
    let mut faces: Vec<&FaceInfo> = fonts
        .faces()
        .filter(|face| {
            face.stretch == Stretch::Normal && face.families.iter().any(|(name, _)| *name == family)
        })
        .collect();
    // One file with every weight is listed under any of them.
    let used = |face: &&FaceInfo| matches!(face.weight.0, 400 | 600 | 700);
    if faces.iter().any(used) {
        faces.retain(used);
    }
    faces.sort_by_key(|face| (face.style != Style::Normal, face.weight.0));
    let mut files: Vec<PathBuf> = Vec::new();
    for path in faces.into_iter().filter_map(path_of) {
        if !files.iter().any(|file| file == path) {
            files.push(path.to_path_buf());
        }
    }
    files
}

/// What the worker brings back.
pub(super) struct Loaded {
    pub(super) fonts: Database,
    /// The desktop's fonts, or the ones in use where it names none.
    pub(super) paths: FontPaths,
}

/// Adds every installed font to `fonts`. Those already open keep their ids,
/// so glyphs drawn with them stay valid.
pub(super) fn load_rest(mut fonts: Database) -> Loaded {
    let nothing_open = fonts.is_empty();
    let code = fonts.family_name(&Family::Monospace).to_owned();
    let ui = fonts.family_name(&Family::SansSerif).to_owned();
    // On Linux this follows fontconfig's settings, and names its "monospace"
    // and "sans-serif".
    fonts.load_system_fonts();
    remove_repeated(&mut fonts);

    let (desktop_code, desktop_ui) = desktop_families(&fonts);
    let code_files = desktop_code
        .iter()
        .map(|family| files_of(&fonts, family))
        .chain([files_of(&fonts, "monospace"), files_of(&fonts, &code)])
        .find(|files| !files.is_empty());
    let ui_files = desktop_ui
        .iter()
        .map(|family| files_of(&fonts, family))
        .chain([files_of(&fonts, "sans-serif"), files_of(&fonts, &ui)])
        .find(|files| !files.is_empty());
    if nothing_open {
        let code = desktop_code.or_else(|| family_named(&fonts, "monospace"));
        let ui = desktop_ui.or_else(|| family_named(&fonts, "sans-serif"));
        name_generics(&mut fonts, code, ui);
    } else {
        // The text on screen keeps its font until the next start.
        fonts.set_monospace_family(code);
        fonts.set_sans_serif_family(ui);
    }
    Loaded {
        fonts,
        paths: FontPaths {
            code: code_files.unwrap_or_default(),
            ui: ui_files.unwrap_or_default(),
            others: Vec::new(),
        },
    }
}

/// Drops the second copy of the fonts that were open before.
fn remove_repeated(fonts: &mut Database) {
    let mut seen = HashSet::new();
    let repeated: Vec<_> = fonts
        .faces()
        .filter(|face| path_of(face).is_some_and(|path| !seen.insert((path, face.index))))
        .map(|face| face.id)
        .collect();
    for id in repeated {
        fonts.remove_face(id);
    }
}

/// The code and UI fonts chosen in KDE's or GTK's settings files. GNOME
/// keeps its choice in a database of its own, which isn't read.
#[cfg(not(target_os = "macos"))]
fn desktop_families(fonts: &Database) -> (Option<String>, Option<String>) {
    let folder = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    let Some(folder) = folder else {
        return (None, None);
    };
    let read = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if desktop.split(':').any(|name| name == "KDE") {
        let settings = read("kdeglobals");
        let family = |key: &str| {
            // "Noto Sans,10,-1,5,50,0,0,0,0,0"
            let value = setting(&settings, "General", key)?;
            family_named(fonts, value.split(',').next()?.trim())
        };
        (family("fixed"), family("font"))
    } else {
        let settings = read("gtk-3.0/settings.ini");
        let ui = setting(&settings, "Settings", "gtk-font-name")
            .and_then(|value| gtk_family(value, |name| family_named(fonts, name)));
        (None, ui)
    }
}

/// macOS has no setting for either.
#[cfg(target_os = "macos")]
fn desktop_families(_fonts: &Database) -> (Option<String>, Option<String>) {
    (None, None)
}

/// The value of `key` in `[section]` of an .ini file.
#[cfg(any(test, not(target_os = "macos")))]
pub(super) fn setting<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[') {
            inside = name.strip_suffix(']') == Some(section);
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim());
        }
    }
    None
}

/// The family in GTK's "Noto Sans Bold 10": the longest start that `known`
/// finds.
#[cfg(any(test, not(target_os = "macos")))]
pub(super) fn gtk_family(value: &str, known: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut name = value.trim();
    loop {
        if let Some(family) = known(name) {
            return Some(family);
        }
        name = name.rsplit_once([' ', ','])?.0.trim_end();
    }
}

/// The language for choosing between Chinese, Japanese and Korean forms, as
/// the fallback lists spell it.
pub(super) fn locale() -> String {
    let name = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    fallback_locale(&name)
}

pub(super) fn fallback_locale(name: &str) -> String {
    let name = name.split(['.', '@']).next().unwrap_or_default();
    let name = name.replace('_', "-");
    match name.split('-').next() {
        Some(language @ ("ja" | "ko")) => language.to_owned(),
        Some("" | "C" | "POSIX") | None => "en-US".to_owned(),
        Some(_) => name,
    }
}
