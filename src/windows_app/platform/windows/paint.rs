//! Surfaces to draw on, what waits to be redrawn, and the system's part of a
//! paint: a device context with a bitmap, the update region, and
//! BeginPaint to EndPaint.

use super::canvas::GdiCanvas;
use super::sys::*;
use crate::windows_app::*;

/// Pixels in memory: the backbuffer, and pictures of it for the crossfades.
pub(in crate::windows_app) struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Surface {
    /// A surface with the pixel format of `like`, `None` without a size.
    pub(in crate::windows_app) fn new(like: Dc, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(like.0);
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(like.0, width, height);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                previous,
                width,
                height,
            })
        }
    }

    pub(in crate::windows_app) fn canvas(&self) -> Dc {
        GdiCanvas(self.dc)
    }

    pub(in crate::windows_app) fn width(&self) -> i32 {
        self.width
    }

    pub(in crate::windows_app) fn height(&self) -> i32 {
        self.height
    }

    /// Moves what is `shift` above `to` into it (below, for a negative one),
    /// as a scroll does.
    pub(in crate::windows_app) fn move_rows(&self, to: Rect, shift: i32) {
        self.copy_from(
            self.canvas(),
            Rect {
                top: to.top - shift,
                bottom: to.bottom - shift,
                ..to
            },
            (to.left, to.top),
        );
    }

    /// Copies `area` of another canvas so its top left lands on `to`.
    pub(in crate::windows_app) fn copy_from(&self, source: Dc, area: Rect, to: (i32, i32)) {
        copy(self.dc, to, source.0, area);
    }

    /// Its pixels, 0x00RRGGBB with anything in the top byte.
    #[cfg(debug_assertions)]
    pub(in crate::windows_app) fn pixels(&self) -> Option<Vec<u32>> {
        let mut pixels = vec![0u32; (self.width * self.height) as usize];
        let size = (pixels.len() * 4) as i32;
        let read = unsafe { GetBitmapBits(self.bitmap, size, pixels.as_mut_ptr().cast()) };
        (read == size).then_some(pixels)
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn copy(target: HDC, (x, y): (i32, i32), source: HDC, area: Rect) {
    unsafe {
        BitBlt(
            target,
            x,
            y,
            area.right - area.left,
            area.bottom - area.top,
            source,
            area.left,
            area.top,
            SRCCOPY,
        )
    };
}

/// A part of the window, of any shape: what waits to be redrawn.
pub(in crate::windows_app) struct Damage {
    region: HRGN,
    /// What the system last said it is: ERROR, NULLREGION (empty) or more.
    kind: i32,
}

impl Damage {
    pub(in crate::windows_app) fn is_empty(&self) -> bool {
        self.kind <= NULLREGION
    }

    /// Whether all of it lies inside `areas`.
    pub(in crate::windows_app) fn within(&self, areas: &[Rect]) -> bool {
        unsafe {
            let allowed = CreateRectRgn(0, 0, 0, 0);
            let outside = CreateRectRgn(0, 0, 0, 0);
            if allowed.is_null() || outside.is_null() {
                DeleteObject(allowed);
                DeleteObject(outside);
                return false;
            }
            for area in areas {
                let part = CreateRectRgnIndirect(area.win32());
                CombineRgn(allowed, allowed, part, RGN_OR);
                DeleteObject(part);
            }
            let left_over = CombineRgn(outside, self.region, allowed, RGN_DIFF);
            DeleteObject(allowed);
            DeleteObject(outside);
            left_over == NULLREGION
        }
    }

    /// Only what of it lies in `area`, moved down by `shift` and still in
    /// it. False, unchanged, when the system has no room for that.
    pub(in crate::windows_app) fn scroll(&mut self, area: Rect, shift: i32) -> bool {
        unsafe {
            let within = CreateRectRgnIndirect(area.win32());
            if within.is_null() {
                return false;
            }
            CombineRgn(self.region, self.region, within, RGN_AND);
            OffsetRgn(self.region, 0, shift);
            self.kind = CombineRgn(self.region, self.region, within, RGN_AND);
            DeleteObject(within);
        }
        true
    }
}

impl Drop for Damage {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.region) };
    }
}

impl Win {
    /// What waits to be redrawn. `None` when the system can't say.
    pub(in crate::windows_app) fn waiting(self) -> Option<Damage> {
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            if region.is_null() {
                return None;
            }
            let kind = GetUpdateRgn(self.0, region, 0);
            Some(Damage { region, kind })
        }
    }

    /// Paints `damage` at the next paint, with what already waits.
    pub(in crate::windows_app) fn invalidate_damage(self, damage: &Damage) {
        unsafe { InvalidateRgn(self.0, damage.region, 0) };
    }

    /// Forgets what waits to be redrawn.
    pub(in crate::windows_app) fn forget_waiting(self) {
        unsafe { ValidateRect(self.0, null()) };
    }
}

/// The system's part of one paint, from `begin` to `finish`.
pub(in crate::windows_app) struct Paint {
    window: Win,
    dc: HDC,
    info: PAINTSTRUCT,
    /// The update region itself, if known.
    update: Option<Damage>,
    /// The backbuffer's state before `clip`.
    saved: i32,
}

impl Paint {
    /// Begins a paint. `None`, all done, when nothing waits to be redrawn:
    /// the whole frame's logic would run only to be clipped away.
    pub(in crate::windows_app) fn begin(window: Win) -> Option<Self> {
        // Read before BeginPaint, which forgets it.
        let update = window.waiting();
        let mut info = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(window.0, &mut info) };
        if update
            .as_ref()
            .is_some_and(|update| update.kind == NULLREGION)
        {
            unsafe { EndPaint(window.0, &info) };
            return None;
        }
        Some(Self {
            window,
            dc,
            info,
            update: update.filter(|update| !update.is_empty()),
            saved: 0,
        })
    }

    /// The window itself, to draw on without a backbuffer.
    pub(in crate::windows_app) fn canvas(&self) -> Dc {
        GdiCanvas(self.dc)
    }

    /// Clips `canvas` (the backbuffer's) to what is redrawn and makes it
    /// ready: everything, of a window `whole` in size, or what waited. It's
    /// clipped to the update region itself, not its bounding box: typing
    /// redraws the editor and the status bar, whose box would cover nearly
    /// the whole window.
    pub(in crate::windows_app) fn clip(&mut self, canvas: Dc, whole: Option<Rect>) -> Rect {
        let dirty = whole.unwrap_or_else(|| Rect::from(self.info.rcPaint));
        if whole.is_some() {
            self.update = None;
        }
        unsafe {
            self.saved = SaveDC(canvas.0);
            match &self.update {
                Some(update) => {
                    SelectClipRgn(canvas.0, update.region);
                }
                None => {
                    IntersectClipRect(canvas.0, dirty.left, dirty.top, dirty.right, dirty.bottom);
                }
            }
            SetBkMode(canvas.0, TRANSPARENT as i32);
        }
        dirty
    }

    /// What is being redrawn, when known more exactly than `clip` answers.
    pub(in crate::windows_app) fn update(&self) -> Option<&Damage> {
        self.update.as_ref()
    }

    /// Undoes `clip`, since a backbuffer outlives the paint, shows what was
    /// drawn in `dirty`, and ends the paint. `moved` is what changed in the
    /// backbuffer before it (scroll_blit.rs).
    pub(in crate::windows_app) fn finish(self, canvas: Dc, dirty: Rect, moved: Option<Rect>) {
        unsafe { RestoreDC(canvas.0, self.saved) };
        if canvas.0 != self.dc {
            match moved {
                // BeginPaint's DC draws only inside the update region, which
                // leaves out most of the moved rows. A window DC copies them
                // and what was drawn in one go: copying each separately sent
                // most of the pane twice.
                Some(moved) => {
                    let both = Rect {
                        left: dirty.left.min(moved.left),
                        top: dirty.top.min(moved.top),
                        right: dirty.right.max(moved.right),
                        bottom: dirty.bottom.max(moved.bottom),
                    };
                    let screen = unsafe { GetDC(self.window.0) };
                    copy(screen, (both.left, both.top), canvas.0, both);
                    unsafe { ReleaseDC(self.window.0, screen) };
                }
                None => copy(self.dc, (dirty.left, dirty.top), canvas.0, dirty),
            }
        }
        unsafe { EndPaint(self.window.0, &self.info) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn damage(areas: &[Rect]) -> Damage {
        let mut damage = Damage {
            region: unsafe { CreateRectRgn(0, 0, 0, 0) },
            kind: NULLREGION,
        };
        for area in areas {
            unsafe {
                let part = CreateRectRgnIndirect(area.win32());
                damage.kind = CombineRgn(damage.region, damage.region, part, RGN_OR);
                DeleteObject(part);
            }
        }
        damage
    }

    #[test]
    fn damage_is_within_areas_that_cover_it_together() {
        let typed = damage(&[rect(10, 10, 50, 20), rect(0, 90, 100, 100)]);
        assert!(typed.within(&[rect(10, 0, 50, 50), rect(0, 90, 100, 100)]));
        assert!(typed.within(&[
            rect(0, 0, 30, 50),
            rect(30, 0, 60, 50),
            rect(0, 90, 100, 100)
        ]));
        assert!(!typed.within(&[rect(10, 0, 50, 50)]));
        assert!(!typed.within(&[rect(10, 0, 49, 50), rect(0, 90, 100, 100)]));
    }

    #[test]
    fn scrolled_damage_stays_in_its_area() {
        let pane = rect(0, 0, 100, 100);
        let mut row = damage(&[rect(0, 40, 200, 60)]);
        assert!(row.scroll(pane, -20));
        assert!(!row.is_empty());
        assert!(row.within(&[rect(0, 20, 100, 40)]));
        assert!(!row.within(&[rect(0, 21, 100, 40)]));
        assert!(row.scroll(pane, -100));
        assert!(row.is_empty());
        // What was outside doesn't scroll in.
        let mut below = damage(&[rect(0, 100, 100, 120)]);
        assert!(below.scroll(pane, -20));
        assert!(below.is_empty());
    }

    #[test]
    fn moved_rows_land_where_they_should() {
        measuring(None, |screen| {
            let surface = Surface::new(screen, 4, 6).expect("a surface");
            surface.canvas().fill(rect(0, 0, 4, 6), 0);
            surface.canvas().fill(rect(0, 4, 4, 5), 0xffffff);
            surface.move_rows(rect(1, 0, 4, 4), -2);
            let pixel = |x, y| unsafe { GetPixel(surface.canvas().0, x, y) };
            assert_eq!(pixel(1, 2), 0xffffff);
            assert_eq!(pixel(0, 2), 0, "left of the moved part");
            assert_eq!(pixel(1, 4), 0xffffff, "what it came from stays");
            assert!(Surface::new(screen, 0, 6).is_none());
        });
    }
}
