//! The window's buffers on Linux, through softbuffer: shared memory on X11
//! and Wayland. The system hands them out in turn; each says how many frames
//! old it is, and lacks what changed since.

use super::damage::Damage;
use super::present::{Layers, Missed};
use lightline::geometry::Rect;
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::window::Window;

pub(super) struct Screen {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    size: (i32, i32),
    missed: Missed,
}

impl Screen {
    pub(super) fn new(window: &Rc<Window>) -> Option<Self> {
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&context, window.clone()).ok()?;
        Some(Self {
            surface,
            size: (0, 0),
            missed: Missed::default(),
        })
    }

    /// Shows `changed` of `layers`, in a window `whole` in size. None when
    /// the buffers are gone.
    pub(super) fn show(&mut self, layers: &Layers, whole: Rect, changed: Damage) -> Option<()> {
        let (Some(width), Some(height)) = (
            NonZeroU32::new(whole.right.max(0) as u32),
            NonZeroU32::new(whole.bottom.max(0) as u32),
        ) else {
            return Some(());
        };
        if self.size != (whole.right, whole.bottom) {
            self.surface.resize(width, height).ok()?;
            self.size = (whole.right, whole.bottom);
            self.missed.clear();
        }
        let mut buffer = self.surface.buffer_mut().ok()?;
        let missing = self.missed.by(usize::from(buffer.age()), changed, whole);
        for rect in missing.rects() {
            layers.copy_to(*rect, &mut buffer, whole.right as usize, whole);
        }
        let damage: Vec<softbuffer::Rect> = missing
            .rects()
            .iter()
            .filter_map(|rect| {
                Some(softbuffer::Rect {
                    x: rect.left as u32,
                    y: rect.top as u32,
                    width: NonZeroU32::new((rect.right - rect.left) as u32)?,
                    height: NonZeroU32::new((rect.bottom - rect.top) as u32)?,
                })
            })
            .collect();
        buffer.present_with_damage(&damage).ok()
    }
}
