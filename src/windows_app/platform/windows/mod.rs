//! Windows: GDI and Win32.

mod canvas;
mod files;
mod menu;
mod win;

pub(in crate::windows_app) use canvas::{Canvas, Dc, GdiCanvas, measuring};
pub(in crate::windows_app) use win::{Waker, Win};
