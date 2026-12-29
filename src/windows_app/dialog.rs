//! LightLine's own dialogs: what one says, how it looks, and what the mouse
//! and keys do in it. Showing it is the platform's part: a window of its own
//! on Windows (`Win::show_dialog`). `App::ask` (ask.rs) is how to ask.

use super::*;

// Button result codes (kept aligned with the classic MessageBox IDs).
pub(super) const DLG_OK: isize = 1;
pub(super) const DLG_CANCEL: isize = 2;
pub(super) const DLG_YES: isize = 6;
pub(super) const DLG_NO: isize = 7;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogIcon {
    Question,
    Error,
    Info,
}

impl DialogIcon {
    // A dialog doesn't know App or its theme, so this is the fixed value of
    // Theme::default_dark().blue.
    fn tint(self) -> u32 {
        match self {
            DialogIcon::Question | DialogIcon::Info => ui(56, 189, 248),
            DialogIcon::Error => ui(205, 79, 79),
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            DialogIcon::Question => "?",
            DialogIcon::Error => "!",
            DialogIcon::Info => "i",
        }
    }
}

pub(super) struct DialogButton {
    pub label: &'static str,
    pub id: isize,
    pub is_default: bool,
    pub is_cancel: bool,
}

pub(super) const BTN_OK: DialogButton = DialogButton {
    label: "OK",
    id: DLG_OK,
    is_default: true,
    is_cancel: false,
};

pub(super) const BTN_CANCEL: DialogButton = DialogButton {
    label: "Cancel",
    id: DLG_CANCEL,
    is_default: false,
    is_cancel: true,
};

pub(super) const BTN_DELETE: DialogButton = DialogButton {
    label: "Delete",
    id: DLG_OK,
    is_default: true,
    is_cancel: false,
};

/// Yes, No and Cancel, for "Save changes?".
pub(super) const YES_NO_CANCEL: [DialogButton; 3] = [
    DialogButton {
        label: "Yes",
        id: DLG_YES,
        is_default: true,
        is_cancel: false,
    },
    DialogButton {
        label: "No",
        id: DLG_NO,
        is_default: false,
        is_cancel: false,
    },
    DialogButton {
        label: "Cancel",
        id: DLG_CANCEL,
        is_default: false,
        is_cancel: true,
    },
];

// Dialog surface colors, tuned for the dark workbench.
const DLG_BG: u32 = rgb(15, 25, 41);
const DLG_HEADER: u32 = rgb(20, 33, 55);
const DLG_BORDER: u32 = rgb(48, 68, 100);
// Same tradeoff as DialogIcon::tint above: a module-level const can't read
// `self.theme` at all, so this stays the fixed default value.
const DLG_ACCENT: u32 = rgb(56, 189, 248);
// Likewise Theme::default_dark()'s text and muted colors.
const DLG_TEXT: u32 = rgb(226, 234, 248);
const DLG_MUTED: u32 = rgb(136, 156, 188);
const DLG_BTN: u32 = rgb(31, 47, 74);
const DLG_BTN_HOVER: u32 = rgb(41, 60, 93);
const DLG_BTN_PRESSED: u32 = rgb(24, 37, 60);
const DLG_BTN_PRIMARY: u32 = rgb(52, 96, 168);
const DLG_BTN_PRIMARY_HOVER: u32 = rgb(64, 116, 200);

struct Item {
    label: &'static str,
    id: isize,
    rect: Rect,
}

/// What the mouse can be over.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Button(usize),
    /// The cross in the title.
    Close,
}

/// One dialog, laid out from (0, 0).
pub(super) struct Dialog {
    title: String,
    /// As it was given, to lay it out again.
    #[cfg(not(windows))]
    asked: String,
    message: String,
    icon: DialogIcon,
    buttons: Vec<Item>,
    default_index: usize,
    /// What closing it answers.
    cancelled: isize,
    focus: usize,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    font: FontHandle,
    title_font: FontHandle,
    dpi: u32,
    header_height: i32,
    width: i32,
    height: i32,
    icon_rect: Rect,
    text_rect: Rect,
    close_rect: Rect,
}

impl Dialog {
    fn new(
        dpi: u32,
        title: &str,
        message: &str,
        icon: DialogIcon,
        buttons: &[DialogButton],
    ) -> Self {
        let s = |pixels| scaled(pixels, dpi, 100);
        let font = make_font(Face::Ui, s(14), 400, false);
        let title_font = make_font(Face::UiSemibold, s(15), 600, false);

        let pad = s(24);
        let header_height = s(46);
        let icon_size = s(38);
        let icon_gap = s(16);
        let button_height = s(34);
        let button_gap = s(12);
        let base_width = s(440);
        let beside_text = pad * 2 + icon_size + icon_gap;
        #[cfg(not(windows))]
        let asked = message.to_string();

        let (widths, width, message, text_height) = measuring(Some(font), |canvas| {
            let widths: Vec<i32> = buttons
                .iter()
                .map(|button| canvas.measure(None, button.label).0 + s(20) * 2)
                .collect();
            let row_width = widths.iter().map(|width| width + button_gap).sum::<i32>() - button_gap;
            let width = base_width
                .max(canvas.measure(None, title).0 + beside_text)
                .min(s(680))
                .max(row_width + pad * 2);
            let message = split_long_words(message, |text| {
                canvas.fitting_prefix(None, text, width - beside_text)
            });
            // As tall as in a dialog of the usual width.
            let usual_width = (base_width - beside_text).max(s(120));
            let text_height = canvas.wrapped_height(None, &message, usual_width);
            (widths, width, message, text_height.max(s(20)))
        });

        let content_top = header_height + pad;
        let buttons_top = content_top + text_height.max(icon_size) + pad;
        // The buttons, from the right edge.
        let mut right = width - pad;
        let mut items: Vec<Item> = buttons
            .iter()
            .zip(&widths)
            .rev()
            .map(|(button, width)| {
                let rect = Rect {
                    left: right - width,
                    top: buttons_top,
                    right,
                    bottom: buttons_top + button_height,
                };
                right = rect.left - button_gap;
                Item {
                    label: button.label,
                    id: button.id,
                    rect,
                }
            })
            .collect();
        items.reverse();

        let close_size = s(30);
        let default_index = buttons.iter().position(|b| b.is_default).unwrap_or(0);
        let cancel_index = buttons.iter().position(|b| b.is_cancel);
        Self {
            title: title.to_string(),
            #[cfg(not(windows))]
            asked,
            message,
            icon,
            cancelled: items[cancel_index.unwrap_or(default_index)].id,
            buttons: items,
            default_index,
            focus: default_index,
            hover: None,
            pressed: None,
            font,
            title_font,
            dpi,
            header_height,
            width,
            height: buttons_top + button_height + pad,
            icon_rect: Rect {
                left: pad,
                top: content_top,
                right: pad + icon_size,
                bottom: content_top + icon_size,
            },
            text_rect: Rect {
                left: pad + icon_size + icon_gap,
                top: content_top,
                right: width - pad,
                bottom: content_top + text_height,
            },
            close_rect: Rect {
                left: width - pad - close_size,
                top: (header_height - close_size) / 2,
                right: width - pad,
                bottom: (header_height + close_size) / 2,
            },
        }
    }

    /// The same dialog at another scale, or with other fonts.
    #[cfg(not(windows))]
    pub(super) fn laid_out_again(&self, dpi: u32) -> Self {
        let buttons: Vec<DialogButton> = self
            .buttons
            .iter()
            .enumerate()
            .map(|(index, button)| DialogButton {
                label: button.label,
                id: button.id,
                is_default: index == self.default_index,
                is_cancel: button.id == self.cancelled,
            })
            .collect();
        let mut again = Self::new(dpi, &self.title, &self.asked, self.icon, &buttons);
        again.focus = self.focus;
        again
    }

    /// Width and height.
    pub(super) fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    /// The answer when it's closed without a choice.
    pub(super) fn cancelled(&self) -> isize {
        self.cancelled
    }

    fn scale(&self, pixels: i32) -> i32 {
        scaled(pixels, self.dpi, 100)
    }

    fn hit(&self, point: Point) -> Option<Hit> {
        if in_rect(&self.close_rect, point) {
            return Some(Hit::Close);
        }
        self.buttons
            .iter()
            .position(|button| in_rect(&button.rect, point))
            .map(Hit::Button)
    }

    /// Whether `point` is where the dialog is dragged by.
    pub(super) fn drags(&self, point: Point) -> bool {
        point.y < self.header_height && !in_rect(&self.close_rect, point)
    }

    /// Which button has the focus, to know whether a key moved it.
    #[cfg(windows)]
    pub(super) fn focus(&self) -> usize {
        self.focus
    }

    /// The mouse is at `point`, or outside. Whether that shows.
    pub(super) fn mouse_at(&mut self, point: Option<Point>) -> bool {
        let hover = point.and_then(|point| self.hit(point));
        std::mem::replace(&mut self.hover, hover) != hover
    }

    pub(super) fn press(&mut self, point: Point) {
        self.pressed = self.hit(point);
    }

    /// The mouse button was let go: the answer, if that chose one.
    pub(super) fn release(&mut self, point: Point) -> Option<isize> {
        let pressed = self.pressed.take()?;
        if self.hit(point) != Some(pressed) {
            return None;
        }
        Some(match pressed {
            Hit::Close => self.cancelled,
            Hit::Button(index) => self.buttons[index].id,
        })
    }

    /// A key was pressed: the answer, if that chose one. Otherwise another
    /// button may have the focus now.
    pub(super) fn key(&mut self, key: u32, shift: bool) -> Option<isize> {
        let count = self.buttons.len();
        match key as u16 {
            VK_TAB if shift => self.focus = (self.focus + count - 1) % count,
            VK_LEFT | VK_UP => self.focus = (self.focus + count - 1) % count,
            VK_TAB | VK_RIGHT | VK_DOWN => self.focus = (self.focus + 1) % count,
            // The default button has the focus at first.
            VK_RETURN => return Some(self.buttons[self.focus].id),
            VK_ESCAPE => return Some(self.cancelled),
            _ => {}
        }
        None
    }

    /// Draws all of it.
    pub(super) fn paint(&self, c: Dc) {
        let whole = Rect {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        c.transparent_text();
        c.fill(whole, themed(DLG_BG));
        let header = Rect {
            bottom: self.header_height,
            ..whole
        };
        c.fill(header, themed(DLG_HEADER));
        let accent = Rect {
            bottom: self.scale(3).max(2),
            ..whole
        };
        c.fill(accent, themed(DLG_ACCENT));
        c.stroke_rect(whole, themed(DLG_BORDER), 1);

        let text = themed(DLG_TEXT);
        let title_rect = Rect {
            left: self.icon_rect.left,
            right: self.close_rect.left - self.scale(6),
            ..header
        };
        c.label(title_rect, Some(self.title_font), text, &self.title, false);
        let cross = if self.hover == Some(Hit::Close) {
            text
        } else {
            themed(DLG_MUTED)
        };
        c.label(
            self.close_rect,
            Some(self.title_font),
            cross,
            "\u{2715}",
            true,
        );

        c.ellipse(self.icon_rect, Some(self.icon.tint()), None);
        let glyph = self.icon.glyph();
        c.label(
            self.icon_rect,
            Some(self.title_font),
            ui(10, 16, 28),
            glyph,
            true,
        );

        c.wrapped_text(self.text_rect, Some(self.font), text, &self.message);

        for (index, button) in self.buttons.iter().enumerate() {
            let is_primary = index == self.default_index;
            let hovered = self.hover == Some(Hit::Button(index));
            let color = if self.pressed == Some(Hit::Button(index)) {
                themed(DLG_BTN_PRESSED)
            } else if is_primary {
                if hovered {
                    themed(DLG_BTN_PRIMARY_HOVER)
                } else {
                    themed(DLG_BTN_PRIMARY)
                }
            } else if hovered {
                themed(DLG_BTN_HOVER)
            } else {
                themed(DLG_BTN)
            };
            c.rounded_fill(button.rect, self.scale(8), color);
            let text_color = if is_primary {
                label_on(color, 240, 246, 255)
            } else {
                text
            };
            c.label(button.rect, Some(self.font), text_color, button.label, true);
            if self.focus == index {
                let inset = self.scale(2);
                let ring = Rect {
                    left: button.rect.left - inset,
                    top: button.rect.top - inset,
                    right: button.rect.right + inset,
                    bottom: button.rect.bottom + inset,
                };
                c.stroke_rect(ring, themed(DLG_ACCENT), self.scale(1).max(1));
            }
        }
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        free_font(self.font);
        free_font(self.title_font);
    }
}

// Its edges count, right and bottom too.
fn in_rect(rect: &Rect, point: Point) -> bool {
    point.x >= rect.left && point.x <= rect.right && point.y >= rect.top && point.y <= rect.bottom
}

/// `message` with words too wide for a line (a long path) cut into lines,
/// since wrapping only breaks between words. `fits` answers how many bytes
/// of a text fit on one. Chinese and Japanese need no cutting: a line can
/// end after any of their characters.
fn split_long_words(message: &str, fits: impl Fn(&str) -> usize) -> String {
    let mut split = String::with_capacity(message.len());
    for piece in message.split_inclusive(char::is_whitespace) {
        let mut rest = piece;
        if !piece.contains(|c| c >= '\u{2E80}') {
            loop {
                let word = rest.trim_end();
                let end = fits(word);
                if end == 0 || end >= word.len() {
                    break;
                }
                split.push_str(&rest[..end]);
                split.push('\n');
                rest = &rest[end..];
            }
        }
        split.push_str(rest);
    }
    split
}

/// Shows a dialog without waiting for it: the answer (a button id) comes to
/// `App::answered`. The owner takes no input meanwhile. False when it can't
/// be shown; nothing comes then, and the caller takes `fallback(buttons)`.
pub(super) fn open_dialog(
    owner: Win,
    title: &str,
    message: &str,
    icon: DialogIcon,
    buttons: &[DialogButton],
) -> bool {
    if buttons.is_empty() {
        return false;
    }
    #[cfg(debug_assertions)]
    if let Some(answer) = test_answer(title, message, buttons, fallback(buttons)) {
        owner.answer_dialog(answer);
        return true;
    }
    owner.show_dialog(Dialog::new(
        owner.dpi().max(96),
        title,
        message,
        icon,
        buttons,
    ))
}

/// The answer a dialog gives when it's closed without a choice: its cancel
/// button's, else its first button's.
pub(super) fn fallback(buttons: &[DialogButton]) -> isize {
    buttons
        .iter()
        .find(|button| button.is_cancel)
        .or(buttons.first())
        .map(|button| button.id)
        .unwrap_or(DLG_CANCEL)
}

// Debug builds under a live test: the dialog would take the foreground
// from whoever is using the PC, so it's written to the file named by
// LIGHTLINE_TEST_DIALOG and answered with its default button instead
// (its cancel button when LIGHTLINE_TEST_DIALOG_ANSWER is "cancel", the
// button with that label when one has it, such as "Yes").
#[cfg(debug_assertions)]
fn test_answer(
    title: &str,
    message: &str,
    buttons: &[DialogButton],
    fallback: isize,
) -> Option<isize> {
    if let Some(log) = std::env::var_os("LIGHTLINE_TEST_DIALOG") {
        use std::io::Write;
        let wanted = std::env::var("LIGHTLINE_TEST_DIALOG_ANSWER").unwrap_or_default();
        let answer = buttons
            .iter()
            .find(|button| button.label == wanted)
            .or_else(|| {
                buttons.iter().find(|button| {
                    if wanted == "cancel" {
                        button.is_cancel
                    } else {
                        button.is_default
                    }
                })
            })
            .map_or(fallback, |button| button.id);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = writeln!(file, "{title}\n{message}\n-> {answer}\n");
        }
        return Some(answer);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save_changes(dpi: u32) -> Dialog {
        let message = "Save changes to main.rs?";
        Dialog::new(
            dpi,
            "LightLine",
            message,
            DialogIcon::Question,
            &YES_NO_CANCEL,
        )
    }

    #[cfg(not(windows))]
    #[test]
    fn at_another_scale_it_is_the_same_dialog() {
        let mut dialog = save_changes(96);
        dialog.key(VK_TAB as u32, false);
        let again = dialog.laid_out_again(192);
        let expected = save_changes(192);
        assert_eq!(again.size(), expected.size());
        assert_eq!(again.message, expected.message);
        assert_eq!(again.default_index, dialog.default_index);
        assert_eq!(again.cancelled(), dialog.cancelled());
        assert_eq!(again.focus, dialog.focus);
        assert_eq!(again.laid_out_again(96).size(), dialog.size());
    }

    fn middle(rect: Rect) -> Point {
        Point {
            x: (rect.left + rect.right) / 2,
            y: (rect.top + rect.bottom) / 2,
        }
    }

    #[test]
    fn keys_move_between_the_buttons_and_answer() {
        let mut dialog = save_changes(96);
        assert_eq!(dialog.key(VK_RETURN as u32, false), Some(DLG_YES));
        assert_eq!(dialog.key(VK_ESCAPE as u32, false), Some(DLG_CANCEL));
        assert_eq!(dialog.key(VK_TAB as u32, false), None);
        assert_eq!(dialog.focus, 1);
        assert_eq!(dialog.key(VK_RETURN as u32, false), Some(DLG_NO));
        dialog.key(VK_TAB as u32, true);
        dialog.key(VK_LEFT as u32, false);
        assert_eq!(dialog.focus, 2, "round from the first to the last");
        assert_eq!(dialog.key(VK_RETURN as u32, false), Some(DLG_CANCEL));
        dialog.key(VK_RIGHT as u32, false);
        assert_eq!(dialog.focus, 0);
    }

    #[test]
    fn a_click_counts_where_it_began() {
        for dpi in [96, 144, 192] {
            let mut dialog = save_changes(dpi);
            let (no, cancel) = (
                middle(dialog.buttons[1].rect),
                middle(dialog.buttons[2].rect),
            );
            let close = middle(dialog.close_rect);
            dialog.press(no);
            assert_eq!(dialog.release(no), Some(DLG_NO));
            dialog.press(no);
            assert_eq!(dialog.release(cancel), None, "let go over another button");
            assert_eq!(dialog.release(cancel), None, "nothing was pressed");
            dialog.press(close);
            assert_eq!(dialog.release(close), Some(DLG_CANCEL));
            assert!(!dialog.drags(close));
            assert!(dialog.drags(Point { x: 5, y: 5 }));
            assert!(dialog.mouse_at(Some(no)));
            assert!(!dialog.mouse_at(Some(no)));
            assert!(dialog.mouse_at(None));
            let (width, height) = dialog.size();
            let last = dialog.buttons[2].rect;
            assert!(last.right < width && last.bottom < height);
            assert!(dialog.buttons[0].rect.right < dialog.buttons[1].rect.left);
        }
    }

    #[test]
    fn a_word_wider_than_a_line_is_cut() {
        // Ten characters fit on a line.
        let split = |text| split_long_words(text, |word: &str| word.len().min(10));
        assert_eq!(split("Save it here?\nYes"), "Save it here?\nYes");
        assert_eq!(
            split("Open C:\\projects\\light now"),
            "Open C:\\project\ns\\light now"
        );
        assert_eq!(split("0123456789 "), "0123456789 ");
        assert_eq!(
            split("\u{65e5}\u{672c}\u{8a9e}\u{65e5}"),
            "\u{65e5}\u{672c}\u{8a9e}\u{65e5}"
        );
    }
}
