//! Windows: GDI and Win32.

pub(in crate::windows_app) mod accessibility;
mod canvas;
mod dialog;
mod files;
mod fonts;
mod menu;
mod paint;
mod pictures;
mod sys;
mod system;
mod win;
mod window;

pub(in crate::windows_app) use canvas::{Canvas, Dc, measuring};
pub(in crate::windows_app) use fonts::{
    FontHandle, default_code_family, family_installed, font_metrics, free_font, installed_families,
    make_font, usable,
};
pub(in crate::windows_app) use paint::{Damage, Paint, Surface};
pub(in crate::windows_app) use pictures::{
    AppIcon, IconPage, Picture, SentPicture, smooth_pill, smooth_radio, svg_fonts,
};
pub(in crate::windows_app) use system::{
    COMMAND_IS_CONTROL, REVEAL_LABEL, appimage, drag_distance, local_minutes, process_age_ms,
    shell_text, start_voice_typing, system_animations,
};
pub(in crate::windows_app) use win::{Waker, Win};
pub(in crate::windows_app) use window::run;
