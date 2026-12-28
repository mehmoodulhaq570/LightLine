//! Which font files are opened, and when.
//!
//! Reading every installed font takes 70 to 600 ms, so it never happens
//! before the first paint. The code and UI fonts are opened by path: from
//! the paths an earlier run remembered, or else from the lists here. The
//! rest are read on a worker (`load_rest`), which also finds the fonts the
//! desktop is set to, for the next start.

use super::installed::Installed;
use cosmic_text::fontdb::{Database, FaceInfo, Family, Source, Stretch, Style};
use cosmic_text::skrifa::{FontRef, MetadataProvider};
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
type Packaged = (&'static [&'static str], &'static [&'static str]);

#[cfg(target_os = "macos")]
const CODE: &[Packaged] = &[(&["/System/Library/Fonts"], &["Menlo.ttc"])];

#[cfg(target_os = "macos")]
const UI: &[Packaged] = &[
    // The system's own, one file for all weights.
    (&["/System/Library/Fonts"], &["SFNS.ttf", "SFNSItalic.ttf"]),
    (&["/System/Library/Fonts"], &["HelveticaNeue.ttc"]),
];

// Debian and Ubuntu, Fedora, Arch, openSUSE and Alpine each have their own
// folders.
#[cfg(not(target_os = "macos"))]
const CODE: &[Packaged] = &[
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
const UI: &[Packaged] = &[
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

fn first_installed(fonts: &[Packaged]) -> Vec<PathBuf> {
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

/// The fonts "monospace" and "sans-serif" stand for in LightLine, and where
/// they are from.
#[derive(Clone, Default)]
pub(super) struct InUse {
    /// `None` if nothing of `paths` could be opened for it: then the other
    /// one stands in, until the rest are loaded.
    pub(super) code: Option<String>,
    pub(super) ui: Option<String>,
    paths: FontPaths,
}

/// Opens the files of `paths`, and names its fonts "monospace" and
/// "sans-serif".
pub(super) fn open(paths: &FontPaths) -> (Database, InUse) {
    let mut fonts = Database::new();
    let code = open_family(&mut fonts, &paths.code);
    let ui = open_family(&mut fonts, &paths.ui);
    open_family(&mut fonts, &paths.others);
    if let Some(name) = code.as_ref().or(ui.as_ref()) {
        fonts.set_monospace_family(name.clone());
    }
    if let Some(name) = ui.as_ref().or(code.as_ref()) {
        fonts.set_sans_serif_family(name.clone());
    }
    let in_use = InUse {
        code,
        ui,
        paths: paths.clone(),
    };
    (fonts, in_use)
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

pub(super) fn path_of(face: &FaceInfo) -> Option<&Path> {
    match &face.source {
        Source::File(path) | Source::SharedFile(path, _) => Some(path),
        Source::Binary(_) => None,
    }
}

/// `family` as the open `fonts` spell it, "monospace" and "sans-serif" being
/// the ones named so. `None` if it isn't there.
pub(super) fn family_named(fonts: &Database, family: &str) -> Option<String> {
    spelled(
        fonts,
        match family {
            "monospace" => fonts.family_name(&Family::Monospace),
            "sans-serif" => fonts.family_name(&Family::SansSerif),
            _ => family,
        },
    )
}

/// `family` as `fonts` spell it. `None` if it isn't there.
pub(super) fn spelled(fonts: &Database, family: &str) -> Option<String> {
    fonts
        .faces()
        .flat_map(|face| &face.families)
        .find(|(name, _)| name.eq_ignore_ascii_case(family))
        .map(|(name, _)| name.clone())
}

/// The faces of `family`, spelled as `fonts` do, that LightLine draws with:
/// the normal width, in the weights its text uses, the upright regular one
/// first. Where it has none of those, what there is.
pub(super) fn faces_of<'a>(fonts: &'a Database, family: &str) -> Vec<&'a FaceInfo> {
    let mut faces: Vec<&FaceInfo> = fonts
        .faces()
        .filter(|face| face.families.iter().any(|(name, _)| name == family))
        .collect();
    let normal = |face: &&FaceInfo| face.stretch == Stretch::Normal;
    if faces.iter().any(normal) {
        faces.retain(normal);
    }
    let used = |face: &&FaceInfo| matches!(face.weight.0, 400 | 600 | 700);
    if faces.iter().any(used) {
        faces.retain(used);
    }
    faces.sort_by_key(|face| (face.style != Style::Normal, face.weight.0));
    faces
}

/// The files `faces_of` are in.
pub(super) fn files_of(fonts: &Database, family: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for path in faces_of(fonts, family).into_iter().filter_map(path_of) {
        if !files.iter().any(|file| file == path) {
            files.push(path.to_path_buf());
        }
    }
    files
}

/// Fonts to take, by name, where none was in the usual folders.
const CODE_NAMES: &[&str] = &[
    "Cascadia Code",
    "Adwaita Mono",
    "Ubuntu Sans Mono",
    "Ubuntu Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Menlo",
];
const UI_NAMES: &[&str] = &[
    "Adwaita Sans",
    "Ubuntu Sans",
    "Ubuntu",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Helvetica Neue",
];

/// The first of `names` that is installed, else any font for text that is
/// `monospaced` or not.
fn best_installed(fonts: &Database, names: &[&str], monospaced: bool) -> Option<String> {
    let named = names.iter().find_map(|name| spelled(fonts, name));
    named.or_else(|| {
        fonts
            .faces()
            .filter(|face| face.monospaced == monospaced && face.style == Style::Normal)
            .filter(|face| face.weight.0 == 400 && face.stretch == Stretch::Normal)
            .find(|face| has_letters(fonts, face))
            .and_then(first_family)
    })
}

/// Whether `face` is for text, not an emoji or symbol font.
fn has_letters(fonts: &Database, face: &FaceInfo) -> bool {
    let found = fonts.with_face_data(face.id, |data, index| {
        let font = FontRef::from_index(data, index).ok()?;
        let letters = font.charmap();
        Some("aZ09.".chars().all(|ch| letters.map(ch).is_some()))
    });
    found.flatten().unwrap_or(false)
}

/// The code and UI families a desktop is set to.
pub(super) type Families = (Option<String>, Option<String>);

/// What the worker brings back.
pub(super) struct Loaded {
    pub(super) installed: Installed,
    /// What "monospace" and "sans-serif" stand for from now on: the fonts in
    /// use, or found where there was none.
    pub(super) code: Option<String>,
    pub(super) ui: Option<String>,
    /// The desktop's fonts, or those two where it names none.
    pub(super) paths: FontPaths,
}

/// Reads every installed font into `fonts`, a copy of the open ones.
/// `desktop` looks up what the desktop is set to.
pub(super) fn load_rest(
    mut fonts: Database,
    in_use: &InUse,
    desktop: impl FnOnce(&Database) -> Families,
) -> Loaded {
    // On Linux this also sets what fontdb calls "monospace" and
    // "sans-serif", to the last of fontconfig's rules and not the one that
    // counts, so those names aren't used after it.
    fonts.load_system_fonts();
    remove_repeated(&mut fonts);
    let (desktop_code, desktop_ui) = desktop(&fonts);

    // The text on screen keeps its fonts until the next start, each for
    // itself: one that is missing is taken from here.
    let code = in_use.code.clone().or_else(|| desktop_code.clone());
    let code = code.or_else(|| best_installed(&fonts, CODE_NAMES, true));
    let ui = in_use.ui.clone().or_else(|| desktop_ui.clone());
    let ui = ui.or_else(|| best_installed(&fonts, UI_NAMES, false));

    let files = |desktop: &Option<String>, used: &Option<String>, opened: Option<&[PathBuf]>| match (
        desktop, opened, used,
    ) {
        (Some(family), _, _) | (None, None, Some(family)) => files_of(&fonts, family),
        (None, Some(opened), _) => opened.to_vec(),
        (None, None, None) => Vec::new(),
    };
    let opened = &in_use.paths;
    let paths = FontPaths {
        code: files(
            &desktop_code,
            &code,
            in_use.code.as_ref().map(|_| &*opened.code),
        ),
        ui: files(&desktop_ui, &ui, in_use.ui.as_ref().map(|_| &*opened.ui)),
        others: opened.others.clone(),
    };
    Loaded {
        installed: Installed::new(fonts, &locale()),
        code,
        ui,
        paths,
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

/// A settings file in the desktop's folder, empty if there is none.
#[cfg(not(target_os = "macos"))]
pub(super) fn desktop_file(name: &str) -> String {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
        .and_then(|folder| std::fs::read_to_string(folder.join(name)).ok())
        .unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
pub(super) fn is_kde() -> bool {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    desktop.split(':').any(|name| name == "KDE")
}

/// The code and UI fonts chosen in KDE's or GTK's settings files. GNOME
/// keeps its choice in a database of its own, which isn't read.
#[cfg(not(target_os = "macos"))]
pub(super) fn desktop_families(fonts: &Database) -> Families {
    if is_kde() {
        let settings = desktop_file("kdeglobals");
        let family = |key: &str| {
            // "Noto Sans,10,-1,5,50,0,0,0,0,0"
            let value = setting(&settings, "General", key)?;
            spelled(fonts, value.split(',').next()?.trim())
        };
        (family("fixed"), family("font"))
    } else {
        let settings = desktop_file("gtk-3.0/settings.ini");
        let ui = setting(&settings, "Settings", "gtk-font-name")
            .and_then(|value| gtk_family(value, |name| spelled(fonts, name)));
        (None, ui)
    }
}

/// macOS has no setting for either.
#[cfg(target_os = "macos")]
pub(super) fn desktop_families(_fonts: &Database) -> Families {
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
