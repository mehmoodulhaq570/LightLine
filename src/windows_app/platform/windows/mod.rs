//! Windows: GDI and Win32.

mod canvas;
mod dialog;
mod files;
mod fonts;
mod menu;
mod paint;
mod pictures;
mod win;

pub(in crate::windows_app) use canvas::{Canvas, Dc, GdiCanvas, measuring};
pub(in crate::windows_app) use dialog::{DIALOG_ANSWER_MESSAGE, enable_native_dark_mode};
pub(in crate::windows_app) use fonts::{
    FontHandle, default_code_family, family_installed, font_metrics, free_font, installed_families,
    make_font, usable, warm_font_fallback,
};
pub(in crate::windows_app) use paint::{Damage, Paint, Surface};
pub(in crate::windows_app) use pictures::{
    AppIcon, IconPage, Picture, SentPicture, smooth_pill, smooth_radio, svg_fonts,
};
pub(in crate::windows_app) use win::{SHOW_ASKED_MESSAGE, Waker, Win};
