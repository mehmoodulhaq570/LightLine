//! The window that UI code is handed, over winit.
//!
//! LightLine has one window, so a `Win` is only a mark that stands for it.
//! What the window is and what waits for it live in this thread's `HOST`,
//! which is never held while `App` runs. winit's event loop (window.rs) does
//! what is asked here once the event it's handling is over.

use super::composing::Composing;
use super::damage::Damage;
use super::overlay::Overlay;
use super::screen::Screen;
use crate::windows_app::dialog::Dialog;
use crate::windows_app::events::{Timer, Wake};
use crate::windows_app::platform::{Cursor, Show, TitleBar};
use crate::windows_app::scaled;
use lightline::geometry::Rect;
use std::cell::RefCell;
use std::io;
use std::marker::PhantomData;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;
use winit::window::{CursorIcon, Theme, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::windows_app) struct Win {
    /// The window is this thread's.
    _thread: PhantomData<*const ()>,
}

/// What another thread sends the event loop.
#[derive(Debug)]
pub(super) enum Message {
    Wake(Wake),
    Timer(Timer),
    /// A file dialog is done.
    Picked(super::files::Picked),
    /// The other fonts are loaded.
    Fonts,
    /// The system asks LightLine to end (SIGTERM and its like).
    Quit,
    /// An item of macOS' menu bar was chosen.
    #[cfg(target_os = "macos")]
    Menu(super::mac::Choice),
    /// Files or folders were opened with LightLine in Finder.
    #[cfg(target_os = "macos")]
    Open(Vec<std::path::PathBuf>),
    /// Whether the window fills a screen of its own now.
    #[cfg(target_os = "macos")]
    FullScreen(bool),
    /// What the check in CI asks for (check.rs).
    #[cfg(all(debug_assertions, target_os = "macos"))]
    Check(serde_json::Value),
}

static LOOP: OnceLock<EventLoopProxy<Message>> = OnceLock::new();
/// Which wakes are on their way already: a bit each.
static ON_ITS_WAY: AtomicU32 = AtomicU32::new(0);

/// A timer that runs until it's stopped.
#[derive(Clone, Copy)]
struct Running {
    timer: Timer,
    due: Instant,
    every: Duration,
}

pub(super) struct Host {
    pub(super) window: Rc<Window>,
    pub(super) screen: Option<Screen>,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) dpi: u32,
    pub(super) damage: Damage,
    /// The system was asked for a redraw. One that comes unasked means that
    /// it lost what was shown.
    pub(super) redraw_asked: bool,
    /// How many frames in a row could not be shown.
    pub(super) not_shown: u32,
    /// What an input method has so far, shown at the caret.
    pub(super) composing: Option<Composing>,
    /// A dialog or menu over the window.
    pub(super) overlay: Option<Overlay>,
    /// A dialog's answer, for the event loop to hand over.
    pub(super) answer: Option<isize>,
    /// App has a file dialog or a menu to show.
    pub(super) show_asked: bool,
    pub(super) close_asked: bool,
    /// The number of the file dialog that App waits for.
    pub(super) picking: Option<u64>,
    /// The window fills a screen of its own (macOS).
    pub(super) full_screen: bool,
    started: Instant,
    cursor: Option<CursorIcon>,
    timers: Vec<Running>,
}

/// The room macOS' three window buttons take, with the space around them, at a
/// scale of 1.
const MAC_BUTTONS: i32 = 72;

/// How long a paste waits for the program the text was copied in.
const PASTE_WAIT: Duration = Duration::from_secs(2);

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
}

/// Runs `work` on the window's state. None before there is a window. `work`
/// must not call into `App`.
pub(super) fn host<T>(work: impl FnOnce(&mut Host) -> T) -> Option<T> {
    HOST.with_borrow_mut(|host| host.as_mut().map(work))
}

pub(super) fn set_loop(proxy: EventLoopProxy<Message>) {
    let _ = LOOP.set(proxy);
}

pub(super) fn send(message: Message) {
    if let Some(proxy) = LOOP.get() {
        // Fails only once the loop has ended.
        let _ = proxy.send_event(message);
    }
}

/// `wake` has arrived: the next one is sent again.
pub(super) fn arrived(wake: Wake) {
    ON_ITS_WAY.fetch_and(!(1 << wake as u32), Ordering::AcqRel);
}

impl Host {
    pub(super) fn whole(&self) -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }

    pub(super) fn redraw(&mut self, rect: Rect) {
        let whole = self.whole();
        self.damage.add(rect, whole);
        if !self.damage.is_empty() {
            self.redraw_asked = true;
            self.window.request_redraw();
        }
    }

    /// The timers due at `now`, which run again after their time.
    pub(super) fn take_due(&mut self, now: Instant) -> Vec<Timer> {
        let mut due = Vec::new();
        for running in self.timers.iter_mut().filter(|timer| timer.due <= now) {
            // Counted from now: a timer that was late doesn't catch up.
            running.due = now + running.every;
            due.push(running.timer);
        }
        due
    }

    pub(super) fn next_due(&self) -> Option<Instant> {
        self.timers.iter().map(|timer| timer.due).min()
    }
}

impl Win {
    /// The window, once `Host` holds it.
    pub(super) fn open(window: Rc<Window>) -> Self {
        let size = window.inner_size();
        let dpi = dpi_of(window.scale_factor());
        let host = Host {
            screen: Screen::new(&window),
            window,
            width: size.width as i32,
            height: size.height as i32,
            dpi,
            damage: Damage::default(),
            redraw_asked: false,
            not_shown: 0,
            composing: None,
            overlay: None,
            answer: None,
            show_asked: false,
            close_asked: false,
            picking: None,
            full_screen: false,
            started: Instant::now(),
            cursor: None,
            timers: Vec::new(),
        };
        HOST.set(Some(host));
        Self {
            _thread: PhantomData,
        }
    }

    /// The window goes, and what is shown in it.
    pub(super) fn close() {
        HOST.set(None);
        CLIPBOARD.set(None);
    }

    /// Paints the whole window at the next paint.
    pub(in crate::windows_app) fn invalidate(self) {
        host(|host| host.redraw(host.whole()));
    }

    /// Paints `rect` at the next paint.
    pub(in crate::windows_app) fn invalidate_rect(self, rect: &Rect) {
        host(|host| host.redraw(*rect));
    }

    /// What waits to be redrawn.
    pub(in crate::windows_app) fn waiting(self) -> Option<Damage> {
        host(|host| host.damage.clone())
    }

    /// Paints `damage` at the next paint, with what already waits.
    pub(in crate::windows_app) fn invalidate_damage(self, damage: &Damage) {
        host(|host| {
            for rect in damage.rects() {
                host.redraw(*rect);
            }
        });
    }

    /// Forgets what waits to be redrawn.
    pub(in crate::windows_app) fn forget_waiting(self) {
        host(|host| host.damage = Damage::default());
    }

    /// The system's part of `set_timer` (timers.rs), which code calls.
    pub(in crate::windows_app) fn start_timer(self, timer: Timer, ms: u32) {
        host(|host| {
            host.timers.retain(|running| running.timer != timer);
            let every = Duration::from_millis(u64::from(ms.max(1)));
            host.timers.push(Running {
                timer,
                due: Instant::now() + every,
                every,
            });
        });
    }

    /// The system's part of `kill_timer` (timers.rs), which code calls.
    pub(in crate::windows_app) fn stop_timer(self, timer: Timer) {
        host(|host| host.timers.retain(|running| running.timer != timer));
    }

    /// A `Waker` for this window, to hand to another thread.
    pub(in crate::windows_app) fn waker(self) -> Waker {
        Waker
    }

    /// The area LightLine draws in, from 0,0, in pixels.
    pub(in crate::windows_app) fn client_rect(self) -> Rect {
        host(|host| host.whole()).unwrap_or_default()
    }

    /// Nothing to do: with a button held, the mouse comes here wherever it
    /// goes.
    pub(in crate::windows_app) fn capture_mouse(self) {}

    pub(in crate::windows_app) fn release_mouse(self) {}

    /// Nor here: the mouse leaving is always told.
    pub(in crate::windows_app) fn watch_mouse_leave(self) {}

    pub(in crate::windows_app) fn set_cursor(self, cursor: Cursor) {
        self.set_cursor_icon(match cursor {
            Cursor::Arrow => CursorIcon::Default,
            Cursor::Text => CursorIcon::Text,
            Cursor::Hand => CursorIcon::Pointer,
            Cursor::ResizeColumn => CursorIcon::EwResize,
            Cursor::ResizeRow => CursorIcon::NsResize,
        });
    }

    pub(super) fn set_cursor_icon(self, icon: CursorIcon) {
        host(|host| {
            if host.cursor.replace(icon) != Some(icon) {
                host.window.set_cursor(icon);
            }
        });
    }

    /// Nothing to do: LightLine has one window, so when it's in front the
    /// keyboard is its own.
    pub(in crate::windows_app) fn take_keyboard(self) {}

    /// Whether the keyboard types into this window now.
    pub(in crate::windows_app) fn has_keyboard(self) -> bool {
        host(|host| host.window.has_focus()).unwrap_or(false)
    }

    /// macOS draws its three buttons over LightLine's title bar, and none in
    /// full screen. They don't grow with LightLine's zoom.
    pub(in crate::windows_app) fn title_bar(self) -> TitleBar {
        let mac = cfg!(target_os = "macos");
        let left = host(|host| {
            if mac && !host.full_screen {
                scaled(MAC_BUTTONS, host.dpi, 100)
            } else {
                0
            }
        });
        TitleBar {
            left: left.unwrap_or(0),
            buttons: !mac,
        }
    }

    pub(in crate::windows_app) fn is_maximized(self) -> bool {
        host(|host| host.window.is_maximized()).unwrap_or(false)
    }

    /// Whether there is no room to draw in, as Windows leaves a minimized
    /// window. Elsewhere it keeps its size, and asking about it means waiting
    /// for the display server at every key.
    pub(in crate::windows_app) fn is_minimized(self) -> bool {
        host(|host| host.width <= 0 || host.height <= 0).unwrap_or(false)
    }

    pub(in crate::windows_app) fn minimize(self) {
        host(|host| host.window.set_minimized(true));
    }

    pub(in crate::windows_app) fn toggle_maximized(self) {
        host(|host| host.window.set_maximized(!host.window.is_maximized()));
    }

    /// Asks the window to close, as its close button does.
    pub(in crate::windows_app) fn request_close(self) {
        host(|host| host.close_asked = true);
    }

    pub(in crate::windows_app) fn set_title(self, title: &str) {
        host(|host| host.window.set_title(title));
    }

    /// 96 at a scale of 1, as Windows counts.
    pub(in crate::windows_app) fn dpi(self) -> u32 {
        host(|host| host.dpi).unwrap_or(96)
    }

    /// Whether the system draws the window's edges dark or light.
    pub(in crate::windows_app) fn set_dark_frame(self, dark: bool) {
        let theme = if dark { Theme::Dark } else { Theme::Light };
        host(|host| host.window.set_theme(Some(theme)));
    }

    /// Opens a web page or a file with the program the user has for it.
    pub(in crate::windows_app) fn open_externally(self, address: &str) {
        open_with_system(&[address.as_ref()]);
    }

    /// Shows a file in the system's file manager.
    pub(in crate::windows_app) fn reveal_file(self, path: &Path) {
        if cfg!(target_os = "macos") {
            open_with_system(&["-R".as_ref(), path.as_os_str()]);
        } else {
            open_with_system(&[path.parent().unwrap_or(path).as_os_str()]);
        }
    }

    /// Shows a folder in the system's file manager.
    pub(in crate::windows_app) fn open_folder(self, folder: &Path) {
        open_with_system(&[folder.as_os_str()]);
    }

    pub(in crate::windows_app) fn copy_text(self, text: &str) -> io::Result<()> {
        with_clipboard(|clipboard| clipboard.set_text(text))
    }

    /// The clipboard's text. `None` when it holds something else.
    pub(in crate::windows_app) fn paste_text(self) -> io::Result<Option<String>> {
        ask_clipboard(PASTE_WAIT, |clipboard| clipboard.get_text())
    }

    /// The clipboard's picture as PNG, if it holds one.
    pub(in crate::windows_app) fn paste_image(self) -> io::Result<Option<Vec<u8>>> {
        // A screenshot takes a while to be handed over, and to be packed.
        let png = ask_clipboard(PASTE_WAIT * 3, |clipboard| {
            clipboard.get_image().map(|picture| as_png(&picture))
        })?;
        Ok(png.flatten())
    }

    /// When the event being handled came, in milliseconds, to compare with
    /// another one's.
    pub(in crate::windows_app) fn event_time(self) -> i32 {
        host(|host| host.started.elapsed().as_millis() as i32).unwrap_or(0)
    }

    pub(in crate::windows_app) fn double_click_ms(self) -> u32 {
        #[cfg(target_os = "macos")]
        {
            super::mac::double_click_ms()
        }
        #[cfg(not(target_os = "macos"))]
        {
            400
        }
    }

    /// Has the event loop show the file dialog or menu App has ready
    /// (`App::take_show`), once the current event is handled.
    pub(in crate::windows_app) fn show_asked(self) {
        host(|host| host.show_asked = true);
    }

    /// Hands App a dialog's answer once the current event is handled.
    /// Only the tests' fixed answers come this way: `overlay.rs` has its own.
    #[cfg(debug_assertions)]
    pub(in crate::windows_app) fn answer_dialog(self, answer: isize) {
        host(|host| host.answer = Some(answer));
    }

    /// Shows `dialog` in the window: Wayland can't put a second window over
    /// the first. False when there is no room to draw it in.
    pub(in crate::windows_app) fn show_dialog(self, dialog: Dialog) -> bool {
        // macOS' menu bar can have LightLine ask while its window is in the
        // Dock.
        #[cfg(target_os = "macos")]
        host(|host| host.window.set_minimized(false));
        self.show_overlay(Overlay::dialog(dialog, self.client_rect()))
    }

    pub(super) fn show_overlay(self, overlay: Option<Overlay>) -> bool {
        let shown = overlay.is_some();
        if shown {
            host(|host| {
                host.overlay = overlay;
                host.redraw(host.whole());
            });
        }
        shown
    }

    /// Shows a file dialog, on a thread of its own; `Message::Picked` brings
    /// the answer.
    pub(super) fn show(self, show: Show) {
        match show {
            Show::Pick(pick) => super::files::pick(pick),
            Show::Popup(popup) => {
                let menu = Overlay::menu(popup, self.client_rect(), self.dpi());
                if !self.show_overlay(menu) {
                    host(|host| host.answer = Some(0));
                }
            }
        }
    }
}

/// A scale as Windows' dots per inch.
pub(super) fn dpi_of(scale: f64) -> u32 {
    (scale * 96.0).round().clamp(48.0, 960.0) as u32
}

/// `open` or `xdg-open`, ended with nobody waiting for it.
fn open_with_system(arguments: &[&std::ffi::OsStr]) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    lightline::jobs::background(&mut command);
    if let Ok(mut child) = command.spawn() {
        // Waited for, or it stays in the process list after it ends.
        std::thread::spawn(move || child.wait());
    }
}

/// The clipboard, opened when it's first used and kept: on Linux what was
/// copied is gone once this is.
fn with_clipboard<T>(
    work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> io::Result<T> {
    CLIPBOARD.with_borrow_mut(|clipboard| {
        if clipboard.is_none() {
            *clipboard = Some(arboard::Clipboard::new().map_err(io::Error::other)?);
        }
        match clipboard {
            Some(clipboard) => work(clipboard).map_err(io::Error::other),
            None => Err(io::Error::other("no clipboard")),
        }
    })
}

/// Reads the clipboard, `None` when it holds something else. On Linux that
/// comes from the program it was copied in, which may hang. So it's asked on
/// another thread, and for `wait` at most.
fn ask_clipboard<T: Send + 'static>(
    wait: Duration,
    read: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error> + Send + 'static,
) -> io::Result<Option<T>> {
    // Opened here first: closing the last one gives up what was copied.
    with_clipboard(|_| Ok(()))?;
    let (sender, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ =
            sender.send(arboard::Clipboard::new().and_then(|mut clipboard| read(&mut clipboard)));
    });
    match answer.recv_timeout(wait) {
        Ok(Ok(found)) => Ok(Some(found)),
        Ok(Err(arboard::Error::ContentNotAvailable)) => Ok(None),
        Ok(Err(error)) => Err(io::Error::other(error)),
        Err(_) => Err(io::Error::other(
            "the program it was copied in doesn't answer",
        )),
    }
}

fn as_png(picture: &arboard::ImageData) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &picture.bytes,
            picture.width as u32,
            picture.height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(png)
}

/// Wakes the window from any thread.
#[derive(Clone, Copy, Debug)]
pub(in crate::windows_app) struct Waker;

impl Waker {
    /// Wakes the window's thread, which then drains that queue. Does nothing
    /// once the window is gone. One that is on its way already is enough.
    pub(in crate::windows_app) fn wake(self, wake: Wake) {
        let bit = 1 << wake as u32;
        if ON_ITS_WAY.fetch_or(bit, Ordering::AcqRel) & bit == 0 {
            send(Message::Wake(wake));
        }
    }

    /// Runs `timer`'s work now, on the window's thread.
    pub(in crate::windows_app) fn wake_timer(self, timer: Timer) {
        send(Message::Timer(timer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_picture_becomes_a_png() {
        let picture = arboard::ImageData {
            width: 2,
            height: 1,
            bytes: vec![255, 0, 0, 255, 0, 0, 255, 128].into(),
        };
        let png = as_png(&picture).unwrap();
        let read = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(read.dimensions(), (2, 1));
        assert_eq!(read.get_pixel(1, 0).0, [0, 0, 255, 128]);
    }
}
