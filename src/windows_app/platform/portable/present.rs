//! Showing a frame: what changed in LightLine's backbuffer is copied into the
//! window's own buffer, with a dialog or menu over it, and handed to the
//! system.

use super::composing::Composing;
use super::damage::Damage;
use super::overlay::Overlay;
use super::win::{Win, host};
use crate::windows_app::platform::{Dc, Surface, measuring};
use lightline::canvas::Canvas;
use lightline::geometry::Rect;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::window::Window;

/// The window's buffers. The system keeps a few and hands them out in turn:
/// each says how many frames old it is, and lacks what changed since.
pub(super) struct Screen {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    size: (i32, i32),
    /// What changed in the latest frames, newest first.
    shown: VecDeque<Damage>,
}

/// Buffers older than this are filled whole.
const FRAMES_KEPT: usize = 4;

/// How often a frame that can't be shown is tried again at once.
const TRIES: u32 = 5;

impl Screen {
    pub(super) fn new(window: &Rc<Window>) -> Option<Self> {
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&context, window.clone()).ok()?;
        Some(Self {
            surface,
            size: (0, 0),
            shown: VecDeque::new(),
        })
    }

    /// Shows `changed` of `frame`, which is `width` by `height`.
    fn show(
        &mut self,
        frame: Dc,
        (width, height): (i32, i32),
        changed: Damage,
        composing: Option<&Composing>,
        overlay: Option<&Overlay>,
    ) -> Result<(), softbuffer::SoftBufferError> {
        let (Some(w), Some(h)) = (
            NonZeroU32::new(width.max(0) as u32),
            NonZeroU32::new(height.max(0) as u32),
        ) else {
            return Ok(());
        };
        if self.size != (width, height) {
            self.surface.resize(w, h)?;
            self.size = (width, height);
            self.shown.clear();
        }
        let whole = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let mut buffer = self.surface.buffer_mut()?;
        self.shown.push_front(changed);
        self.shown.truncate(FRAMES_KEPT);
        let age = usize::from(buffer.age());
        let mut missing = Damage::default();
        if age == 0 || age > self.shown.len() {
            missing.add(whole, whole);
        } else {
            for damage in self.shown.iter().take(age) {
                for rect in damage.rects() {
                    missing.add(*rect, whole);
                }
            }
        }
        for rect in missing.rects() {
            frame.copy_to(*rect, &mut buffer, width as usize);
            if let Some(composing) = composing {
                composing.copy_to(*rect, &mut buffer, whole);
            }
            if let Some(overlay) = overlay {
                overlay.copy_to(*rect, &mut buffer, whole);
            }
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
        buffer.present_with_damage(&damage)
    }
}

/// The system's part of one paint, from `begin` to `finish`.
pub(in crate::windows_app) struct Paint {
    /// What is redrawn.
    update: Damage,
    /// Whether that is all of the window.
    whole: bool,
    saved: Option<<Dc as Canvas>::Saved>,
}

impl Paint {
    /// Begins a paint. `None`, all done, when nothing waits to be redrawn.
    pub(in crate::windows_app) fn begin(_window: Win) -> Option<Self> {
        let update = host(|host| std::mem::take(&mut host.damage))?;
        (!update.is_empty()).then_some(Self {
            update,
            whole: false,
            saved: None,
        })
    }

    /// What there is to draw on without a backbuffer: nothing that shows.
    pub(in crate::windows_app) fn canvas(&self) -> Dc {
        measuring(None, |canvas| canvas)
    }

    /// Clips `canvas` (the backbuffer's) to what is redrawn: everything, of a
    /// window `whole` in size, or what waited.
    pub(in crate::windows_app) fn clip(&mut self, canvas: Dc, whole: Option<Rect>) -> Rect {
        if let Some(whole) = whole {
            self.whole = true;
            self.update = Damage::default();
            self.update.add(whole, whole);
        }
        self.saved = Some(canvas.save());
        canvas.clip_to(self.update.rects());
        self.update.bounds()
    }

    /// What is being redrawn, when known more exactly than `clip` answers.
    pub(in crate::windows_app) fn update(&self) -> Option<&Damage> {
        (!self.whole).then_some(&self.update)
    }

    /// Undoes `clip`, since a backbuffer outlives the paint, and shows what
    /// was drawn. `moved` is what changed in the backbuffer before it
    /// (scroll_blit.rs).
    pub(in crate::windows_app) fn finish(self, canvas: Dc, _dirty: Rect, moved: Option<Rect>) {
        if let Some(saved) = self.saved {
            canvas.restore(saved);
        }
        host(|host| {
            let whole = host.whole();
            let mut changed = self.update;
            if let Some(moved) = moved {
                changed.add(moved, whole);
            }
            host.window.pre_present_notify();
            let size = (host.width, host.height);
            let shown = host.screen.as_mut().is_some_and(|screen| {
                screen
                    .show(
                        canvas,
                        size,
                        changed,
                        host.composing.as_ref(),
                        host.overlay.as_ref(),
                    )
                    .is_ok()
            });
            if shown {
                host.not_shown = 0;
                return;
            }
            // The buffers are gone (the display server's doing): new ones,
            // and all of it again. Not for ever, should that never work.
            host.not_shown += 1;
            host.screen = Screen::new(&host.window);
            if host.not_shown < TRIES {
                host.redraw(whole);
            } else if host.not_shown == TRIES {
                eprintln!("LightLine: the display server doesn't show the window's contents");
            }
        });
    }
}

/// A surface for a dialog or menu.
pub(super) fn surface(width: i32, height: i32) -> Option<Surface> {
    measuring(None, |like| Surface::new(like, width, height))
}
