//! The window's buffers on Linux, through softbuffer: shared memory on X11
//! and Wayland. The system hands them out in turn; each says how many frames
//! old it is, and lacks what changed since.

use super::damage::Damage;
use super::present::Layers;
use lightline::geometry::Rect;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::window::Window;

/// Buffers older than this are filled whole.
const FRAMES_KEPT: usize = 4;

/// What the window's buffers missed: what changed in the latest frames, the
/// newest first.
#[derive(Default)]
struct Missed(VecDeque<Damage>);

impl Missed {
    /// The buffers are new.
    fn clear(&mut self) {
        self.0.clear();
    }

    /// A frame in which `changed` changed goes into a buffer that is `age`
    /// frames old, 0 for a new one: what that lacks, of a window `whole` in
    /// size.
    fn by(&mut self, age: usize, changed: Damage, whole: Rect) -> Damage {
        self.0.push_front(changed);
        self.0.truncate(FRAMES_KEPT);
        let mut missing = Damage::default();
        if age == 0 || age > self.0.len() {
            missing.add(whole, whole);
        } else {
            for damage in self.0.iter().take(age) {
                for rect in damage.rects() {
                    missing.add(*rect, whole);
                }
            }
        }
        missing
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_gets_what_it_missed() {
        let row = |top: i32| Rect {
            left: 0,
            top,
            right: 100,
            bottom: top + 10,
        };
        let whole = Rect {
            bottom: 100,
            ..row(0)
        };
        let changed = |top| {
            let mut damage = Damage::default();
            damage.add(row(top), whole);
            damage
        };
        let mut missed = Missed::default();
        assert_eq!(missed.by(0, changed(0), whole).bounds(), whole, "a new one");
        assert_eq!(missed.by(0, changed(10), whole).bounds(), whole);
        // The one that showed the first frame missed the second and this.
        let two = missed.by(2, changed(20), whole).bounds();
        assert_eq!((two.top, two.bottom), (10, 30));
        let one = missed.by(1, changed(50), whole).bounds();
        assert_eq!((one.top, one.bottom), (50, 60));
        // Older than what is kept.
        assert_eq!(missed.by(9, changed(0), whole).bounds(), whole);
    }
}
