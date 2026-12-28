//! Showing a frame: what changed in LightLine's backbuffer is copied into the
//! window's own buffer, with a dialog or menu over it, and handed to the
//! system.

use super::composing::Composing;
use super::damage::Damage;
use super::overlay::Overlay;
use super::screen::Screen;
use super::win::{Win, host};
use crate::windows_app::platform::{Dc, Surface, measuring};
use lightline::canvas::Canvas;
use lightline::geometry::Rect;

/// How often a frame that can't be shown is tried again at once.
const TRIES: u32 = 5;

/// What a frame is made of: LightLine's backbuffer, with what lies over it.
pub(super) struct Layers<'a> {
    pub(super) frame: Dc,
    pub(super) composing: Option<&'a Composing>,
    pub(super) overlay: Option<&'a Overlay>,
}

impl Layers<'_> {
    /// Copies `area` of a window `whole` in size into `target`, whose rows
    /// are `stride` pixels long.
    pub(super) fn copy_to(&self, area: Rect, target: &mut [u32], stride: usize, whole: Rect) {
        self.frame.copy_to(area, target, stride);
        if let Some(composing) = self.composing {
            composing.copy_to(area, target, stride, whole);
        }
        if let Some(overlay) = self.overlay {
            overlay.copy_to(area, target, stride, whole);
        }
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
            let layers = Layers {
                frame: canvas,
                composing: host.composing.as_ref(),
                overlay: host.overlay.as_ref(),
            };
            let shown = host
                .screen
                .as_mut()
                .and_then(|screen| screen.show(&layers, whole, changed))
                .is_some();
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
