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
    // A dialog is up (ask.rs): only its answer and paints are handled, the
    // rest as while a blocking dialog held App above. Paints too were left
    // undone then, so the window behind a dialog showed the frame from before.
    if app.awaiting_answer() && msg != dialog::DIALOG_ANSWER_MESSAGE && msg != WM_PAINT {
        // A background wake isn't lost: it's sent again after the answer.
        if matches!(
            msg,
            WORKER_EVENT_MESSAGE
                | WATCHER_EVENT_MESSAGE
                | LSP_EVENT_MESSAGE
                | TERMINAL_EVENT_MESSAGE
                | DEBUG_EVENT_MESSAGE
                | AI_EVENT_MESSAGE
        ) {
            app.missed_wake(msg);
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
            let mut point = POINT {
                x: (lparam as u32 & 0xffff) as i16 as i32,
                y: ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            };
            unsafe { ScreenToClient(hwnd.0, &mut point) };
            let mut rect = RECT::default();
            unsafe { GetClientRect(hwnd.0, &mut rect) };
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
            hwnd.kill_timer(3);
            let suggested = unsafe { &*(lparam as *const RECT) };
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
            accessibility::focus_changed(true);
            app.focused = true;
            app.caret_on = true;
            hwnd.set_timer(1, 530);
            // Focus shows in more than the caret, so all of it is redrawn.
            hwnd.invalidate();

            app.poll_watcher(hwnd);
            app.recovery_tick();
            // Coming back to the window is when an outside commit, pull or
            // branch switch is most likely to have happened.
            app.refresh_git();
            0
        }
        WM_KILLFOCUS => {
            accessibility::focus_changed(false);
            app.focused = false;
            app.cancel_pending_chord(hwnd);
            app.dismiss_editor_context(hwnd);
            app.dismiss_more_menu(hwnd);
            app.menu_bar_focus_lost(hwnd);
            hwnd.kill_timer(1);
            hwnd.invalidate();

            0
        }
        WM_TIMER if wparam == 1 => {
            if app.focused {
                app.caret_on = !app.caret_on;
                app.invalidate_blink(hwnd);
            }
            0
        }
        WM_TIMER if wparam == 2 => {
            // Redraws whatever new colors arrived.
            app.advance_syntax(hwnd);
            0
        }
        WM_TIMER if wparam == git_history::GIT_CARD_TIMER => {
            app.git_card_timer(hwnd);
            0
        }
        WM_TIMER if wparam == minimap::MINIMAP_TIMER => {
            app.minimap_timer(hwnd);
            0
        }
        WM_TIMER if wparam == ai_chat::AI_REPAINT_TIMER => {
            app.ai_repaint_done(hwnd);
            0
        }
        WM_TIMER if wparam == claude_code_chat::CLAUDE_IDLE_TIMER => {
            app.claude_idle_done(hwnd);
            0
        }
        WM_TIMER if wparam == ai_composer::AI_COPIED_TIMER => {
            app.ai_copied_done(hwnd);
            0
        }
        WM_TIMER if wparam == INLAY_TIMER => {
            hwnd.kill_timer(INLAY_TIMER);
            app.request_inlay_hints();
            0
        }
        WM_TIMER if wparam == find_widget::FIND_COUNT_TIMER => {
            app.find_count_timer(hwnd);
            0
        }
        WM_TIMER if wparam == todo_highlight::TODO_TIMER => {
            app.todo_timer(hwnd);
            0
        }
        WM_TIMER if wparam == OCCURRENCE_TIMER => {
            hwnd.kill_timer(OCCURRENCE_TIMER);
            app.request_occurrences();
            0
        }
        WM_TIMER if wparam == 3 => {
            hwnd.invalidate();
            0
        }
        WORKER_EVENT_MESSAGE => {
            app.poll_workers(hwnd);
            0
        }
        WM_TIMER if wparam == 5 => {
            app.advance_sidebar(hwnd);
            0
        }
        WM_TIMER if wparam == motion::TERMINAL_TIMER => {
            app.advance_terminal(hwnd);
            0
        }
        WM_TIMER if wparam == motion::SCROLL_TIMER => {
            app.advance_glide(hwnd);
            0
        }
        WM_TIMER if wparam == motion::POPUP_TIMER => {
            app.advance_popup_fade(hwnd);
            0
        }
        WM_TIMER if wparam == motion::HOVER_TIMER => {
            app.advance_hot_fade(hwnd);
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
        WM_TIMER if wparam == 6 => {
            app.begin_mouse_hover(hwnd);
            0
        }
        WATCHER_EVENT_MESSAGE => {
            app.poll_watcher(hwnd);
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
        WM_TIMER if wparam == background_save::SAVE_COPY_TIMER => {
            app.save_copy_timer(hwnd);
            0
        }
        WM_TIMER if wparam == auto_save::AUTO_SAVE_TIMER => {
            app.auto_save_timer(hwnd);
            0
        }
        WM_TIMER if wparam == session::RECOVERY_COPY_TIMER => {
            app.recovery_copy_timer();
            0
        }
        WM_TIMER if wparam == RECOVERY_TIMER => {
            hwnd.kill_timer(RECOVERY_TIMER);
            app.recovery_armed.set(false);
            app.recovery_tick();
            0
        }
        WM_TIMER if wparam == GUTTER_DIFF_TIMER => {
            // Changed-line marks only show in the code panes' gutters, and
            // outside git (or in an untracked file) they rarely change.
            let marks = |app: &App| {
                app.doc()
                    .path
                    .as_ref()
                    .and_then(|path| app.git_diff_cache.get(path).cloned())
            };
            let before = marks(&app);
            app.repaint_only(hwnd, &[], |app| app.start_gutter_diff());
            if marks(&app) != before {
                let panes = app.editor_area(hwnd, false);
                hwnd.invalidate_rect(&panes);
            }
            0
        }
        WM_TIMER if wparam == MARKDOWN_TIMER => {
            hwnd.kill_timer(MARKDOWN_TIMER);
            hwnd.invalidate();

            0
        }
        WM_TIMER if wparam == STATUS_TIMER => {
            hwnd.kill_timer(STATUS_TIMER);
            hwnd.invalidate();

            0
        }
        LSP_EVENT_MESSAGE => {
            app.poll_lsp(hwnd);
            0
        }
        TERMINAL_EVENT_MESSAGE => {
            app.poll_terminal(hwnd);
            0
        }
        DEBUG_EVENT_MESSAGE => {
            app.poll_debug(hwnd);
            0
        }
        AI_EVENT_MESSAGE => {
            app.poll_ai(hwnd);
            0
        }
        WM_SETCURSOR if (lparam as u32 & 0xffff) == HTCLIENT => {
            unsafe {
                let mut point = POINT::default();
                GetCursorPos(&mut point);
                ScreenToClient(hwnd.0, &mut point);
                if app.run_config_panel.is_some() {
                    app.run_config_hover(hwnd, point.x, point.y);
                    return 1;
                }
                if app.ai_provider.is_some() {
                    app.ai_provider_hover(hwnd, point.x, point.y);
                    return 1;
                }
                let over_ai = app.ai_assistant_visible
                    && !app.welcome
                    && !app.quick_open
                    && point.x >= app.editor_right(hwnd)
                    && !app.on_ai_edge(hwnd, point.x);
                // The message box and the popups' search boxes take typing;
                // the conversation's text can be selected.
                let over_ai_input = over_ai
                    && ({
                        let hits = app.ai.hits.borrow();
                        [hits.composer, hits.model_search, hits.history_search]
                            .into_iter()
                            .flatten()
                            .any(|rect| {
                                point.x >= rect.left
                                    && point.x < rect.right
                                    && point.y >= rect.top
                                    && point.y < rect.bottom
                            })
                    } || app.ai_over_text(point.x, point.y));
                let over_lens = !app.welcome
                    && !app.quick_open
                    && point.y >= app.editor_top()
                    && point.y < app.editor_area(hwnd, false).bottom
                    && point.x >= app.editor_left()
                    && point.x < app.editor_right(hwnd)
                    && app
                        .lens_at(hwnd, app.pane_at_x(hwnd, point.x), point.x, point.y)
                        .is_some();
                let cursor = LoadCursorW(
                    null_mut(),
                    if over_lens {
                        IDC_HAND
                    } else if over_ai_input {
                        IDC_IBEAM
                    } else if over_ai {
                        IDC_ARROW
                    } else if app.terminal_resizing
                        || (app.terminal_visible
                            && (point.y - app.terminal_top(hwnd)).abs() <= app.scale(4))
                    {
                        IDC_SIZENS
                    } else if app.divider_dragging
                        || app.sidebar_dragging
                        || app.ai_dragging
                        || app.on_ai_edge(hwnd, point.x)
                        || app.split_divider_at(hwnd, point.x, point.y)
                        || (app.sidebar_width > 0
                            && app.sidebar_started.is_none()
                            && (point.x - app.editor_left()).abs() <= app.scale(4))
                    {
                        IDC_SIZEWE
                    } else if app.welcome
                        || app.quick_open
                        || app.scrollbar_grab.is_some()
                        || app.scrollbar_at(hwnd, point.x, point.y).is_some()
                        || app.minimap_grab.is_some()
                        || app.minimap_at(hwnd, point.x, point.y).is_some()
                        || app.showing_diff()
                        || point.y < app.editor_top()
                        || point.x < app.editor_left()
                        || {
                            let mut rect = RECT::default();
                            GetClientRect(hwnd.0, &mut rect);
                            point.y
                                >= rect.bottom
                                    - app.scale(
                                        STATUS
                                            + if app.terminal_visible {
                                                app.terminal_height
                                            } else {
                                                0
                                            },
                                    )
                        }
                    {
                        IDC_ARROW
                    } else {
                        IDC_IBEAM
                    },
                );
                SetCursor(if cursor.is_null() {
                    LoadCursorW(null_mut(), IDC_ARROW)
                } else {
                    cursor
                });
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
            // Alt held for Alt+Click or Shift+Alt+drag isn't a tap on Alt.
            app.menu_alt_interrupted();
            app.cancel_pending_chord(hwnd);
            let shift = app.modifiers.shift;
            app.mouse_click(
                hwnd,
                (lparam as u32 & 0xffff) as i16 as i32,
                ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
                shift,
            );
            0
        }
        WM_MBUTTONDOWN => {
            app.menu_alt_interrupted();
            app.middle_press(
                hwnd,
                (lparam as u32 & 0xffff) as i16 as i32,
                ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            );
            0
        }
        WM_MBUTTONUP => {
            if std::mem::take(&mut app.column_dragging) {
                unsafe { ReleaseCapture() };
            }
            0
        }
        // A column drag with the middle button holds MK_MBUTTON, not MK_LBUTTON.
        WM_MOUSEMOVE if app.column_dragging && wparam & 0x0011 != 0 => {
            app.mouse_drag(
                hwnd,
                (lparam as u32 & 0xffff) as i16 as i32,
                ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            );
            0
        }
        WM_MOUSEMOVE => {
            if (app.dragging
                || app.scrollbar_grab.is_some()
                || app.minimap_grab.is_some()
                || app.problem_scrollbar_grab.is_some()
                || app.divider_dragging
                || app.tab_drag.is_some()
                || app.sidebar_dragging
                || app.ai_dragging
                || app.ai.selecting
                || app.ai.picking
                || app.terminal_resizing
                || app.terminal_selecting)
                && wparam & 1 != 0
            {
                app.mouse_drag(
                    hwnd,
                    (lparam as u32 & 0xffff) as i16 as i32,
                    ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
                );
            } else {
                app.mouse_hover_move(
                    hwnd,
                    (lparam as u32 & 0xffff) as i16 as i32,
                    ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
                );
            }
            0
        }
        WM_LBUTTONUP => {
            app.run_config_end_drag();
            app.minimap_grab = None;
            if app.problem_scrollbar_grab.take().is_some() {
                // Released away from it, the scrollbar is no longer under the
                // mouse.
                app.problem_scrollbar_hover = false;
                app.invalidate_problems(hwnd);
            }
            if app.scrollbar_grab.take().is_some() {
                app.invalidate_scrollbar(hwnd, app.focused_pane);
                // Released away from the scrollbar, it's no longer under the
                // mouse; the move that would say so came while it was held.
                // Released on it, it is, and the mouse capture may have ended
                // the watch for the mouse leaving the window: set it again.
                let over = app.scrollbar_at(
                    hwnd,
                    (lparam as u32 & 0xffff) as i16 as i32,
                    ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
                );
                app.scrollbar_hover = None;
                app.set_scrollbar_hover(hwnd, over);
            }
            app.dragging = false;
            app.column_dragging = false;
            app.divider_dragging = false;
            app.end_tab_drag();
            app.sidebar_dragging = false;
            if std::mem::take(&mut app.ai_dragging) {
                // The edge's accent line goes.
                hwnd.invalidate();
            }
            app.ai.selecting = false;
            app.ai.picking = false;
            app.ai.claude_thumb_grab = None;
            app.terminal_resizing = false;
            // Selection itself (anchor/end) stays put so it's still visible
            // and copyable with Ctrl+Shift+C after releasing the mouse.
            app.terminal_selecting = false;
            unsafe {
                ReleaseCapture();
            }
            0
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            app.run_config_end_drag();
            // WM_LBUTTONUP has already cleared these before its ReleaseCapture
            // sends WM_CAPTURECHANGED, so only repaint when a drag was cut short.
            let was_dragging = app.dragging
                || app.divider_dragging
                || app.sidebar_dragging
                || app.ai_dragging
                || app.terminal_resizing
                || app.terminal_selecting;
            app.dragging = false;
            app.column_dragging = false;
            app.divider_dragging = false;
            app.end_tab_drag();
            app.sidebar_dragging = false;
            app.ai_dragging = false;
            app.ai.selecting = false;
            app.ai.picking = false;
            app.ai.claude_thumb_grab = None;
            app.terminal_resizing = false;
            app.terminal_selecting = false;
            app.problem_scrollbar_grab = None;
            app.minimap_grab = None;
            if app.scrollbar_grab.take().is_some() {
                app.invalidate_scrollbar(hwnd, app.focused_pane);
            }
            if was_dragging {
                hwnd.invalidate();
            }
            0
        }
        WM_MOUSELEAVE => {
            app.set_scrollbar_hover(hwnd, None);
            app.clear_hot(hwnd);
            0
        }
        WM_RBUTTONUP => {
            let x = (lparam as u32 & 0xffff) as i16 as i32;
            let y = ((lparam as u32 >> 16) & 0xffff) as i16 as i32;
            app.mouse_right_click(hwnd, x, y);
            0
        }
        WM_MOUSEWHEEL => {
            if app.run_choice.is_some() {
                app.run_choice_key(
                    hwnd,
                    if (wparam >> 16) as i16 > 0 {
                        VK_UP as u32
                    } else {
                        VK_DOWN as u32
                    },
                );
                return 0;
            }
            // Where the mouse was when the wheel turned, in client
            // coordinates: the message carries it in screen coordinates.
            let mut point = POINT {
                x: (lparam as u32 & 0xffff) as i16 as i32,
                y: ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            };
            unsafe { ScreenToClient(hwnd.0, &mut point) };
            if app.run_config_panel.is_some() {
                app.run_config_scroll(hwnd, (wparam >> 16) as i16 as i32, point.x);
                return 0;
            }
            if app.ai_provider.is_some() {
                app.ai_provider_scroll(hwnd, (wparam >> 16) as i16 as i32);
                return 0;
            }
            if app.editor_context.is_some() {
                return 0;
            }
            if app.menu_bar.is_some() {
                app.close_menu_bar(hwnd);
                return 0;
            }
            app.cancel_rename(hwnd);
            app.dismiss_code_actions(hwnd);
            app.hide_signature(hwnd);
            let delta = (wparam >> 16) as i16;
            if app.quick_open {
                app.scroll_quick_open(hwnd, delta as i32);
                return 0;
            }
            // Over the Assistant panel the wheel scrolls the conversation,
            // never the editor or terminal beside it.
            if app.ai_assistant_visible && !app.welcome && point.x >= app.editor_right(hwnd) {
                app.ai_scroll(hwnd, delta as i32);
                return 0;
            }
            let mut rect = RECT::default();
            unsafe { GetClientRect(hwnd.0, &mut rect) };
            if app.scroll_problems(hwnd, point.x, point.y, if delta > 0 { -3 } else { 3 })
                || app.scroll_debug_console(hwnd, point.x, point.y, if delta > 0 { -3 } else { 3 })
            {
                return 0;
            }
            if app.terminal_visible
                && point.x >= app.editor_left()
                && point.y >= app.terminal_top(hwnd)
            {
                // Over the Problems or Debug Console tab strip: nothing to
                // scroll.
                if matches!(
                    app.terminal_tab,
                    TerminalTab::Problems | TerminalTab::DebugConsole
                ) {
                    return 0;
                }

                app.scroll_terminal(hwnd, delta as i32);
                return 0;
            }
            if app.sidebar_width > 0 && point.x >= app.scale(RAIL) && point.x < app.editor_left() {
                if !app.explorer_visible {
                    return 0;
                }
                if app.side_view == SideView::Settings {
                    app.scroll_settings_panel(hwnd, delta as i32);
                    return 0;
                }
                if app.side_view == SideView::Extensions {
                    // Installed, featured and in use are one list.
                    let max = app
                        .extension_rows()
                        .len()
                        .saturating_sub(app.extensions_visible_rows(hwnd));
                    app.extensions_first = if delta > 0 {
                        app.extensions_first.saturating_sub(1)
                    } else {
                        (app.extensions_first + 1).min(max)
                    };
                    app.forget_extensions_hot_row(hwnd);
                    hwnd.invalidate();
                    return 0;
                }
                if app.side_view == SideView::Debug {
                    // Variables, call stack and breakpoints are one list.
                    let max = app
                        .debug_rows()
                        .len()
                        .saturating_sub(app.debug_visible_rows(hwnd));
                    app.debug_first = if delta > 0 {
                        app.debug_first.saturating_sub(3)
                    } else {
                        (app.debug_first + 3).min(max)
                    };
                    app.forget_debug_hot_row(hwnd);
                    hwnd.invalidate();
                    return 0;
                }
                if app.side_view != SideView::Files {
                    // Every list scrolls by whole rows, and the source control
                    // list mixes headers, files and commits, so its bound and
                    // its page size come from the row model itself.
                    let (count, visible) = match app.side_view {
                        SideView::Search => (
                            app.search_results.len(),
                            ((rect.bottom
                                - app.scale(STATUS + WORKBENCH_HEADER)
                                - app.search_list_top())
                                / app.scale(48).max(1))
                            .max(1) as usize,
                        ),
                        SideView::Review => (app.git_rows().len(), app.git_visible_rows(hwnd)),
                        _ => (
                            app.changes.len(),
                            ((rect.bottom - app.scale(STATUS + WORKBENCH_HEADER + 113))
                                / app.scale(EXPLORER_ROW).max(1))
                            .max(1) as usize,
                        ),
                    };
                    let max = count.saturating_sub(visible);
                    app.panel_first = if delta > 0 {
                        app.panel_first.saturating_sub(3)
                    } else {
                        (app.panel_first + 3).min(max)
                    };
                    app.forget_git_hot_row(hwnd);
                    hwnd.invalidate();
                    return 0;
                }
                let visible = ((rect.bottom
                    - app.scale(STATUS + WORKBENCH_HEADER + EXPLORER_TOP + 38))
                    / app.scale(EXPLORER_ROW).max(1))
                .max(1) as usize;
                let max_first = app.explorer_rows().len().saturating_sub(visible);
                app.explorer_first_row = if delta > 0 {
                    app.explorer_first_row.saturating_sub(3)
                } else {
                    (app.explorer_first_row + 3).min(max_first)
                };
                hwnd.invalidate();
                return 0;
            }
            if app.showing_diff() && point.x >= app.editor_left() {
                let visible = ((rect.bottom - app.scale(STATUS) - app.editor_top())
                    / app.line_height.max(1))
                .max(1) as usize;
                let max = app.diff_rows.len().saturating_sub(visible);
                app.diff_first = if delta > 0 {
                    app.diff_first.saturating_sub(3)
                } else {
                    (app.diff_first + 3).min(max)
                };
                hwnd.invalidate();
                return 0;
            }
            // The wheel scrolls the pane under the mouse, as in VS Code, and
            // leaves the focus where it is. Focusing that pane switched the
            // active tab: scrolling a preview beside its file hid the file's
            // preview button, and closed the find box.
            let pane =
                if app.split_visible && point.x >= app.editor_left() && point.y >= app.editor_top()
                {
                    usize::from(point.x >= app.pane_divider(hwnd))
                } else {
                    app.focused_pane
                };
            // A Markdown preview scrolls by pixels, not document lines.
            if app.tabs[app.tab_for_pane(pane)].markdown.is_some() {
                let pixels = -(delta as i32) * app.scale(48) / 120;
                app.scroll_markdown(hwnd, pane, pixels);
                return 0;
            }
            // Shift+wheel scrolls sideways, as in VS Code (hscroll.rs):
            // turning it down goes towards the lines' ends.
            if app.modifiers.shift {
                app.wheel_sideways(hwnd, point, -(delta as i32));
                return 0;
            }
            // Scroll by screen rows: a wrapped line has several, a folded
            // block one. Only the code panes are redrawn, and mostly not
            // even those (scroll_blit.rs).
            if delta != 0 {
                app.glide_scroll(hwnd, pane, if delta > 0 { -3 } else { 3 });
            }
            0
        }
        // A tilt wheel or a sideways touchpad swipe (positive: right).
        WM_MOUSEHWHEEL => {
            let mut point = POINT {
                x: (lparam as u32 & 0xffff) as i16 as i32,
                y: ((lparam as u32 >> 16) & 0xffff) as i16 as i32,
            };
            unsafe { ScreenToClient(hwnd.0, &mut point) };
            app.wheel_sideways(hwnd, point, (wparam >> 16) as i16 as i32);
            0
        }
        WM_CLOSE => {
            if app.can_close_window(hwnd) {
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

// The first character drawn that Segoe UI lacks (the split icon's │, the
// branch ⑂, ✓, ▾...) makes Windows find and load a fallback font, which
// took 14 ms of the first paint. Drawn here first, on another thread, that
// happens while the window is being created and activated instead.
fn warm_font_fallback() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return;
        }
        let face = wide("Segoe UI");
        let font = CreateFontW(-14, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let old = SelectObject(dc, font);
        let text: Vec<u16> = "\u{2502}\u{2442}\u{2713}\u{25be}\u{2601}"
            .encode_utf16()
            .collect();
        ExtTextOutW(
            dc,
            0,
            0,
            0,
            null(),
            text.as_ptr(),
            text.len() as u32,
            null(),
        );
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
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
            hIcon: app_icons.large,
            hIconSm: app_icons.small,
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
            app_icons.small as LPARAM,
        );
        SendMessageW(
            hwnd,
            WM_SETICON,
            ICON_BIG as WPARAM,
            app_icons.large as LPARAM,
        );
        let dark_titlebar: i32 = 1;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark_titlebar as *const i32 as *const std::ffi::c_void,
            size_of::<i32>() as u32,
        );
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
        take_keyboard(win);
        if let Some(path) = std::env::args_os().nth(1) {
            if workflow::load_session()
                .tabs
                .iter()
                .any(|tab| tab.recovery.is_some())
            {
                app.borrow_mut().restore_session(win);
            }
            // A folder (Explorer's "Open with LightLine", `lightline .`)
            // becomes the workspace; anything else opens as a file.
            let path = PathBuf::from(path);
            if path.is_dir() {
                app.borrow_mut().set_workspace(win, path);
            } else {
                app.borrow_mut().open(win, Some(path));
            }
        } else {
            app.borrow_mut().restore_session(win);
        }
        // Until now, gaining focus (SetFocus above) and other early events
        // could not snapshot the still-empty editor over the saved session.
        app.borrow_mut().restoring = false;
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
            // Keys and clicks are what move the caret: the uses of the name
            // at it are looked up again once it rests.
            if matches!(
                msg.message,
                WM_KEYDOWN
                    | WM_SYSKEYDOWN
                    | WM_CHAR
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_RBUTTONDOWN
            ) && let Ok(mut app) = app.try_borrow_mut()
            {
                app.track_caret(win);
                app.check_tag_pair(win);
                app.check_sticky(win);
            }
            // Whatever changed the text, its colors or the view (keys, a
            // reload, a language server's edit, a timer's syntax pass), the
            // minimap is redrawn if what it shows changed.
            if !matches!(
                msg.message,
                WM_PAINT | WM_MOUSEMOVE | WM_NCMOUSEMOVE | WM_SETCURSOR
            ) && let Ok(app) = app.try_borrow()
            {
                app.check_minimap(win);
                app.check_brackets(win);
                app.check_lenses(win);
                app.check_status(win);
            }
        }
        DeleteObject(app.borrow().font);
        DeleteObject(app.borrow().ui_font);
        DeleteObject(app.borrow().small_font);
        DeleteObject(app.borrow().brand_font);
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
