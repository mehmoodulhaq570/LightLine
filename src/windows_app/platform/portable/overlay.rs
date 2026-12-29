//! What is shown over the window until it's answered: one of LightLine's
//! dialogs, or a popup menu. It has pixels of its own, copied over the
//! frame's when that is shown, so the backbuffer keeps only what `App` drew.

use super::present::surface;
use crate::windows_app::dialog::Dialog;
use crate::windows_app::keys::*;
use crate::windows_app::platform::{
    Canvas, Face, FontHandle, MenuItem, MenuPlace, Popup, Surface, free_font, make_font, measuring,
};
use crate::windows_app::theme::themed;
use crate::windows_app::{rgb, scaled};
use lightline::geometry::{Point, Rect};

pub(super) struct Overlay {
    kind: Kind,
    /// Where it is in the window.
    pub(super) rect: Rect,
    pixels: Surface,
    /// Where the mouse holds the dialog by its title, from its corner.
    held: Option<Point>,
}

enum Kind {
    Dialog(Dialog),
    Menu(Menu),
}

/// What an event did to an overlay.
pub(super) enum Did {
    /// Nothing that shows.
    Nothing,
    /// It looks different, or has moved: redrawn, with `Rect` where it was.
    Changed(Rect),
    /// It's answered: a dialog's button, or a menu item's id (0 for none).
    Answered(isize),
}

impl Overlay {
    /// `dialog` in the middle of `window`. None without pixels for it.
    pub(super) fn dialog(dialog: Dialog, window: Rect) -> Option<Self> {
        let (width, height) = dialog.size();
        let left = middle(window.right, width);
        let top = middle(window.bottom, height);
        Self::new(Kind::Dialog(dialog), (left, top), (width, height))
    }

    /// The menu `popup`, kept inside `window`.
    pub(super) fn menu(popup: Popup, window: Rect, dpi: u32) -> Option<Self> {
        let (x, y, place) = (popup.x, popup.y, popup.place);
        let menu = Menu::new(popup.items, window.bottom, dpi);
        let (width, height) = menu.size;
        let top = if place == MenuPlace::Above {
            y - height
        } else {
            y
        };
        let at = (
            x.min(window.right - width).max(0),
            top.min(window.bottom - height).max(0),
        );
        Self::new(Kind::Menu(menu), at, (width, height))
    }

    fn new(kind: Kind, (left, top): (i32, i32), (width, height): (i32, i32)) -> Option<Self> {
        let overlay = Self {
            kind,
            rect: Rect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            pixels: surface(width, height)?,
            held: None,
        };
        overlay.draw();
        Some(overlay)
    }

    pub(super) fn is_menu(&self) -> bool {
        matches!(self.kind, Kind::Menu(_))
    }

    /// After the window's size or scale changed, or the fonts: a dialog laid
    /// out anew in the middle. None for a menu, whose place meant something
    /// in the window as it was.
    pub(super) fn laid_out_again(&self, window: Rect, dpi: u32) -> Option<Self> {
        match &self.kind {
            Kind::Dialog(dialog) => Self::dialog(dialog.laid_out_again(dpi), window),
            Kind::Menu(_) => None,
        }
    }

    fn draw(&self) {
        match &self.kind {
            Kind::Dialog(dialog) => dialog.paint(self.pixels.canvas()),
            Kind::Menu(menu) => menu.paint(self.pixels.canvas()),
        }
    }

    /// Copies what of it lies in `area` of the window into `target`, the
    /// pixels of all of `window`.
    pub(super) fn copy_to(&self, area: Rect, target: &mut [u32], stride: usize, window: Rect) {
        copy_over(&self.pixels, self.rect, area, (target, stride), window);
    }

    fn redrawn(&self) -> Did {
        self.draw();
        Did::Changed(self.rect)
    }

    fn inside(&self, point: Point) -> Point {
        Point {
            x: point.x - self.rect.left,
            y: point.y - self.rect.top,
        }
    }

    fn holds(&self, point: Point) -> bool {
        point.x >= self.rect.left
            && point.x < self.rect.right
            && point.y >= self.rect.top
            && point.y < self.rect.bottom
    }

    /// The mouse is at `point` of a window `window` in size.
    pub(super) fn mouse_at(&mut self, point: Point, window: Rect) -> Did {
        if let Some(held) = self.held {
            let was = self.rect;
            let (width, height) = (was.right - was.left, was.bottom - was.top);
            let left = kept_inside(point.x - held.x, window.right, width);
            let top = kept_inside(point.y - held.y, window.bottom, height);
            self.rect = Rect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            };
            return Did::Changed(was);
        }
        let at = self.holds(point).then(|| self.inside(point));
        let changed = match &mut self.kind {
            Kind::Dialog(dialog) => dialog.mouse_at(at),
            Kind::Menu(menu) => menu.mouse_at(at),
        };
        if changed {
            self.redrawn()
        } else {
            Did::Nothing
        }
    }

    pub(super) fn press(&mut self, point: Point) -> Did {
        let at = self.inside(point);
        let holds = self.holds(point);
        match &mut self.kind {
            Kind::Dialog(dialog) if holds => {
                if dialog.drags(at) {
                    self.held = Some(at);
                    return Did::Nothing;
                }
                dialog.press(at);
                self.redrawn()
            }
            // A dialog wants an answer; a menu goes when the mouse is
            // pressed beside it.
            Kind::Menu(_) if !holds => Did::Answered(0),
            _ => Did::Nothing,
        }
    }

    pub(super) fn release(&mut self, point: Point) -> Did {
        self.held = None;
        let at = self.inside(point);
        let holds = self.holds(point);
        let answer = match &mut self.kind {
            Kind::Dialog(dialog) => dialog.release(at),
            Kind::Menu(menu) => holds.then(|| menu.chosen_at(at)).flatten(),
        };
        match answer {
            Some(answer) => Did::Answered(answer),
            None => self.redrawn(),
        }
    }

    pub(super) fn key(&mut self, key: u32, shift: bool) -> Did {
        let answer = match &mut self.kind {
            Kind::Dialog(dialog) => dialog.key(key, shift),
            Kind::Menu(menu) => menu.key(key),
        };
        match answer {
            Some(answer) => Did::Answered(answer),
            None => self.redrawn(),
        }
    }

    /// The wheel turned: down for a positive `rows`.
    pub(super) fn wheel(&mut self, rows: i32) -> Did {
        let Kind::Menu(menu) = &mut self.kind else {
            return Did::Nothing;
        };
        if menu.scroll(rows) {
            self.redrawn()
        } else {
            Did::Nothing
        }
    }

    /// The window was asked to close: the answer that closes this.
    pub(super) fn cancelled(&self) -> isize {
        match &self.kind {
            Kind::Dialog(dialog) => dialog.cancelled(),
            Kind::Menu(_) => 0,
        }
    }
}

/// Copies what of `pixels`, shown at `rect`, lies in `area` of the window
/// into `target`, the pixels of all of `window`, in rows `stride` long.
pub(super) fn copy_over(
    pixels: &Surface,
    rect: Rect,
    area: Rect,
    (target, stride): (&mut [u32], usize),
    window: Rect,
) {
    let left = area.left.max(rect.left).max(0);
    let right = area.right.min(rect.right).min(window.right);
    let top = area.top.max(rect.top).max(0);
    let bottom = area.bottom.min(rect.bottom).min(window.bottom);
    if left >= right || top >= bottom {
        return;
    }
    let part = Rect {
        left: left - rect.left,
        top: top - rect.top,
        right: right - rect.left,
        bottom: bottom - rect.top,
    };
    pixels
        .canvas()
        .copy_part_to(part, target, stride, (left, top));
}

/// Where something `size` long begins in the middle of `room`. What doesn't
/// fit ends where the room does: a dialog's buttons are at its end.
fn middle(room: i32, size: i32) -> i32 {
    let free = room - size;
    if free < 0 { free } else { free / 2 }
}

/// `at`, so that something `size` long stays in `room`, or fills it when it
/// is longer.
fn kept_inside(at: i32, room: i32, size: i32) -> i32 {
    let free = room - size;
    at.clamp(free.min(0), free.max(0))
}

/// A popup menu, laid out from (0, 0).
struct Menu {
    items: Vec<MenuItem>,
    font: FontHandle,
    dpi: u32,
    size: (i32, i32),
    /// How tall all the items are; more than fits in the window scrolls.
    full_height: i32,
    /// How far it's scrolled, in pixels.
    scrolled: i32,
    hot: Option<usize>,
}

const MENU_BG: u32 = rgb(20, 33, 55);
const MENU_EDGE: u32 = rgb(48, 68, 100);
const MENU_HOT: u32 = rgb(41, 60, 93);
const MENU_TEXT: u32 = rgb(226, 234, 248);
const MENU_NOTE: u32 = rgb(136, 156, 188);

impl Menu {
    fn new(items: Vec<MenuItem>, room: i32, dpi: u32) -> Self {
        let font = make_font(Face::Ui, scaled(13, dpi, 100), 400, false);
        let widest = measuring(Some(font), |canvas| {
            items
                .iter()
                .map(|item| match item {
                    MenuItem::Command { label, .. } | MenuItem::Note(label) => {
                        canvas.measure(None, label).0
                    }
                    MenuItem::Separator => 0,
                })
                .max()
                .unwrap_or(0)
        });
        let mut menu = Self {
            items,
            font,
            dpi,
            size: (0, 0),
            full_height: 0,
            scrolled: 0,
            hot: None,
        };
        let margins = menu.scale(28) + menu.scale(24);
        let heights: i32 = menu.items.iter().map(|item| menu.height_of(item)).sum();
        menu.full_height = heights + menu.scale(4) * 2;
        menu.size = (
            (widest + margins).max(menu.scale(160)),
            menu.full_height.min(room.max(menu.scale(40))),
        );
        menu
    }

    fn scale(&self, pixels: i32) -> i32 {
        scaled(pixels, self.dpi, 100)
    }

    fn height_of(&self, item: &MenuItem) -> i32 {
        self.scale(match item {
            MenuItem::Separator => 9,
            _ => 26,
        })
    }

    /// Each item's place, as scrolled.
    fn rows(&self) -> impl Iterator<Item = (usize, &MenuItem, Rect)> {
        let mut top = self.scale(4) - self.scrolled;
        self.items.iter().enumerate().map(move |(index, item)| {
            let rect = Rect {
                left: 1,
                top,
                right: self.size.0 - 1,
                bottom: top + self.height_of(item),
            };
            top = rect.bottom;
            (index, item, rect)
        })
    }

    fn item_at(&self, point: Point) -> Option<usize> {
        self.rows()
            .find(|(_, item, rect)| {
                matches!(item, MenuItem::Command { .. })
                    && point.y >= rect.top
                    && point.y < rect.bottom
            })
            .map(|(index, ..)| index)
    }

    fn mouse_at(&mut self, point: Option<Point>) -> bool {
        let hot = point.and_then(|point| self.item_at(point));
        std::mem::replace(&mut self.hot, hot) != hot
    }

    fn chosen(&self, index: usize) -> Option<isize> {
        match self.items.get(index) {
            Some(MenuItem::Command { id, .. }) => Some(*id as isize),
            _ => None,
        }
    }

    fn chosen_at(&self, point: Point) -> Option<isize> {
        self.chosen(self.item_at(point)?)
    }

    fn key(&mut self, key: u32) -> Option<isize> {
        let commands: Vec<usize> = (0..self.items.len())
            .filter(|index| self.chosen(*index).is_some())
            .collect();
        let at = self
            .hot
            .and_then(|hot| commands.iter().position(|index| *index == hot));
        let last = commands.len().checked_sub(1);
        let next = match key as u16 {
            VK_ESCAPE => return Some(0),
            VK_RETURN | VK_SPACE => return self.chosen(self.hot?),
            VK_DOWN => at.map_or(Some(0), |at| {
                Some(if Some(at) == last { 0 } else { at + 1 })
            }),
            VK_UP => at.map_or(last, |at| at.checked_sub(1).or(last)),
            VK_HOME => Some(0),
            VK_END => last,
            _ => return None,
        };
        self.hot = next.and_then(|next| commands.get(next).copied());
        self.keep_hot_visible();
        None
    }

    fn keep_hot_visible(&mut self) {
        let Some(hot) = self.hot else { return };
        let Some((_, _, rect)) = self.rows().nth(hot) else {
            return;
        };
        let margin = self.scale(4);
        if rect.top < margin {
            self.scroll_by(rect.top - margin);
        } else if rect.bottom > self.size.1 - margin {
            self.scroll_by(rect.bottom - (self.size.1 - margin));
        }
    }

    fn scroll_by(&mut self, pixels: i32) -> bool {
        let most = (self.full_height - self.size.1).max(0);
        let scrolled = (self.scrolled + pixels).clamp(0, most);
        std::mem::replace(&mut self.scrolled, scrolled) != scrolled
    }

    fn scroll(&mut self, rows: i32) -> bool {
        self.scroll_by(rows * self.scale(26))
    }

    fn paint(&self, canvas: impl Canvas<Font = FontHandle>) {
        let (width, height) = self.size;
        let whole = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        canvas.fill(whole, themed(MENU_BG));
        for (index, item, rect) in self.rows() {
            let (label, color) = match item {
                MenuItem::Separator => {
                    let middle = (rect.top + rect.bottom) / 2;
                    let line = Rect {
                        left: self.scale(8),
                        top: middle,
                        right: width - self.scale(8),
                        bottom: middle + 1,
                    };
                    canvas.fill(line, themed(MENU_EDGE));
                    continue;
                }
                MenuItem::Note(label) => (label, MENU_NOTE),
                MenuItem::Command { label, checked, .. } => {
                    if self.hot == Some(index) {
                        canvas.fill(rect, themed(MENU_HOT));
                    }
                    if *checked {
                        let middle = (rect.top + rect.bottom) / 2;
                        let x = self.scale(10);
                        let s = |pixels| self.scale(pixels);
                        canvas.polyline(
                            &[
                                (x, middle),
                                (x + s(3), middle + s(3)),
                                (x + s(9), middle - s(4)),
                            ],
                            themed(MENU_TEXT),
                            s(1).max(1),
                        );
                    }
                    (label, MENU_TEXT)
                }
            };
            let (_, text_height) = canvas.measure(Some(self.font), label);
            canvas.text(
                self.scale(28),
                (rect.top + rect.bottom - text_height) / 2,
                Some(self.font),
                themed(color),
                label,
                whole,
            );
        }
        canvas.stroke_rect(whole, themed(MENU_EDGE), 1);
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        free_font(self.font);
    }
}

#[cfg(test)]
mod tests {
    use super::{kept_inside, middle};

    #[test]
    fn a_dialog_wider_than_the_window_shows_its_buttons() {
        assert_eq!(middle(1000, 440), 280);
        assert_eq!(middle(400, 440), -40);
        assert_eq!(kept_inside(700, 1000, 440), 560);
        assert_eq!(kept_inside(-5, 1000, 440), 0);
        // Dragged, all of it can be seen.
        assert_eq!(kept_inside(20, 400, 440), 0);
        assert_eq!(kept_inside(-100, 400, 440), -40);
    }
}
