//! Debug builds on macOS: how tools/mac_check.py drives LightLine. A CI runner
//! lets no script type, click or look at the screen, so LightLine takes its
//! orders itself, a line of JSON each, from the pipe that
//! LIGHTLINE_CHECK_PIPE names. Nothing here is in a release build.
//!
//! Keys and clicks become AppKit's own events and take the way real ones do
//! from there: menu bar, input method, winit. What isn't proven is how macOS
//! makes them from a keyboard, and what it shows on the screen: a picture is
//! the frame LightLine hands over.

use super::win::{Message, host, send};
use crate::windows_app::app::App;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send, runtime::AnyObject};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_foundation::{NSPoint, NSString};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// What is left for the event loop to do.
pub(super) enum Order {
    /// Writes what the window shows to this file.
    Shot(PathBuf),
    /// Turns the wheel by so many lines.
    Wheel(f32),
    /// Clicks with the right button, at this point in points. An event made
    /// here has the left button's number, whatever its kind.
    RightClick(f64, f64),
}

/// Takes orders, if a script gives any.
pub(super) fn listen() {
    let Some(path) = std::env::var_os("LIGHTLINE_CHECK_PIPE") else {
        return;
    };
    std::thread::spawn(move || {
        let Ok(pipe) = std::fs::File::open(path) else {
            return;
        };
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(order) => send(Message::Check(order)),
                Err(error) => eprintln!("LightLine: not an order: {line}: {error}"),
            }
        }
    });
}

/// Carries out `order`, as far as it can be done here.
pub(super) fn carry_out(order: &Value) -> Option<Order> {
    let thread = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(thread);
    let window = ns_window()?;
    let text = |key: &str| order[key].as_str().unwrap_or_default();
    let path = || PathBuf::from(text("path"));
    match text("do") {
        "shot" => return Some(Order::Shot(path())),
        "right click" => {
            return Some(Order::RightClick(
                order["x"].as_f64()?,
                order["y"].as_f64()?,
            ));
        }
        "wheel" => return Some(Order::Wheel(order["lines"].as_f64()? as f32)),
        "key" => {
            for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
                let event = key_event(&window, kind, order)?;
                deliver_key(&app, &window, &event);
            }
        }
        "mouse" => {
            let at = NSPoint::new(
                order["x"].as_f64()?,
                window.frame().size.height - order["y"].as_f64()?,
            );
            for kind in order["kinds"].as_array()? {
                let kind = match kind.as_str()? {
                    "move" => NSEventType::MouseMoved,
                    "down" => NSEventType::LeftMouseDown,
                    "up" => NSEventType::LeftMouseUp,
                    _ => return None,
                };
                let event =
                    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                        kind,
                        at,
                        held(order),
                        0.0,
                        window.windowNumber(),
                        None,
                        0,
                        1,
                        1.0,
                    )?;
                app.postEvent_atStart(&event, false);
            }
        }
        "hide" => app.hide(None),
        "show" => app.unhide(None),
        "state" => write(&path(), state(&app, &window).to_string().as_bytes()),
        other => eprintln!("LightLine: no such order: {other}"),
    }
    None
}

fn ns_window() -> Option<Retained<NSWindow>> {
    let view = host(|host| match host.window.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view),
        _ => None,
    })??;
    // SAFETY: winit's view, whose window is there as long as it is.
    unsafe {
        let view: &AnyObject = view.cast().as_ref();
        msg_send![view, window]
    }
}

fn held(order: &Value) -> NSEventModifierFlags {
    let names = order["held"].as_array().map_or(&[][..], Vec::as_slice);
    names
        .iter()
        .filter_map(Value::as_str)
        .map(|name| match name {
            "cmd" => NSEventModifierFlags::Command,
            "control" => NSEventModifierFlags::Control,
            "option" => NSEventModifierFlags::Option,
            "shift" => NSEventModifierFlags::Shift,
            // As the arrows and F keys come.
            "fn" => NSEventModifierFlags::Function,
            _ => NSEventModifierFlags::empty(),
        })
        .collect()
}

fn key_event(window: &NSWindow, kind: NSEventType, order: &Value) -> Option<Retained<NSEvent>> {
    let text = |key: &str| NSString::from_str(order[key].as_str().unwrap_or_default());
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind,
        NSPoint::new(0.0, 0.0),
        held(order),
        0.0,
        window.windowNumber(),
        None,
        &text("text"),
        &text("plain"),
        false,
        u16::try_from(order["code"].as_u64()?).ok()?,
    )
}

/// Hands `event` to the application, or where the application would hand it:
/// it drops keys while another program is in front.
fn deliver_key(app: &NSApplication, window: &NSWindow, event: &NSEvent) {
    if app.keyWindow().is_some() {
        app.postEvent_atStart(event, false);
        return;
    }
    let shortcut = event.r#type() == NSEventType::KeyDown
        && event
            .modifierFlags()
            .contains(NSEventModifierFlags::Command);
    let menus = app.mainMenu().filter(|_| shortcut);
    if !menus.is_some_and(|menus| menus.performKeyEquivalent(event)) {
        // As it is once the window was in front.
        if let Some(view) = window.contentView() {
            window.makeFirstResponder(Some(&view));
        }
        window.sendEvent(event);
    }
}

fn state(app: &NSApplication, window: &NSWindow) -> Value {
    let menus: Vec<Value> = app.mainMenu().map_or_else(Vec::new, |bar| {
        bar.itemArray()
            .iter()
            .map(|menu| {
                let items: Vec<String> = menu.submenu().map_or_else(Vec::new, |menu| {
                    let items = menu.itemArray();
                    items.iter().map(|item| item.title().to_string()).collect()
                });
                json!({"title": menu.title().to_string(), "items": items})
            })
            .collect()
    });
    let size = window.frame().size;
    host(|host| {
        json!({
            "active": app.isActive(),
            "in front": app.keyWindow().is_some(),
            "size": [size.width, size.height],
            "pixels": [host.width, host.height],
            "dpi": host.dpi,
            "full screen": host.full_screen,
            "minimized": window.isMiniaturized(),
            "menus": menus,
        })
    })
    .unwrap_or_default()
}

/// Writes what the window shows: width and height as two little-endian u32,
/// then BGRX pixels, as `screenshot::write_shot` does on Windows.
pub(super) fn write_shot(app: &App, path: &Path) {
    let Some(frame) = app.backbuffer.as_ref().map(|frame| frame.canvas()) else {
        return;
    };
    host(|host| {
        let whole = host.whole();
        let mut pixels = vec![0u32; (whole.right * whole.bottom) as usize];
        frame.copy_to(whole, &mut pixels, whole.right as usize);
        if let Some(composing) = &host.composing {
            composing.copy_to(whole, &mut pixels, whole);
        }
        if let Some(overlay) = &host.overlay {
            overlay.copy_to(whole, &mut pixels, whole);
        }
        let mut file = Vec::with_capacity(8 + pixels.len() * 4);
        file.extend((whole.right as u32).to_le_bytes());
        file.extend((whole.bottom as u32).to_le_bytes());
        file.extend(pixels.iter().flat_map(|pixel| pixel.to_le_bytes()));
        write(path, &file);
    });
}

/// All at once: the script waits for the file.
fn write(path: &Path, bytes: &[u8]) {
    let partial = path.with_extension("part");
    if let Err(error) =
        std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path))
    {
        eprintln!("LightLine: {}: {error}", path.display());
    }
}
