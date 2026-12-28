// Short motion (design/layout-smooth-design.html): the side panel and the
// terminal ease open and closed, wheel and Page Up/Down scrolls glide, and a
// button under the mouse, Quick Open and the menus fade in. Each runs on one-shot 16 ms frames that
// stop when it ends, so nothing wakes while idle, and typing is never
// animated. The `animations` setting and Windows' "Show animations" turn all
// of it off.

use super::*;

pub(super) const TERMINAL_TIMER: usize = 25;
pub(super) const SCROLL_TIMER: usize = 26;
pub(super) const HOVER_TIMER: usize = 27;
pub(super) const POPUP_TIMER: usize = 36;
const FRAME_MS: u32 = 16;
/// How long Quick Open and the menus take to fade in.
const POPUP_MS: f32 = 100.0;
/// The popups that fade, as bits.
pub(super) const POPUP_QUICK: u8 = 1;
pub(super) const POPUP_MENU: u8 = 2;
pub(super) const POPUP_CONTEXT: u8 = 4;
/// How long the side panel and the terminal take to open or close.
pub(super) const PANEL_MS: f32 = 120.0;
const HOVER_MS: f32 = 90.0;

/// Fast at first, settling at the end.
pub(super) fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// How much of what's underneath still shows through a popup `ms` after it
// opened. It starts partly visible, so it never feels later than a jump.
fn popup_veil(ms: f32) -> u8 {
    ((1.0 - ease_out(ms / POPUP_MS)) * 0.6 * 255.0) as u8
}

/// Windows' "Show animations in Windows" (Accessibility > Visual effects).
pub(super) fn system_animations() -> bool {
    let mut on: i32 = 1;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut on as *mut i32).cast(),
            0,
        )
    };
    read == 0 || on != 0
}

impl App {
    /// Whether anything may animate.
    pub(super) fn motion(&self) -> bool {
        self.settings.animations && self.system_animations
    }

    /// Called when a frame starts: a popup that wasn't there in the last one
    /// starts fading in. Every place that opens one only sets its state.
    pub(super) fn sync_popup_fade(&mut self, hwnd: Win) {
        let open = if self.quick_open { POPUP_QUICK } else { 0 }
            | if self.menu_bar.is_some() {
                POPUP_MENU
            } else {
                0
            }
            | if self.editor_context.is_some() {
                POPUP_CONTEXT
            } else {
                0
            };
        let new = open & !self.popups_shown;
        self.popups_shown = open;
        if new != 0 && self.motion() {
            self.popup_fade = Some((Instant::now(), new));
            unsafe { SetTimer(hwnd.0, POPUP_TIMER, FRAME_MS, None) };
        } else if self.popup_fade.is_some_and(|(_, which)| which & open == 0) {
            self.finish_popup_fade(hwnd);
        }
    }

    pub(super) fn advance_popup_fade(&mut self, hwnd: Win) {
        match self.popup_fade {
            Some((started, _)) if started.elapsed().as_secs_f32() * 1000.0 < POPUP_MS => unsafe {
                InvalidateRect(hwnd.0, null(), 0);
            },
            _ => self.finish_popup_fade(hwnd),
        }
    }

    /// Shows a fading popup in full at once: its time is up, or a key came.
    pub(super) fn finish_popup_fade(&mut self, hwnd: Win) {
        if self.popup_fade.take().is_some() {
            unsafe {
                KillTimer(hwnd.0, POPUP_TIMER);
                InvalidateRect(hwnd.0, null(), 0);
            }
        }
    }

    /// Runs `draw`, which paints `popup`; while that is fading in, what was
    /// underneath is blended back over it. Elsewhere the two are the same
    /// pixels, so the popup's own rect isn't needed.
    pub(super) fn faded(&self, hdc: Dc, popup: u8, draw: impl FnOnce()) {
        let veil = self
            .popup_fade
            .filter(|(_, which)| which & popup != 0)
            .map(|(started, _)| popup_veil(started.elapsed().as_secs_f32() * 1000.0));
        let Some(veil) = veil else {
            draw();
            return;
        };
        let mut client = RECT::default();
        unsafe { GetClientRect(self.hwnd.0, &mut client) };
        let (width, height) = (client.right, client.bottom);
        let under = Surface::new(hdc.0, width, height);
        if let Some(under) = &under {
            unsafe { BitBlt(under.dc, 0, 0, width, height, hdc.0, 0, 0, SRCCOPY) };
        }
        draw();
        if let Some(under) = &under {
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: veil,
                AlphaFormat: 0,
            };
            unsafe {
                AlphaBlend(
                    hdc.0, 0, 0, width, height, under.dc, 0, 0, width, height, blend,
                )
            };
        }
    }

    /// The terminal panel's height on screen, in pixels: while it eases,
    /// what the animation has reached.
    pub(super) fn terminal_panel(&self) -> i32 {
        if self.terminal_anim.is_some() {
            self.scale(self.terminal_shown)
        } else if self.terminal_visible {
            self.scale(self.terminal_height)
        } else {
            0
        }
    }

    /// Called when a frame starts: the terminal was shown or hidden since
    /// the last one, so it starts easing there. Every place that shows or
    /// hides it only sets `terminal_visible`.
    pub(super) fn sync_terminal_motion(&mut self, hwnd: Win) {
        if self.terminal_visible == self.terminal_was_visible {
            return;
        }
        self.terminal_was_visible = self.terminal_visible;
        if !self.motion() || self.welcome {
            self.terminal_anim = None;
            unsafe { KillTimer(hwnd.0, TERMINAL_TIMER) };
            return;
        }
        let from = if self.terminal_anim.is_some() {
            self.terminal_shown
        } else if self.terminal_visible {
            0
        } else {
            self.terminal_height
        };
        self.terminal_shown = from;
        self.terminal_anim = Some((Instant::now(), from));
        unsafe { SetTimer(hwnd.0, TERMINAL_TIMER, FRAME_MS, None) };
    }

    pub(super) fn advance_terminal(&mut self, hwnd: Win) {
        let Some((started, from)) = self.terminal_anim else {
            unsafe { KillTimer(hwnd.0, TERMINAL_TIMER) };
            return;
        };
        let target = if self.terminal_visible {
            self.terminal_height
        } else {
            0
        };
        let t = started.elapsed().as_secs_f32() * 1000.0 / PANEL_MS;
        self.terminal_shown = from + ((target - from) as f32 * ease_out(t)).round() as i32;
        if t >= 1.0 {
            self.terminal_anim = None;
            unsafe { KillTimer(hwnd.0, TERMINAL_TIMER) };
        }
        // The code panes and the panel share what moved: everything between
        // the tabs and the status bar.
        let mut client = RECT::default();
        unsafe { GetClientRect(hwnd.0, &mut client) };
        let area = RECT {
            left: self.editor_left(),
            top: self.editor_top(),
            right: client.right,
            bottom: client.bottom - self.scale(STATUS),
        };
        unsafe { InvalidateRect(hwnd.0, &area, 0) };
    }

    /// A wheel notch or a page: scrolls `pane` by `rows` screen rows,
    /// gliding there when smooth scrolling is on. The first row moves at
    /// once, so it never feels later than a jump.
    pub(super) fn glide_scroll(&mut self, hwnd: Win, pane: usize, rows: isize) {
        if rows == 0 {
            return;
        }
        if !(self.settings.smooth_scrolling && self.motion()) {
            self.stop_glide(hwnd);
            self.wheel_scroll(hwnd, pane, rows);
            return;
        }
        // Notches the same way add up; turning back starts over.
        let pending = match self.scroll_glide {
            Some((glide_pane, left)) if glide_pane == pane && left.signum() == rows.signum() => {
                left + rows
            }
            _ => rows,
        };
        self.scroll_glide = Some((pane, pending));
        self.advance_glide(hwnd);
    }

    /// One frame of a glide: a third of what's left, at least a row.
    pub(super) fn advance_glide(&mut self, hwnd: Win) {
        let Some((pane, pending)) = self.scroll_glide else {
            unsafe { KillTimer(hwnd.0, SCROLL_TIMER) };
            return;
        };
        let step = (pending.abs() + 2) / 3 * pending.signum();
        let moved = self.wheel_scroll(hwnd, pane, step);
        let left = pending - step;
        if left == 0 || moved != step {
            self.stop_glide(hwnd);
        } else {
            self.scroll_glide = Some((pane, left));
            unsafe { SetTimer(hwnd.0, SCROLL_TIMER, FRAME_MS, None) };
        }
    }

    /// Page Up/Down moved the focused pane's view from `before`: it glides
    /// there instead of jumping.
    pub(super) fn glide_from(&mut self, hwnd: Win, before: (usize, usize)) {
        let pane = self.focused_pane;
        let after = self.view_top(hwnd, pane);
        if after == before || !(self.settings.smooth_scrolling && self.motion()) {
            return;
        }
        let direction = if after > before { 1 } else { -1 };
        let limit = self.visible_lines(hwnd) as isize * 2 + 2;
        let (mut top, mut rows) = (before, 0isize);
        while top != after && rows.abs() < limit {
            let next = self.step_rows(hwnd, pane, top, direction);
            if next == top {
                break;
            }
            top = next;
            rows += direction;
        }
        // Not reached in rows (it shouldn't happen): keep the jump.
        if top != after {
            return;
        }
        self.set_view_top(before);
        self.glide_scroll(hwnd, pane, rows);
    }

    /// Ends a glide where it is: a key, a click or a jump takes over.
    pub(super) fn stop_glide(&mut self, hwnd: Win) {
        if self.scroll_glide.take().is_some() {
            unsafe { KillTimer(hwnd.0, SCROLL_TIMER) };
        }
    }

    /// How far the hovered button has faded in, 0 to 1.
    pub(super) fn hot_level(&self) -> f32 {
        if !self.motion() {
            return 1.0;
        }
        (self.hot_since.elapsed().as_secs_f32() * 1000.0 / HOVER_MS).min(1.0)
    }

    /// The mouse moved onto a button: its highlight fades in.
    pub(super) fn start_hot_fade(&mut self, hwnd: Win) {
        self.hot_since = Instant::now();
        if self.hot.is_some() && self.motion() {
            unsafe { SetTimer(hwnd.0, HOVER_TIMER, FRAME_MS, None) };
        }
    }

    pub(super) fn advance_hot_fade(&mut self, hwnd: Win) {
        self.invalidate_hot(hwnd);
        if self.hot.is_none() || self.hot_level() >= 1.0 {
            unsafe { KillTimer(hwnd.0, HOVER_TIMER) };
        }
    }

    /// `color` faded in from `base` as far as the hover has gone.
    pub(super) fn hot_color(&self, base: u32, color: u32) -> u32 {
        super::render::blend(base, color, self.hot_level())
    }
}

#[cfg(test)]
mod tests {
    use super::{POPUP_MS, ease_out, popup_veil};

    #[test]
    fn a_popup_starts_partly_visible_and_ends_clear() {
        assert_eq!(popup_veil(0.0), 153);
        assert!(popup_veil(POPUP_MS / 2.0) < 40);
        assert_eq!(popup_veil(POPUP_MS), 0);
    }

    #[test]
    fn easing_starts_and_ends_in_place() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.5) > 0.5);
    }
}
