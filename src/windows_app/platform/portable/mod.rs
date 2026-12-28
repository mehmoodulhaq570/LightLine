//! Linux and macOS: winit, softbuffer and LightLine's own drawing backend.
//!
//! The same names as in `windows`, for the same things.

pub(in crate::windows_app) mod accessibility;
mod damage;
mod files;
mod keys;
mod overlay;
mod present;
mod signals;
mod win;
mod window;

pub(in crate::windows_app) use damage::Damage;
pub(in crate::windows_app) use present::Paint;
pub(in crate::windows_app) use win::{Waker, Win};
pub(in crate::windows_app) use window::run;
