//! Linux and macOS: winit, softbuffer and LightLine's own drawing backend.
//!
//! The same names as in `windows`, for the same things.

pub(in crate::windows_app) mod accessibility;
mod canvas;
#[cfg(all(debug_assertions, target_os = "macos"))]
mod check;
mod composing;
mod damage;
mod files;
mod fonts;
mod keys;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(test, target_os = "macos"))]
mod mac_keys;
mod overlay;
mod pictures;
mod present;
#[cfg_attr(target_os = "macos", path = "mac_screen.rs")]
mod screen;
mod signals;
mod surface;
mod system;
mod win;
mod window;

pub(in crate::windows_app) use canvas::{Canvas, Dc, measuring};
pub(in crate::windows_app) use damage::Damage;
pub(in crate::windows_app) use fonts::{
    FontHandle, default_code_family, family_installed, font_metrics, free_font, installed_families,
    make_font, usable,
};
pub(in crate::windows_app) use pictures::{
    AppIcon, IconPage, Picture, SentPicture, smooth_pill, smooth_radio, svg_fonts,
};
pub(in crate::windows_app) use present::Paint;
pub(in crate::windows_app) use surface::Surface;
pub(in crate::windows_app) use system::{
    COMMAND_IS_CONTROL, REVEAL_LABEL, appimage, drag_distance, local_minutes, process_age_ms,
    shell_text, start_voice_typing, system_animations,
};
pub(in crate::windows_app) use win::{Waker, Win};
pub(in crate::windows_app) use window::run;
