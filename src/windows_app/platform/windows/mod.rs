//! Windows: GDI and Win32.

mod canvas;
mod files;
mod fonts;
mod menu;
mod win;

pub(in crate::windows_app) use canvas::{Canvas, Dc, GdiCanvas, measuring};
pub(in crate::windows_app) use fonts::{
    FontHandle, default_code_family, family_installed, font_metrics, free_font, installed_families,
    make_font, usable, warm_font_fallback,
};
pub(in crate::windows_app) use win::{Waker, Win};
