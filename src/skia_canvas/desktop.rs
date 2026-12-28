//! What the desktop is set to that costs no more than reading a small file.

/// Whether the desktop lets things move on screen. Asked at every start, so
/// only KDE's and GTK's settings files are read; where they say nothing (GNOME
/// keeps its settings in a database of its own) the answer is yes.
#[cfg(not(target_os = "macos"))]
pub fn desktop_animations() -> bool {
    use super::fonts::{desktop_file, is_kde};
    if is_kde() {
        kde_animations(&desktop_file("kdeglobals"))
    } else {
        gtk_animations(&desktop_file("gtk-3.0/settings.ini"))
    }
}

/// macOS keeps "Reduce motion" where only its own functions reach.
#[cfg(target_os = "macos")]
pub fn desktop_animations() -> bool {
    true
}

/// KDE's animation speed: off is a duration of 0.
#[cfg(any(test, not(target_os = "macos")))]
pub(super) fn kde_animations(settings: &str) -> bool {
    super::fonts::setting(settings, "KDE", "AnimationDurationFactor")
        .and_then(|factor| factor.parse::<f32>().ok())
        .is_none_or(|factor| factor > 0.0)
}

#[cfg(any(test, not(target_os = "macos")))]
pub(super) fn gtk_animations(settings: &str) -> bool {
    super::fonts::setting(settings, "Settings", "gtk-enable-animations")
        .is_none_or(|on| !matches!(on.to_ascii_lowercase().as_str(), "0" | "false" | "no"))
}
