use super::*;

static EDITOR_WINDOW: AtomicIsize = AtomicIsize::new(0);
// Whether the last WM_SYSKEYDOWN was consumed by LightLine (see WM_SYSCHAR).
static SYSKEY_HANDLED: AtomicBool = AtomicBool::new(false);
// The WM_CHAR code (13 or 9) of an Enter/Tab the key handler consumed.
static CONSUMED_CHAR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
// CONSUMED_CHAR for "whatever character this key makes" (a two-step
// shortcut's keys, keybindings.rs).
const ANY_CHAR: u32 = u32::MAX;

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
    crash::guard(hwnd, msg, wparam, lparam, || {
        handle_message(hwnd, msg, wparam, lparam)
    })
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

fn held_modifiers() -> super::events::Modifiers {
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    super::events::Modifiers {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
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
    let Ok(mut app) = cell.try_borrow_mut() else {
        return if msg == WM_CLOSE {
            0
        } else {
            unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
        };
    };
    // A dialog is up (ask.rs): only its answer and paints are handled; the
    // rest goes to Windows, as while the old blocking dialog held App.
    if app.awaiting_answer() && msg != dialog::DIALOG_ANSWER_MESSAGE && msg != WM_PAINT {
        // A background wake isn't lost: it's sent again after the answer.
        if let Some(wake) = Wake::from_message(msg) {
            app.missed_wake(wake);
            return 0;
        }
        // Nor does a timer keep firing meanwhile: it goes on after it.
        if msg == WM_TIMER
            && let Some(timer) = Timer::from_id(wparam)
        {
            hwnd.pause_timer(timer);
            return 0;
        }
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
            let rect = hwnd.client_rect();
            let controls_left = rect.right - app.scale(46 * 3);
            let command = app.command_center_rect(hwnd);
            let over_command = point.x >= command.left
                && point.x < command.right
                && point.y >= command.top
                && point.y < command.bottom;
            if point.y >= 0
                && point.y < app.chrome_top()
                && point.x >= app.menu_bar_right(hwnd)
                && point.x < controls_left
                && !over_command
            {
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
            app.set_dpi((wparam & 0xffff) as u32);
            app.transition = None;
            hwnd.kill_timer(Timer::Crossfade);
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
            app.keep_cursor_visible(hwnd);
            let count = app.visible_tab_count(hwnd);
            if app.active >= app.tab_first + count {
                app.tab_first = app.active + 1 - count;
            }
            app.resize_terminal_to_fit(hwnd);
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
            app.system_animations = motion::system_animations();
            0
        }
        dialog::DIALOG_ANSWER_MESSAGE => {
            app.answered(hwnd, wparam as isize);
            0
        }
        // Another program is being activated (not one of LightLine's own
        // dialogs or popups, which keep the app active).
        WM_ACTIVATEAPP => {
            if wparam == 0 {
                app.auto_save_on_focus_change(hwnd, AutoSaveReason::WindowSwitch);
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
            app.finish_popup_fade(hwnd);
            let key = wparam as u32;
            app.menu_alt_interrupted();
            // The commit card would be drawn over by the editor's fast paint.
            app.hide_git_card(hwnd);
            if app.key(hwnd, key) {
                // The editor inserts newlines and tabs from WM_CHAR. When a
                // handler consumed Enter or Tab instead (running a palette
                // command, accepting a completion, confirming an Explorer
                // rename), the WM_CHAR TranslateMessage generates for it must
                // not reach the editor as an extra newline or tab.
                let consumed = if app.take_chord_char() {
                    ANY_CHAR
                } else if key == VK_RETURN as u32 {
                    13
                } else if key == VK_TAB as u32 {
                    9
                } else {
                    0
                };
                CONSUMED_CHAR.store(consumed, Ordering::Relaxed);
                0
            } else {
                CONSUMED_CHAR.store(0, Ordering::Relaxed);
                drop(app);
                unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
            }
        }
        // Alt chords and F10 arrive as WM_SYSKEYDOWN instead of WM_KEYDOWN,
        // so without this Shift+Alt+F (Format Document), F10 (Step Over) and
        // Alt keys in the terminal never reached the key handler. Everything
        // else -- Alt+F4, Alt+Space -- keeps Windows' default behavior.
        WM_SYSKEYDOWN => {
            app.finish_popup_fade(hwnd);
            let key = wparam as u32;
            let shift = app.modifiers.shift;
            // The menu bar (menu_bar.rs): Alt held underlines the access
            // letters (not again on auto-repeat), Alt+F, Alt+E... open menus.
            if key == VK_MENU as u32 {
                if lparam & (1 << 30) == 0 {
                    app.menu_alt_down(hwnd);
                }
            } else if app.has_keybinding(key) {
                // keybindings.json: beats the menus' Alt+F, Alt+E...
                let handled = app.key(hwnd, key);
                // Alt keys make WM_SYSCHAR, which isn't typed anyway.
                app.take_chord_char();
                SYSKEY_HANDLED.store(handled, Ordering::Relaxed);
                if handled {
                    return 0;
                }
            } else if app.menu_bar_alt_key(hwnd, key, shift) {
                SYSKEY_HANDLED.store(true, Ordering::Relaxed);
                return 0;
            }
            let routed = key == VK_F10 as u32
                // Shift+Alt+F (Format Document), Shift+Alt+O (Organize Imports),
                // Shift+Alt+H (Show Incoming Calls).
                || (shift && matches!(key, 0x46 | 0x48 | 0x4F))
                // Alt+Enter: Replace All in the find box.
                || (key == VK_RETURN as u32 && app.find_mode)
                // Alt+C, Alt+W, Alt+R: the find box's and Search panel's toggles.
                || ((app.find_mode || app.search_input)
                    && !shift
                    && matches!(key, 0x43 | 0x57 | 0x52))
                // Alt+Z: toggle word wrap, as in VS Code.
                || (key == 0x5A && !shift && !app.terminal_focus)
                // Alt+\: inline AI completion
                || ((key == VK_OEM_5 as u32 || key == 0xDC) && !shift && !app.terminal_focus)
                || (app.terminal_focus
                    && key != VK_F4 as u32
                    && key != VK_SPACE as u32
                    && key != VK_MENU as u32);
            let handled = routed && app.key(hwnd, key);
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
            app.finish_popup_fade(hwnd);
            let consumed = CONSUMED_CHAR.swap(0, Ordering::Relaxed);
            if consumed == 0 || (consumed != ANY_CHAR && consumed != wparam as u32) {
                app.character(hwnd, wparam as u16);
            }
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
            if std::mem::take(&mut app.close_confirmed)
                || app.can_close_window(hwnd, Closing::Window)
            {
                if !app.flush_session(hwnd) {
                    return 0;
                }
                app.stop_terminal_for_close();
                unsafe {
                    DestroyWindow(hwnd.0);
                }
            }
            0
        }
        _ => {
            drop(app);
            unsafe { DefWindowProcW(hwnd.0, msg, wparam, lparam) }
        }
    }
}

pub fn run() -> io::Result<()> {
    crash::install_hook();
    std::thread::spawn(warm_font_fallback);
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        dialog::enable_native_dark_mode();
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
        app.borrow_mut()
            .start_session(win, std::env::args_os().nth(1).map(PathBuf::from));
        // No shell starts here: launching PowerShell (and its profile) on every
        // start cost startup time, hid the Welcome screen and took keyboard
        // focus from the editor. Ctrl+` starts the first terminal on demand.
        // Reported only now: opening the startup file or session sets its own
        // status, which would otherwise replace this straight away.
        if let Err(error) = lightline::settings::Settings::try_load() {
            app.borrow_mut().status = error;
        }
        app.borrow_mut().load_keybindings_at_start();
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
