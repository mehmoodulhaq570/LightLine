use super::accessibility;
use super::dialog::{DIALOG_ANSWER_MESSAGE, enable_native_dark_mode};
use super::fonts::warm_font_fallback;
use super::sys::*;
use super::win::SHOW_ASKED_MESSAGE;
use crate::windows_app::*;
use std::sync::atomic::AtomicIsize;

static EDITOR_WINDOW: AtomicIsize = AtomicIsize::new(0);
// Whether the last WM_SYSKEYDOWN was consumed by LightLine (see WM_SYSCHAR).
static SYSKEY_HANDLED: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn console_control(event: u32) -> i32 {
    if event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT {
        let hwnd = EDITOR_WINDOW.load(Ordering::Relaxed) as HWND;
        if !hwnd.is_null() {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
        return 1;
    }
    0
}

fn connect_parent_console(hwnd: Win) {
    unsafe {
        let attached = AttachConsole(ATTACH_PARENT_PROCESS) != 0;
        let console = GetConsoleWindow();
        if attached || !console.is_null() {
            EDITOR_WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
            // Launchers can pass down the inheritable "ignore Ctrl+C" setting.
            SetConsoleCtrlHandler(None, 0);
            SetConsoleCtrlHandler(Some(console_control), 1);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Windows calls this with its own handle; the code below takes a `Win`.
    let hwnd = Win(hwnd);
    if crash::crashed() {
        return unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) };
    }
    match crash::guard(|| handle_message(hwnd, msg, wparam, lparam)) {
        Some(result) => result,
        None => close_after_crash(hwnd),
    }
}

fn close_after_crash(hwnd: Win) -> ! {
    let app = unsafe { (GetWindowLongPtrW(hwnd.0, GWLP_USERDATA) as *const RefCell<App>).as_ref() };
    let message = crash::last_words(app);
    unsafe {
        MessageBoxW(
            hwnd.0,
            wide(&message).as_ptr(),
            wide("LightLine").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(1);
}

// Keyboard, mouse button and wheel messages: what can reach a handler that
// reads `App::modifiers`. Mouse moves are left out; none of their handlers do.
fn is_input_message(msg: u32) -> bool {
    matches!(
        msg,
        WM_KEYDOWN
            | WM_KEYUP
            | WM_SYSKEYDOWN
            | WM_SYSKEYUP
            | WM_CHAR
            | WM_SYSCHAR
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_MBUTTONDOWN
            | WM_MBUTTONUP
            | WM_XBUTTONDOWN
            | WM_XBUTTONUP
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
    )
}

fn held_modifiers() -> events::Modifiers {
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    let ctrl = down(VK_CONTROL);
    events::Modifiers {
        ctrl,
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
        control: ctrl,
        altgr_text: false,
    }
}

/// Whether `key`, pressed with the modifiers held now (Ctrl and Alt among
/// them), types a character on the keyboard layout in use. Windows reports
/// AltGr as Ctrl+Alt, so on German, French or Polish layouts these keys are
/// text that arrives as WM_CHAR, not Ctrl shortcuts.
fn altgr_types_text(key: u32) -> bool {
    unsafe {
        let mut state = [0u8; 256];
        if GetKeyboardState(state.as_mut_ptr()) == 0 {
            return false;
        }
        let layout = GetKeyboardLayout(0);
        let scan = MapVirtualKeyExW(key, MAPVK_VK_TO_VSC, layout);
        let mut out = [0u16; 8];
        // Flag 4 leaves the keyboard's state alone: a dead key pressed
        // before stays pending for the WM_CHAR this key makes.
        let count = ToUnicodeEx(
            key,
            scan,
            state.as_ptr(),
            out.as_mut_ptr(),
            out.len() as i32,
            4,
            layout,
        );
        is_typed_text(count, out[0])
    }
}

/// From ToUnicodeEx's result: a character (or a dead key, -1) that isn't a
/// control code. Layouts without AltGr give nothing or Ctrl's control codes.
fn is_typed_text(count: i32, first: u16) -> bool {
    count != 0 && first >= 0x20 && first != 0x7f
}

/// Where a mouse message says the mouse is, in the window.
fn mouse_point(lparam: LPARAM) -> Point {
    Point {
        x: (lparam as u32 & 0xffff) as i16 as i32,
        y: ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
    }
}

/// The same of a wheel message, which carries it in screen coordinates:
/// where the mouse was when the wheel turned.
fn wheel_point(hwnd: Win, lparam: LPARAM) -> Point {
    let mut point = mouse_point(lparam);
    unsafe { ScreenToClient(hwnd.0, point.win32_mut()) };
    point
}

fn handle_message(hwnd: Win, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    #[cfg(debug_assertions)]
    if msg == crash::CRASH_TEST_MESSAGE {
        panic!("crash test requested by a debug build's CRASH_TEST_MESSAGE");
    }
    // Remove the standard caption while retaining the thick resize frame.
    // LightLine paints and hit-tests its own workbench title bar below.
    if msg == WM_NCCALCSIZE {
        return 0;
    }
    if msg == WM_GETMINMAXINFO {
        let monitor = unsafe { MonitorFromWindow(hwnd.0, MONITOR_DEFAULTTONEAREST) };
        if !monitor.is_null() {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..unsafe { zeroed() }
            };
            if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
                let minmax = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                minmax.ptMaxPosition.x = info.rcWork.left - info.rcMonitor.left;
                minmax.ptMaxPosition.y = info.rcWork.top - info.rcMonitor.top;
                minmax.ptMaxSize.x = info.rcWork.right - info.rcWork.left;
                minmax.ptMaxSize.y = info.rcWork.bottom - info.rcWork.top;
                minmax.ptMaxTrackSize = minmax.ptMaxSize;
                return 0;
            }
        }
    }
    if msg == WM_DESTROY {
        EDITOR_WINDOW.store(0, Ordering::Relaxed);
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    // Screen readers ask for the window's UI Automation tree. Answered before
    // App is borrowed: the reply can arrive here again, nested.
    if msg == WM_GETOBJECT
        && let Some(result) = accessibility::get_object(hwnd, wparam, lparam)
    {
        return result;
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd.0, GWLP_USERDATA) as *mut RefCell<App> };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) };
    }
    let cell = unsafe { &*ptr };
    #[cfg(debug_assertions)]
    if msg == scroll_blit::SCROLL_CHECK_MESSAGE {
        return scroll_blit::check_for_test(hwnd, cell);
    }
    #[cfg(debug_assertions)]
    if msg == scroll_blit::SHOT_MESSAGE {
        return scroll_blit::shot_for_test(hwnd, cell, wparam);
    }
    // Shown with App free: the window paints behind it, and its messages find
    // App waiting for an answer, as behind LightLine's own dialogs.
    if msg == SHOW_ASKED_MESSAGE {
        let Ok(show) = cell.try_borrow_mut().map(|mut app| app.take_show()) else {
            // App is busy: later, or it would wait for an answer for ever.
            hwnd.show_asked();
            return 0;
        };
        if let Some(show) = show {
            let shown = hwnd.show(&show);
            if let Ok(mut app) = cell.try_borrow_mut() {
                app.shown(hwnd, shown);
            }
        }
        return 0;
    }
    let Ok(mut app) = cell.try_borrow_mut() else {
        return if msg == WM_CLOSE {
            0
        } else {
            unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
        };
    };
    // A dialog is up (ask.rs): only its answer and paints are handled; the
    // rest goes to Windows, as while the old blocking dialog held App. Timers
    // and wakes are kept for after it (events.rs).
    if app.awaiting_answer()
        && !matches!(msg, DIALOG_ANSWER_MESSAGE | WM_PAINT)
        && Wake::from_message(msg).is_none()
        && !(msg == WM_TIMER && Timer::from_id(wparam).is_some())
    {
        drop(app);
        return if msg == WM_CLOSE {
            0
        } else {
            unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
        };
    }
    // Input handlers read Ctrl, Shift and Alt from `App::modifiers`, never
    // from the OS, so each input message records them first. GetKeyState is
    // the state as of this message, which is what the handlers read before.
    if is_input_message(msg) {
        app.modifiers = held_modifiers();
        // Only asked with Ctrl and Alt both held, as before: the layout lookup
        // is for AltGr, which Windows reports as Ctrl+Alt.
        if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) && app.modifiers.ctrl && app.modifiers.alt {
            app.modifiers.altgr_text = altgr_types_text(wparam as u32);
        }
    }
    match msg {
        WM_ERASEBKGND => 1,
        #[cfg(debug_assertions)]
        minimap::GEOMETRY_TEST_MESSAGE => app.geometry_for_test(hwnd, wparam),
        #[cfg(debug_assertions)]
        screenshot::SETUP_MESSAGE => screenshot::setup(&mut app, hwnd, wparam),
        #[cfg(debug_assertions)]
        hot::HOVER_TEST_MESSAGE => {
            app.hover_for_test(
                hwnd,
                (lparam as u32 & 0xffff) as i16 as i32,
                ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            );
            0
        }
        WM_NCHITTEST => {
            let default_hit = unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) };
            if default_hit != HTCLIENT as LRESULT {
                return default_hit;
            }
            let mut point = Point {
                x: (lparam as u32 & 0xffff) as i16 as i32,
                y: ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            };
            unsafe { ScreenToClient(hwnd.0, point.win32_mut()) };
            if app.on_title_bar(hwnd, point) {
                HTCAPTION as LRESULT
            } else {
                HTCLIENT as LRESULT
            }
        }
        WM_PAINT => {
            app.advance_syntax(hwnd);
            app.paint(hwnd);
            0
        }
        WM_DPICHANGED => {
            app.scale_changed(hwnd, (wparam & 0xffff) as u32);
            let suggested = unsafe { &*(lparam as *const Rect) };
            unsafe {
                SetWindowPos(
                    hwnd.0,
                    null_mut(),
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            app.keep_cursor_visible(hwnd);
            0
        }
        WM_SIZE => {
            app.resized(hwnd);
            0
        }
        WM_SETFOCUS => {
            app.focus_gained(hwnd);
            0
        }
        WM_KILLFOCUS => {
            app.focus_lost(hwnd);
            0
        }
        WM_TIMER if let Some(timer) = Timer::from_id(wparam) => {
            app.timer_due(hwnd, timer);
            0
        }
        WM_APP.. if let Some(wake) = Wake::from_message(msg) => {
            app.woken(hwnd, wake);
            0
        }
        WM_SETTINGCHANGE
            if wparam == SPI_SETSCREENREADER as usize && accessibility::screen_reader_on() =>
        {
            accessibility::start(hwnd, app.focused);
            0
        }
        accessibility::ACCESSIBILITY_START_MESSAGE => {
            accessibility::start(hwnd, app.focused);
            0
        }
        WM_SETTINGCHANGE if wparam == SPI_SETCLIENTAREAANIMATION as usize => {
            app.system_animations = system_animations();
            0
        }
        DIALOG_ANSWER_MESSAGE => {
            app.answered(hwnd, wparam as isize);
            0
        }
        // Another program is being activated (not one of LightLine's own
        // dialogs or popups, which keep the app active).
        WM_ACTIVATEAPP => {
            if wparam == 0 {
                app.left_for_another_program(hwnd);
            }
            0
        }
        WM_SETCURSOR if (lparam as u32 & 0xffff) == HTCLIENT => {
            let mut point = Point::default();
            unsafe {
                GetCursorPos(point.win32_mut());
                ScreenToClient(hwnd.0, point.win32_mut());
            }
            if let Some(cursor) = app.cursor_at(hwnd, point) {
                hwnd.set_cursor(cursor);
            }
            1
        }
        WM_KEYDOWN => {
            if app.key_pressed(hwnd, wparam as u32) {
                0
            } else {
                drop(app);
                unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
            }
        }
        // Alt chords and F10 arrive as WM_SYSKEYDOWN instead of WM_KEYDOWN,
        // so without this Shift+Alt+F (Format Document), F10 (Step Over) and
        // Alt keys in the terminal never reached the key handler. Everything
        // else -- Alt+F4, Alt+Space -- keeps Windows' default behavior.
        WM_SYSKEYDOWN => {
            let repeat = lparam & (1 << 30) != 0;
            let handled = app.alt_key_pressed(hwnd, wparam as u32, repeat);
            SYSKEY_HANDLED.store(handled, Ordering::Relaxed);
            if handled {
                0
            } else {
                drop(app);
                unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
            }
        }
        // Alt released: tapped alone, it puts the keyboard on the menu bar
        // instead of Windows' invisible system-menu mode. After Ctrl+Alt
        // chords it arrives as WM_KEYUP.
        WM_SYSKEYUP | WM_KEYUP if wparam as u32 == VK_MENU as u32 => {
            if app.menu_alt_up(hwnd) {
                0
            } else {
                drop(app);
                unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
            }
        }
        // The WM_SYSCHAR that follows a handled Alt chord would otherwise
        // make Windows play its "no such menu" error sound.
        WM_SYSCHAR if SYSKEY_HANDLED.swap(false, Ordering::Relaxed) => 0,
        WM_CHAR => {
            app.typed(hwnd, wparam as u16);
            0
        }
        WM_LBUTTONDOWN => {
            app.left_press(hwnd, mouse_point(lparam));
            0
        }
        WM_MBUTTONDOWN => {
            app.menu_alt_interrupted();
            let point = mouse_point(lparam);
            app.middle_press(hwnd, point.x, point.y);
            0
        }
        WM_MBUTTONUP => {
            app.middle_release(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            // MK_LBUTTON and MK_MBUTTON.
            let (left, middle) = (wparam & 1 != 0, wparam & 0x10 != 0);
            app.mouse_moved(hwnd, mouse_point(lparam), left, middle);
            0
        }
        WM_LBUTTONUP => {
            app.left_release(hwnd, mouse_point(lparam));
            0
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            app.drag_cut_short(hwnd);
            0
        }
        WM_MOUSELEAVE => {
            app.mouse_left(hwnd);
            0
        }
        WM_RBUTTONUP => {
            let point = mouse_point(lparam);
            app.mouse_right_click(hwnd, point.x, point.y);
            0
        }
        WM_MOUSEWHEEL => {
            app.wheel(
                hwnd,
                wheel_point(hwnd, lparam),
                (wparam >> 16) as i16 as i32,
            );
            0
        }
        // A tilt wheel or a sideways touchpad swipe (positive: right).
        WM_MOUSEHWHEEL => {
            app.wheel_sideways(
                hwnd,
                wheel_point(hwnd, lparam),
                (wparam >> 16) as i16 as i32,
            );
            0
        }
        WM_CLOSE => {
            if app.close_asked(hwnd) {
                unsafe { DestroyWindow(hwnd.0) };
            }
            0
        }
        _ => {
            drop(app);
            unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
        }
    }
}

pub(in crate::windows_app) fn run() -> io::Result<()> {
    crash::install_hook();
    std::thread::spawn(warm_font_fallback);
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        enable_native_dark_mode();
        let com_initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let instance = GetModuleHandleW(null());
        let class = wide("LightLineWindow");
        let app_icons = AppIcons::new().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "LightLine icon could not be loaded",
            )
        })?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hIcon: app_icons.large.handle(),
            hIconSm: app_icons.small.handle(),
            hCursor: LoadCursorW(null_mut(), IDC_IBEAM),
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(io::Error::last_os_error());
        }
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            wide("LightLine").as_ptr(),
            WS_THICKFRAME,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1000,
            700,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let win = Win(hwnd);
        // Give the window its icons, not just its class. Programs that list
        // windows (taskbars, switchers) poll them with WM_GETICON, often every
        // second; with no answer to ICON_SMALL2 they ask again for ICON_SMALL,
        // waking LightLine twice per poll instead of once.
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_SMALL as WPARAM,
            app_icons.small.handle() as LPARAM,
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_BIG as WPARAM,
            app_icons.large.handle() as LPARAM,
        );
        win.set_dark_frame(true);
        let mut app = Box::new(RefCell::new(App::new(win, app_icons.hero)));
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (&mut *app as *mut RefCell<App>) as isize,
        );
        connect_parent_console(win);
        if accessibility::screen_reader_on() {
            accessibility::start(win, false);
        }
        app.borrow().update_title(win);
        ShowWindow(hwnd, SW_SHOW);
        // SetFocus would activate the window even when the launcher asked
        // for it to open without taking the foreground (SW_SHOWNOACTIVATE).
        win.take_keyboard();
        // Until it's open (or, with unsaved work to recover, until that's
        // answered), gaining focus (SetFocus above) and other early events
        // can't snapshot the still-empty editor over the saved session.
        app.borrow_mut().start(win);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            // Painting and moving the mouse change nothing it looks after.
            if !matches!(
                msg.message,
                WM_PAINT | WM_MOUSEMOVE | WM_NCMOUSEMOVE | WM_SETCURSOR
            ) && let Ok(mut app) = app.try_borrow_mut()
            {
                let moves_caret = matches!(
                    msg.message,
                    WM_KEYDOWN
                        | WM_SYSKEYDOWN
                        | WM_CHAR
                        | WM_LBUTTONDOWN
                        | WM_LBUTTONUP
                        | WM_RBUTTONDOWN
                        // A file may be open now, or another tab shown.
                        | SHOW_ASKED_MESSAGE
                        | DIALOG_ANSWER_MESSAGE
                );
                app.after_event(win, moves_caret);
            }
        }
        free_font(app.borrow().font);
        free_font(app.borrow().ui_font);
        free_font(app.borrow().small_font);
        free_font(app.borrow().brand_font);
        if com_initialized {
            CoUninitialize();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn altgr_characters_count_as_typed_text() {
        // `@`, `{` and `ą`, and a dead key (-1) such as AltGr+` on some layouts.
        assert!(is_typed_text(1, '@' as u16));
        assert!(is_typed_text(1, '{' as u16));
        assert!(is_typed_text(1, 0x0105));
        assert!(is_typed_text(-1, '`' as u16));
        // No character on this layout, or Ctrl's control codes.
        assert!(!is_typed_text(0, 0));
        assert!(!is_typed_text(1, 0x01));
        assert!(!is_typed_text(1, 0x7f));
    }
}
