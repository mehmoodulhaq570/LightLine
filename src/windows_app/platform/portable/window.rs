//! LightLine's window and event loop on Linux and macOS, over winit. It reads
//! winit's events and says what happened to `App`, as window.rs does with
//! Windows' messages.

use super::composing::{Composing, Look};
use super::fonts::{load_other_fonts, open_fonts, take_other_fonts};
use super::keys::code_of;
use super::overlay::{Did, Overlay};
use super::signals;
use super::win::{Message, Win, arrived, dpi_of, host, send, set_loop};
use crate::windows_app::events::{EatenText, Modifiers};
use crate::windows_app::platform::{Show, Shown};
use crate::windows_app::*;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop};
use winit::keyboard::ModifiersState;
use winit::window::{Icon, ResizeDirection, Window, WindowId};

/// How near the window's edge the mouse resizes it, at a scale of 1. Without
/// the system's frame there is nothing outside the window to take hold of.
const EDGE: i32 = 5;

/// What Windows calls one notch of the wheel.
const NOTCH: f64 = 120.0;

pub(in crate::windows_app) fn run() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    super::system::leave_appimage();
    crash::install_hook();
    lightline::settings::Settings::keep_private();
    open_fonts();
    let mut builder = EventLoop::<Message>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        // Its Quit would skip "Save changes?".
        builder.with_default_menu(false);
    }
    let events = builder.build().map_err(io::Error::other)?;
    // LightLine has no use for the mouse moving over other windows.
    events.listen_device_events(DeviceEvents::Never);
    set_loop(events.create_proxy());
    #[cfg(target_os = "macos")]
    super::mac::before_start();
    #[cfg(all(debug_assertions, target_os = "macos"))]
    super::check::listen();
    signals::listen();
    let mut running = Running::default();
    // LightLine's own handlers are guarded one by one. This is for a panic in
    // winit itself, between them.
    let ended = catch_unwind(AssertUnwindSafe(|| events.run_app(&mut running)));
    let Ok(ended) = ended else {
        eprintln!(
            "{}",
            crash::last_words(running.app.as_ref().map(|(app, _)| app))
        );
        std::process::exit(1);
    };
    // App's fonts and pictures go before the window they were for.
    running.app = None;
    Win::close();
    ended.map_err(io::Error::other)?;
    running.failed.map_or(Ok(()), Err)
}

#[derive(Default)]
struct Running {
    app: Option<(RefCell<App>, Win)>,
    keys: ModifiersState,
    mouse: Point,
    left: bool,
    middle: bool,
    /// The left button is down as the right one (macOS' Control+click).
    left_is_right: bool,
    /// The last press on the title bar, for a double click.
    title_press: Option<Instant>,
    /// Less than a notch of the wheel, kept for the next turn.
    wheel: (f64, f64),
    /// The other fonts are being loaded.
    fonts_asked: bool,
    /// What was opened in Finder, for when no dialog is up.
    #[cfg(target_os = "macos")]
    to_open: std::collections::VecDeque<PathBuf>,
    /// Where the check wants a picture of the next finished frame.
    #[cfg(all(debug_assertions, target_os = "macos"))]
    shot: Option<PathBuf>,
    /// Everything is saved, and LightLine ends.
    saved: bool,
    failed: Option<io::Error>,
}

/// What a handler did, for `App::after_event`.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Nothing,
    Event,
    /// A key or a click.
    Caret,
}

impl Running {
    fn start(&mut self, events: &ActiveEventLoop) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::ActiveEventLoopExtMacOS;
            // LightLine has one window and tabs of its own.
            events.set_allows_automatic_window_tabbing(false);
        }
        let attributes = Window::default_attributes()
            .with_title("LightLine")
            .with_inner_size(LogicalSize::new(1000.0, 700.0))
            .with_min_inner_size(LogicalSize::new(400.0, 300.0))
            // Shown once it has something in it.
            .with_visible(false);
        #[cfg(target_os = "macos")]
        let attributes = {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attributes
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true)
        };
        #[cfg(not(target_os = "macos"))]
        let attributes = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            // The names a desktop file goes by, for the icon and grouping.
            attributes
                .with_decorations(false)
                .with_name("lightline", "lightline")
        };
        let window = events.create_window(attributes).map_err(io::Error::other)?;
        window.set_ime_allowed(true);
        #[cfg(target_os = "macos")]
        super::mac::take_title_clicks(&window);
        let window = std::rc::Rc::new(window);
        let win = Win::open(window.clone());
        let icons = AppIcons::new().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "LightLine icon could not be loaded",
            )
        })?;
        // For X11's taskbars; Wayland's take it from the desktop file, and
        // macOS from the bundle.
        let (side, rgba) = icons.large.rgba();
        window.set_window_icon(Icon::from_rgba(rgba, side, side).ok());
        let app = RefCell::new(App::new(win, icons.hero));
        app.borrow().update_title(win);
        window.set_visible(true);
        app.borrow_mut().start(win);
        win.invalidate();
        self.app = Some((app, win));
        Ok(())
    }

    /// Runs `work`. A panic in it saves unsaved work and ends LightLine.
    fn guarded<T>(&self, work: impl FnOnce() -> T) -> T {
        if let Some(done) = crash::guard(work) {
            return done;
        }
        let app = self.app.as_ref().map(|(app, _)| app);
        eprintln!("{}", crash::last_words(app));
        std::process::exit(1);
    }

    /// Runs a handler with `App`, then what follows every event.
    fn handle(&mut self, work: impl FnOnce(&mut App, Win) -> After) {
        let Some((app, win)) = &self.app else {
            return;
        };
        let win = *win;
        self.guarded(|| {
            let mut app = app.borrow_mut();
            app.modifiers = modifiers(self.keys);
            let after = work(&mut app, win);
            if after != After::Nothing {
                app.after_event(win, after == After::Caret);
            }
        });
    }

    /// Whether a dialog, a menu or a file dialog waits for its answer: then
    /// the mouse and keys aren't App's.
    fn waiting(&self) -> bool {
        self.app
            .as_ref()
            .is_some_and(|(app, _)| app.borrow().awaiting_answer())
    }

    /// Has the dialog or menu that is up take an event.
    fn overlay(&mut self, work: impl FnOnce(&mut Overlay, Rect) -> Did) {
        self.guarded(|| {
            host(|host| {
                let window = host.whole();
                let Some(overlay) = &mut host.overlay else {
                    return;
                };
                match work(overlay, window) {
                    Did::Nothing => {}
                    Did::Changed(was) => {
                        let now = overlay.rect;
                        host.redraw(was);
                        host.redraw(now);
                    }
                    Did::Answered(answer) => host.answer = Some(answer),
                }
            })
        });
    }

    /// Whether `button` is for the dialog or menu that is up: the right one
    /// also chooses in a menu, and closes it beside it.
    fn overlay_takes(&self, button: MouseButton) -> bool {
        button == MouseButton::Left
            || button == MouseButton::Right
                && host(|host| host.overlay.as_ref().is_some_and(Overlay::is_menu)) == Some(true)
    }

    /// The window's size or scale changed, or the fonts: a dialog that is up
    /// is laid out again, a menu closes.
    fn fit_overlay(&mut self) {
        self.guarded(|| {
            host(|host| {
                let (window, dpi) = (host.whole(), host.dpi);
                let Some(overlay) = &mut host.overlay else {
                    return;
                };
                if overlay.is_menu() {
                    host.answer = Some(0);
                } else if let Some(again) = overlay.laid_out_again(window, dpi) {
                    *overlay = again;
                    host.redraw(window);
                }
            })
        });
    }

    /// An input method has `text` so far, and its caret is before byte
    /// `cursor`: shown at the caret, where its own list opens as well.
    fn compose(&mut self, text: &str, cursor: Option<usize>) {
        let text = if self.waiting() { "" } else { text };
        let mut place = None;
        self.handle(|app, _| {
            let at = app.typing_at.get();
            // As high as a line of code: it's typed there, or in a terminal.
            let code = at.bottom - at.top >= app.line_height;
            let look = Look {
                font: if code { app.font } else { app.ui_font },
                text: app.theme.text,
                background: app.theme.active_bg,
                line: app.scale(1).max(1),
            };
            place = Some((at, look));
            After::Nothing
        });
        let Some((at, look)) = place else { return };
        self.guarded(|| {
            host(|host| {
                let window = host.whole();
                if let Some(before) = host.composing.take() {
                    host.redraw(before.rect);
                }
                if text.is_empty() {
                    return;
                }
                host.composing = Composing::new(text, cursor, at, window, look);
                if let Some(composing) = &host.composing {
                    let rect = composing.rect;
                    host.redraw(rect);
                    host.window.set_ime_cursor_area(
                        PhysicalPosition::new(rect.left, rect.top),
                        PhysicalSize::new(
                            (rect.right - rect.left) as u32,
                            (rect.bottom - rect.top) as u32,
                        ),
                    );
                }
            })
        });
    }

    /// Composed text goes where the caret is now: the one before it is often
    /// typed in the same moment, and only a paint tells where that put the
    /// caret.
    fn follow_caret(&mut self) {
        let Some(at) = self
            .app
            .as_ref()
            .map(|(app, _)| app.borrow().typing_at.get())
        else {
            return;
        };
        let moved = host(|host| {
            let composing = host.composing.as_ref()?;
            (composing.at != at).then(|| (composing.text.clone(), composing.cursor))
        });
        if let Some((text, cursor)) = moved.flatten() {
            self.compose(&text, cursor);
        }
    }

    fn mouse_moved(&mut self) {
        let (point, left, middle) = (self.mouse, self.left, self.middle);
        if self.waiting() {
            self.overlay(|overlay, window| overlay.mouse_at(point, window));
            if let Some((_, win)) = &self.app {
                win.set_cursor(Cursor::Arrow);
            }
            return;
        }
        let edge = (!left && !middle).then(|| self.edge_at(point)).flatten();
        self.handle(|app, win| {
            if let Some(edge) = edge {
                win.set_cursor_icon(edge.into());
                app.mouse_left(win);
            } else {
                app.mouse_moved(win, point, left, middle);
                if let Some(cursor) = app.cursor_at(win, point) {
                    win.set_cursor(cursor);
                }
            }
            After::Nothing
        });
    }

    /// `button`, or the right one for macOS' Control+click.
    fn meant(&mut self, button: MouseButton, down: bool) -> MouseButton {
        if button != MouseButton::Left {
            return button;
        }
        if down {
            self.left_is_right = cfg!(target_os = "macos") && self.keys.control_key();
        }
        if self.left_is_right {
            MouseButton::Right
        } else {
            button
        }
    }

    /// The edge or corner at `point` that resizes the window.
    fn edge_at(&self, point: Point) -> Option<ResizeDirection> {
        let (_, win) = self.app.as_ref()?;
        // macOS has its own frame around the window.
        if cfg!(target_os = "macos") {
            return None;
        }
        // Last, since X11's server is asked: not for every move.
        edge_of(point, win.client_rect(), scaled(EDGE, win.dpi(), 100))
            .filter(|_| !win.is_maximized())
    }

    fn pressed(&mut self, button: MouseButton) {
        let point = self.mouse;
        if self.waiting() {
            if self.overlay_takes(button) {
                self.overlay(|overlay, _| overlay.press(point));
            }
            return;
        }
        match button {
            MouseButton::Left => {
                if let Some(edge) = self.edge_at(point) {
                    // The system takes the mouse until the button is let go.
                    self.left = false;
                    host(|host| host.window.drag_resize_window(edge));
                    return;
                }
                let title = self
                    .app
                    .as_ref()
                    .is_some_and(|(app, win)| app.borrow().on_title_bar(*win, point));
                if title {
                    self.title_pressed();
                    return;
                }
                self.handle(|app, win| {
                    app.left_press(win, point);
                    After::Caret
                });
            }
            MouseButton::Middle => self.handle(|app, win| {
                app.menu_alt_interrupted();
                app.middle_press(win, point.x, point.y);
                After::Event
            }),
            MouseButton::Right => self.handle(|_, _| After::Caret),
            _ => {}
        }
    }

    /// The title bar moves the window; pressed twice, it fills the screen.
    fn title_pressed(&mut self) {
        let now = Instant::now();
        let Some((_, win)) = &self.app else { return };
        let twice = self.title_press.is_some_and(|before| {
            now.duration_since(before).as_millis() < u128::from(win.double_click_ms())
        });
        self.left = false;
        if twice {
            self.title_press = None;
            #[cfg(target_os = "macos")]
            super::mac::title_double_clicked(*win);
            #[cfg(not(target_os = "macos"))]
            win.toggle_maximized();
        } else {
            self.title_press = Some(now);
            host(|host| host.window.drag_window());
        }
        // A menu that was open closes, as on Windows, where the title bar's
        // press never reaches App.
        self.handle(|app, _| {
            app.menu_alt_interrupted();
            After::Event
        });
    }

    fn released(&mut self, button: MouseButton) {
        let point = self.mouse;
        if self.waiting() {
            if self.overlay_takes(button) {
                self.overlay(|overlay, _| overlay.release(point));
            }
            return;
        }
        match button {
            MouseButton::Left => self.handle(|app, win| {
                app.left_release(win, point);
                After::Caret
            }),
            MouseButton::Middle => self.handle(|app, win| {
                app.middle_release(win);
                After::Event
            }),
            MouseButton::Right => self.handle(|app, win| {
                app.mouse_right_click(win, point.x, point.y);
                After::Event
            }),
            _ => {}
        }
    }

    fn wheel(&mut self, turned: MouseScrollDelta) {
        let line = self
            .app
            .as_ref()
            .map_or(16, |(app, _)| app.borrow().line_height.max(1));
        // A notch scrolls three lines.
        let (x, y) = match turned {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * NOTCH, f64::from(y) * NOTCH),
            MouseScrollDelta::PixelDelta(by) => {
                let notch = f64::from(line) * 3.0;
                (by.x / notch * NOTCH, by.y / notch * NOTCH)
            }
        };
        let sideways = whole_notches(&mut self.wheel.0, x);
        let up = whole_notches(&mut self.wheel.1, y);
        let point = self.mouse;
        if self.waiting() {
            if up != 0 {
                self.overlay(|overlay, _| overlay.wheel(if up > 0 { -3 } else { 3 }));
            }
            return;
        }
        // App scrolls by one notch a turn, whatever its size.
        for _ in 0..up.unsigned_abs() {
            self.handle(|app, win| {
                app.wheel(win, point, up.signum() * NOTCH as i32);
                After::Event
            });
        }
        if sideways != 0 {
            self.handle(|app, win| {
                // winit's positive is left, Windows' is right.
                app.wheel_sideways(win, point, -sideways * NOTCH as i32);
                After::Event
            });
        }
    }

    fn key(&mut self, event: KeyEvent) {
        let code = code_of(&event);
        let pressed = event.state == ElementState::Pressed;
        if self.waiting() {
            if let Some(code) = code.filter(|_| pressed) {
                let shift = self.keys.shift_key();
                self.overlay(|overlay, _| overlay.key(code, shift));
            }
            return;
        }
        // On macOS the menu bar's titles don't wait for it: it types.
        let alt = code == Some(VK_MENU.into()) && !cfg!(target_os = "macos");
        if !pressed {
            if alt {
                self.handle(|app, win| {
                    app.menu_alt_up(win);
                    After::Event
                });
            }
            return;
        }
        let held = self.keys;
        self.handle(|app, win| {
            #[cfg(target_os = "macos")]
            let handled = code.is_some_and(|code| mac_press(app, win, code, held, &event));
            #[cfg(not(target_os = "macos"))]
            let handled = code.is_some_and(|code| {
                let with_alt = alt || (held.alt_key() && !held.control_key());
                if with_alt || code == u32::from(VK_F10) {
                    app.alt_key_pressed(win, code, event.repeat)
                } else {
                    app.key_pressed(win, code)
                }
            });
            // Text comes after its key, as on Windows. Keys held with Ctrl,
            // Alt or the system's key are shortcuts, not text; on macOS
            // Option types characters.
            let types = !held.control_key()
                && !held.super_key()
                && (!held.alt_key() || (cfg!(target_os = "macos") && !handled));
            if types && let Some(text) = &event.text {
                for unit in text.encode_utf16() {
                    app.typed(win, unit);
                }
            } else if app.pending_chord.is_none() {
                // The key made no text to eat: the next one's is its own.
                app.eaten_text = EatenText::None;
            }
            After::Caret
        });
    }

    /// Runs the timers that are due, then what App asked for meanwhile.
    fn catch_up(&mut self, events: &ActiveEventLoop) {
        for timer in host(|host| host.take_due(Instant::now())).unwrap_or_default() {
            self.handle(|app, win| {
                app.timer_due(win, timer);
                After::Event
            });
        }
        // Each may ask for the next.
        loop {
            if let Some(answer) = host(|host| host.answer.take()).flatten() {
                let menu = host(|host| {
                    let overlay = host.overlay.take()?;
                    host.redraw(overlay.rect);
                    Some(overlay.is_menu())
                })
                .flatten();
                self.handle(|app, win| {
                    if menu == Some(true) {
                        let chosen = usize::try_from(answer).ok().filter(|id| *id != 0);
                        app.shown(win, Shown::Chosen(chosen));
                    } else {
                        app.answered(win, answer);
                    }
                    After::Event
                });
            } else if host(|host| std::mem::take(&mut host.show_asked)).unwrap_or(false) {
                self.show_asked();
            } else if host(|host| std::mem::take(&mut host.close_asked)).unwrap_or(false) {
                self.close(events);
            } else {
                #[cfg(target_os = "macos")]
                if self.open_next() {
                    continue;
                }
                return;
            }
        }
    }

    /// Opens the next of what was opened in Finder. False when there is
    /// nothing to open now.
    #[cfg(target_os = "macos")]
    fn open_next(&mut self) -> bool {
        if self.app.is_none() || self.waiting() {
            return false;
        }
        let Some(path) = self.to_open.pop_front() else {
            return false;
        };
        self.handle(|app, win| {
            app.open_start_path(win, path);
            After::Event
        });
        host(|host| host.window.set_minimized(false));
        true
    }

    #[cfg(target_os = "macos")]
    fn chosen(&mut self, choice: super::mac::Choice) {
        use super::mac::Choice;
        match choice {
            Choice::Quit => self.close_requested(),
            // A dialog wants its answer first.
            _ if self.waiting() => {}
            Choice::About => self.handle(|app, win| {
                app.run_menu_action(win, menu_bar::Action::About, false);
                After::Event
            }),
            Choice::Settings => self.handle(|app, win| {
                app.open_settings_panel(win);
                After::Event
            }),
        }
    }

    /// The window was asked to close: so is a dialog that is up, else
    /// LightLine asks about unsaved work.
    fn close_requested(&mut self) {
        if self.waiting() {
            // The desktop's file dialog can end without an answer (its
            // portal was restarted), and then LightLine would wait forever.
            // Elsewhere it is part of the program and always answers.
            let given_up = cfg!(target_os = "linux")
                && host(|host| host.picking.take().is_some()) == Some(true);
            if given_up {
                self.handle(|app, win| {
                    app.shown(win, Shown::Picked(Vec::new()));
                    After::Event
                });
                return;
            }
            self.overlay(|overlay, _| Did::Answered(overlay.cancelled()));
        } else {
            host(|host| host.close_asked = true);
        }
    }

    fn show_asked(&mut self) {
        let mut show = None;
        self.handle(|app, _| {
            show = app.take_show();
            After::Nothing
        });
        let (Some(show), Some((_, win))) = (show, &self.app) else {
            return;
        };
        let win = *win;
        // A menu that can't be shown was closed without a choice.
        let menu = matches!(show, Show::Popup(_));
        self.guarded(|| win.show(show));
        if menu && host(|host| host.overlay.is_none()).unwrap_or(false) {
            host(|host| host.answer = None);
            self.handle(|app, win| {
                app.shown(win, Shown::Chosen(None));
                After::Event
            });
        }
    }

    fn close(&mut self, events: &ActiveEventLoop) {
        if self.waiting() {
            return;
        }
        let mut close = false;
        self.handle(|app, win| {
            close = app.close_asked(win);
            After::Event
        });
        if close {
            self.saved = true;
            events.exit();
        }
    }
}

impl ApplicationHandler<Message> for Running {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.app.is_none()
            && let Err(error) = self.start(events)
        {
            self.failed = Some(error);
            events.exit();
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, message: Message) {
        match message {
            Message::Wake(wake) => {
                arrived(wake);
                self.handle(|app, win| {
                    app.woken(win, wake);
                    After::Event
                });
            }
            Message::Timer(timer) => self.handle(|app, win| {
                app.timer_due(win, timer);
                After::Event
            }),
            Message::Picked(picked) => {
                #[cfg(target_os = "macos")]
                super::mac::edit_menu(false);
                // One that LightLine stopped waiting for answers nothing.
                let expected = host(|host| {
                    let expected = host.picking == Some(picked.number);
                    if expected {
                        host.picking = None;
                    }
                    expected
                });
                if expected != Some(true) {
                    return;
                }
                let none_shown = picked.at_once && cfg!(target_os = "linux");
                self.handle(|app, win| {
                    app.shown(win, Shown::Picked(picked.paths));
                    if none_shown {
                        app.error(
                            win,
                            &"This desktop has no file dialog that LightLine can show. Install \
                              xdg-desktop-portal with the part for your desktop, such as \
                              xdg-desktop-portal-gtk, and sign in again.",
                        );
                    }
                    After::Event
                });
            }
            Message::Fonts => {
                if take_other_fonts() {
                    self.handle(|app, win| {
                        app.fonts_changed(win);
                        After::Event
                    });
                    self.fit_overlay();
                }
            }
            // `exiting` saves.
            Message::Quit => events.exit(),
            #[cfg(target_os = "macos")]
            Message::Menu(choice) => self.chosen(choice),
            #[cfg(target_os = "macos")]
            Message::Open(paths) => self.to_open.extend(paths),
            #[cfg(all(debug_assertions, target_os = "macos"))]
            Message::Check(order) => match super::check::carry_out(&order) {
                Some(super::check::Order::Shot(path)) => self.shot = Some(path),
                Some(super::check::Order::Wheel(lines)) => {
                    self.wheel(MouseScrollDelta::LineDelta(0.0, lines));
                }
                Some(super::check::Order::RightClick(x, y)) => {
                    let scale = host(|host| host.window.scale_factor()).unwrap_or(1.0);
                    self.mouse = Point {
                        x: (x * scale) as i32,
                        y: (y * scale) as i32,
                    };
                    self.mouse_moved();
                    self.pressed(MouseButton::Right);
                    self.released(MouseButton::Right);
                }
                None => {}
            },
            #[cfg(target_os = "macos")]
            Message::FullScreen(on) => {
                host(|host| {
                    host.full_screen = on;
                    host.redraw(host.whole());
                });
            }
        }
    }

    fn window_event(&mut self, _events: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => {
                // Not asked for: another window lay over this one, and
                // nothing kept what was under it (X11 without a compositor).
                // macOS keeps it, and asks a second time while it resizes.
                host(|host| {
                    if !std::mem::take(&mut host.redraw_asked) && !cfg!(target_os = "macos") {
                        let whole = host.whole();
                        host.damage.add(whole, whole);
                    }
                });
                self.handle(|app, win| {
                    app.advance_syntax(win);
                    app.paint(win);
                    After::Nothing
                });
                self.follow_caret();
                if !std::mem::replace(&mut self.fonts_asked, true) {
                    #[cfg(target_os = "macos")]
                    super::mac::after_first_paint();
                    load_other_fonts(|| send(Message::Fonts));
                }
            }
            // The same, when that came together with a redraw of our own.
            WindowEvent::Occluded(false) if !cfg!(target_os = "macos") => {
                host(|host| host.redraw(host.whole()));
            }
            WindowEvent::Resized(size) => {
                let size = (size.width as i32, size.height as i32);
                let changed = host(|host| {
                    let changed = (host.width, host.height) != size;
                    (host.width, host.height) = size;
                    host.damage = Damage::default();
                    host.redraw(host.whole());
                    changed
                });
                if changed == Some(true) {
                    self.fit_overlay();
                }
                self.handle(|app, win| {
                    app.resized(win);
                    After::Event
                });
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let dpi = dpi_of(scale_factor);
                host(|host| {
                    host.dpi = dpi;
                    host.redraw(host.whole());
                });
                self.handle(|app, win| {
                    app.scale_changed(win, dpi);
                    app.keep_cursor_visible(win);
                    After::Event
                });
                self.fit_overlay();
            }
            // While a dialog is up App isn't told: it looks when that is
            // answered.
            WindowEvent::Focused(focused) => {
                if !focused {
                    (self.left, self.middle) = (false, false);
                    self.compose("", None);
                }
                if !self.waiting() {
                    self.handle(|app, win| {
                        if focused {
                            app.focus_gained(win);
                        } else {
                            app.drag_cut_short(win);
                            app.focus_lost(win);
                            app.left_for_another_program(win);
                        }
                        After::Event
                    });
                }
            }
            WindowEvent::CloseRequested => self.close_requested(),
            WindowEvent::ModifiersChanged(keys) => self.keys = keys.state(),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key(event),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.compose(&text, cursor.map(|(start, _)| start));
            }
            WindowEvent::Ime(Ime::Disabled) => self.compose("", None),
            WindowEvent::Ime(Ime::Commit(text)) if !self.waiting() => self.handle(|app, win| {
                for unit in text.encode_utf16() {
                    app.typed(win, unit);
                }
                After::Caret
            }),
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = Point {
                    x: position.x.floor() as i32,
                    y: position.y.floor() as i32,
                };
                self.mouse_moved();
            }
            WindowEvent::CursorLeft { .. } => {
                if self.waiting() {
                    self.overlay(|overlay, window| {
                        overlay.mouse_at(Point { x: -1, y: -1 }, window)
                    });
                } else {
                    self.handle(|app, win| {
                        app.mouse_left(win);
                        After::Event
                    });
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                let button = self.meant(button, down);
                match button {
                    MouseButton::Left => self.left = down,
                    MouseButton::Middle => self.middle = down,
                    _ => {}
                }
                if down {
                    self.pressed(button);
                } else {
                    self.released(button);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            _ => {}
        }
    }

    /// LightLine ends: also when the display server is gone, or macOS' Dock
    /// or a logout quits it. Those don't ask, so unsaved work is kept.
    fn exiting(&mut self, _events: &ActiveEventLoop) {
        if !std::mem::replace(&mut self.saved, true) {
            self.handle(|app, _| {
                app.end_now();
                After::Nothing
            });
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.catch_up(events);
        #[cfg(all(debug_assertions, target_os = "macos"))]
        if host(|host| host.damage.is_empty()) == Some(true)
            && let Some(path) = self.shot.take()
            && let Some((app, _)) = &self.app
        {
            super::check::write_shot(&app.borrow(), &path);
        }
        // Asleep until something happens, or the next timer.
        events.set_control_flow(
            host(|host| host.next_due())
                .flatten()
                .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
        );
    }
}

/// A key was pressed on macOS, with `held`; mac_keys.rs says what it is
/// there. Whether LightLine took it.
#[cfg(target_os = "macos")]
fn mac_press(app: &mut App, win: Win, code: u32, held: ModifiersState, event: &KeyEvent) -> bool {
    let types = event
        .text
        .as_ref()
        .is_some_and(|text| !text.starts_with(char::is_control));
    let held = super::mac_keys::Held {
        command: held.super_key(),
        control: held.control_key(),
        option: held.alt_key(),
        shift: held.shift_key(),
    };
    let Some(held) = super::mac_keys::named(code, held, types) else {
        return false;
    };
    app.modifiers = held;
    let press = |app: &mut App, code: u32, held: Modifiers| {
        if (held.alt && !held.ctrl) || code == u32::from(VK_F10) {
            app.alt_key_pressed(win, code, event.repeat)
        } else {
            app.key_pressed(win, code)
        }
    };
    // The user's own shortcuts are the keys they name. Control alone names
    // none.
    if (held.ctrl || !held.control) && app.has_keybinding(code) {
        return press(app, code, held);
    }
    if code == u32::from(VK_BACK) && !held.shift && held.ctrl != held.alt && !box_has_keys(app) {
        if app.find_mode {
            app.delete_in_find_box(win, held.ctrl);
            return true;
        }
        // To the start of the line, for each caret, or what it has selected.
        if held.ctrl && !app.tab().read_only() {
            let carets = app.carets();
            let carets = carets.into_iter().map(super::mac_keys::to_line_start);
            app.set_carets(carets.collect(), 0);
            app.modifiers = Modifiers::default();
            return app.key_pressed(win, code);
        }
    }
    let Some((key, does)) = super::mac_keys::press(code, held, app.shell_has_keys()) else {
        return false;
    };
    app.modifiers = does;
    // A key that stands for another: that one's binding isn't its own.
    if (key, does) != (code, held) {
        app.replayed_modifiers = Some((does.ctrl, does.shift, does.alt));
    }
    let handled = press(app, key, does);
    app.replayed_modifiers = None;
    handled
}

/// Whether what is typed goes into a box or a list, not into the document or
/// the find box.
#[cfg(target_os = "macos")]
fn box_has_keys(app: &App) -> bool {
    app.shell_has_keys()
        || app.menu_bar.is_some()
        || app.menu_bar_focus.is_some()
        || app.run_choice.is_some()
        || app.run_config_panel.is_some()
        || app.ai_provider.is_some()
        || app.ai_typing()
        || app.rename_box.is_some()
        || app.explorer_input.is_some()
        || app.quick_open
        || app.search_input
        || app.commit_focus
        || app.settings_typing()
        || app.extensions_search_active
        || app.panel_focus
        || app.welcome
        || app.showing_diff()
}

/// The keys held, as App reads them. On macOS Command is what Ctrl is
/// elsewhere.
fn modifiers(keys: ModifiersState) -> Modifiers {
    let command = if cfg!(target_os = "macos") {
        keys.super_key()
    } else {
        keys.control_key()
    };
    Modifiers {
        ctrl: command,
        shift: keys.shift_key(),
        alt: keys.alt_key(),
        control: keys.control_key(),
        // AltGr is a key of its own here, not Ctrl and Alt.
        altgr_text: false,
    }
}

/// How many whole notches `turned` and what was left before make; the rest
/// is left for the next turn.
fn whole_notches(left: &mut f64, turned: f64) -> i32 {
    // Turned the other way: what was left doesn't hold that back.
    if turned * *left < 0.0 {
        *left = 0.0;
    }
    *left += turned;
    let whole = (*left / NOTCH).trunc();
    *left -= whole * NOTCH;
    whole.clamp(-50.0, 50.0) as i32
}

/// The edge or corner of `window` at `point`, `width` pixels wide. A corner
/// reaches further along each edge, to be easier to hit.
fn edge_of(point: Point, window: Rect, width: i32) -> Option<ResizeDirection> {
    let near = |distance: i32, reach: i32| (0..reach).contains(&distance);
    let from_right = window.right - 1 - point.x;
    let from_bottom = window.bottom - 1 - point.y;
    let on_edge = [point.x, point.y, from_right, from_bottom]
        .into_iter()
        .any(|distance| near(distance, width));
    if !on_edge {
        return None;
    }
    let corner = width * 3;
    let left = near(point.x, corner);
    let top = near(point.y, corner);
    let right = near(from_right, corner);
    let bottom = near(from_bottom, corner);
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        _ => ResizeDirection::South,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_turns_of_the_wheel_add_up() {
        let mut left = 0.0;
        assert_eq!(whole_notches(&mut left, 50.0), 0);
        assert_eq!(whole_notches(&mut left, 50.0), 0);
        assert_eq!(whole_notches(&mut left, 50.0), 1);
        assert_eq!(left, 30.0);
        assert_eq!(
            whole_notches(&mut left, -100.0),
            0,
            "starts over the other way"
        );
        assert_eq!(whole_notches(&mut left, -20.0), -1);
        assert_eq!(whole_notches(&mut left, 360.0), 3);
    }

    #[test]
    fn edges_and_corners_resize() {
        let window = Rect {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 700,
        };
        let at = |x, y| edge_of(Point { x, y }, window, 5);
        assert_eq!(at(0, 0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(12, 2), Some(ResizeDirection::NorthWest));
        assert_eq!(at(400, 4), Some(ResizeDirection::North));
        assert_eq!(at(400, 5), None);
        assert_eq!(at(999, 300), Some(ResizeDirection::East));
        assert_eq!(at(995, 699), Some(ResizeDirection::SouthEast));
        assert_eq!(at(3, 690), Some(ResizeDirection::SouthWest));
        assert_eq!(at(500, 699), Some(ResizeDirection::South));
    }
}
