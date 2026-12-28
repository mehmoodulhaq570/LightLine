//! Linux and macOS: winit, softbuffer and LightLine's own drawing backend.
//!
//! Drawing, fonts, pictures and what the system knows. The window's half
//! follows; until then the UI doesn't compile here, and CI counts what is
//! left (docs/port/STEP3.md).

mod canvas;
mod fonts;
mod pictures;
mod surface;
mod system;

pub(in crate::windows_app) use canvas::{Canvas, Dc, measuring};
pub(in crate::windows_app) use fonts::{
    FontHandle, default_code_family, family_installed, font_metrics, free_font, installed_families,
    load_other_fonts, make_font, open_fonts, take_other_fonts, usable, warm_font_fallback,
};
pub(in crate::windows_app) use pictures::{
    AppIcon, IconPage, Picture, SentPicture, smooth_pill, smooth_radio, svg_fonts,
};
pub(in crate::windows_app) use surface::Surface;
pub(in crate::windows_app) use system::{
    drag_distance, local_minutes, process_age_ms, start_voice_typing, system_animations,
};
