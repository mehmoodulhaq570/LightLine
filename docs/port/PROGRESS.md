# Linux and macOS port: progress

Follows [PLAN.md](PLAN.md). Updated in every port PR. To continue in a new session: read this file, then pick up the first item that isn't **merged**.

## The idea in plain words

Think of a power plug and a socket.

**Before:** the editor's code was wired straight into Windows. Each time it wanted to draw a letter, open a dialog or redraw the screen, it called Windows directly: "GDI, draw this text" or "Win32, redraw this rectangle". Those calls were spread over about 85 files. That only works on Windows, the same way a Pakistani plug only fits a Pakistani socket.

**What we did:** we added an **adapter** in the middle.

```
BEFORE:   Editor code  ──────────────►  Windows (GDI, Win32)

NOW:      Editor code  ──►  Adapter  ──►  Windows (GDI, Win32)

LATER:    Editor code  ──►  Adapter  ──►  Windows  (GDI, Win32)
                                    └──►  Linux / Mac  (new libraries)
```

Now the editor only talks to the adapter. It says "draw this text" or "redraw this area", and it doesn't know or care who does the work.

**On Windows, nothing changed for users.** Behind the adapter, the same GDI and Win32 still do the work, so the look and speed are the same. Screenshots match pixel for pixel, and the speed checks show no slowdown.

**Why bother?** Later we plug different libraries into the back of the adapter for Linux and Mac. The editor code stays the same: we don't rewrite it, we only add a new back end.

**The adapter pieces we built:**

| Adapter piece | What the editor asks it | On Windows it uses |
| --- | --- | --- |
| `Canvas` | "Draw this text or box" | GDI |
| `Win` | "Redraw this part" or "start a timer" | Win32 |
| `Waker` | "A background job finished, wake up" | Win32 message |
| `Frame` | "What needs painting right now?" | Win32 paint |
| `ask` | "Show this dialog and tell me the answer later" | LightLine's own dialog |

**The dialog change in plain words:**
- **Before:** when a dialog was open, the app froze in place and waited. Windows allows that; Mac and Linux don't.
- **Now:** the app shows the dialog and carries on. When you click a button, the answer comes back like a message, and the app then does what you chose.

**Does the adapter cost speed?** Almost none. It's a thin pass-through that the compiler mostly removes, and every step must pass the speed check (typing, startup, idle wakeups) and the exe-size check before it merges.

**Where we are:** the adapter is mostly finished for drawing, the window, keys and dialogs. What's left:
1. A few more dialogs.
2. Small window things: the mouse cursor, the clipboard and file pickers.
3. Then the real Linux and Mac back ends.

## Status

**Current step:** Step 2, platform services; 2.3 (dialogs) is in progress. Step 1 (the drawing interface) is done: all drawing goes through `Canvas`, and drawing code takes a `Dc`. What still calls GDI directly is listed in the 1.4 row, each with the step that replaces it.

Found on the way: wheel scrolling left a 1 px line behind at some window sizes (fixed in #229).

| Item | What | Status | PR | Notes |
| --- | --- | --- | --- | --- |
| 0.1 | Text drawing speed experiment | **merged** | #227 | Passes the bar; numbers below |
| 0.2 | Input and event-loop experiment | **merged** | #227 | Passes on Linux and macOS; macOS latency: see open problems |
| 0.3a | Plan and progress docs | **merged** | #224 | This file |
| 0.3b | Windows screenshot check in CI, proven to fail on a 1-pixel change | **merged** | #225 | Proven in #226 (closed): caught 1 changed pixel in all 5 views, all views stable. Widened from 5 to 39 views (Welcome, a dialog, images and a Markdown preview, Settings, AI Assistant, bottom panel, Source Control and a diff, mouse drags, 150% scale), and it waits for LightLine to say it's done instead of for fixed times: `end-of-file` was unstable in run 52337152954, where a status bar message went away during the shots. The window is 1000x700: Windows had been cutting the 1400x900 one to the runner's screen |
| 1.1 | `Canvas` trait + `GdiCanvas`; `render/primitives.rs` | **merged** | #228 | Pixel-identical; no slowdown; exe −0.015% |
| 1.2 | Code area onto `Canvas` | **merged** | #230, #231 | 1.2a code pane, sticky lines, minimap; 1.2b `editor.rs` drawing (its paint entry moves in 2.2). Pixel-identical, no slowdown |
| 1.3 | Rest of `render/` onto `Canvas` | **merged** | #232–#235 | Panel fonts, terminal clip and shell icons; AI panel; shapes (ellipse, outlined polygon, arc, pie) for AI logos and Powerline, where a review caught a 1 px Llama icon shift before merge; wrapped text, letter spacing, code pane checks. Left in `render/`: the Welcome logo (`DrawIconEx`), with images in Step 3 |
| 1.4 | Remaining files, signature sweep | **merged** | #236–#238 | 1.4a/b (#236): fonts in 19 files; context menu icons, Markdown preview, Claude Code menu. 1.4c (#237): Settings and run config clips, 41 measuring font switches, minimap check. 1.4d (#238): drawing code takes `Dc` (an alias of the platform canvas) instead of `HDC`; pixel-identical, exe −29 B. Still calling GDI on the raw handle (`hdc.0`), by design: the paint entry and frame copy (2.2), fonts, bitmaps and measuring contexts (2.4), `dialog.rs` (2.3), icons, images and the Welcome logo (Step 3) |
| 2.1 | Input events | **merged** | #239–#241 | 2.1a (#239): handlers read Ctrl, Shift and Alt from `App::modifiers` (new `events.rs`), recorded by `window.rs` per input message. 2.1b (#240): LightLine's own key code table (`keys.rs`, Windows virtual-key numbers, pinned by a test); the Win32 keyboard module is no longer imported whole. 2.1c (#241): the AltGr layout lookup moves to `window.rs` (`Modifiers::altgr_text`). `input.rs` makes no keyboard, layout or key-state calls; mouse handlers take plain coordinates. All pixel-identical, no slowdown. Left for 2.4: mouse capture, cursor, menus; `dialog.rs` for 2.3 |
| 2.2 | Redraw, timers, wakeups | **merged** | #242–#245 | 2.2a **merged** (#242): UI code takes a `Win` (new `window_handle.rs`, a newtype over the HWND) instead of an `HWND`: 714 parameters in 85 files. 2.2b **merged** (#243): `Win::invalidate`, `invalidate_rect`, `set_timer`, `kill_timer`; no UI file calls InvalidateRect, SetTimer or KillTimer. 2.2c **merged** (#244): background threads wake the window through `Waker` (`Win::waker()`, Send, holds only the window id). All pixel-identical, no slowdown, 0 idle wakeups. 2.2d **merged** (#245): `paint` keeps the platform shell (update region, BeginPaint, backbuffer, copy to screen); `draw_frame` draws a `Frame` (new `frame.rs`) and asks it what is redrawn; the crossfade is `Canvas::blend`; pixel-identical, 0 stale pixels after scrolling, exe −597 B, no slowdown (Rust typing 4.84 vs 4.82 Mcycles/key, run 52218089909) |
| 2.3 | Dialogs without nested loops | **merged** | #248–#254 | 2.3a and 2.3b **merged** (#248), 2.3c **merged** (#249), 2.3d **merged** (#250), 2.3e **merged** (#251), 2.3f **merged** (#252), 2.3g–i **merged** (#253), 2.3j **merged** (#254). 2.3a: `App::ask` (new `ask.rs`) shows a dialog without its own message loop (`dialog::open_dialog`); the answer comes back as DIALOG_ANSWER_MESSAGE (WM_APP+14) and runs its `Then`. Moved: the error notice, About, the three update notices. 2.3b: Delete File/Folder, Replace All, Delete All Chats, the server's Restart, Update Available. 2.3c: the four Git confirmations (Discard all, Discard one, Stage with conflicts, Commit with nothing staged) ask, and `Then::GitWrite` / `Then::StageAndCommit` run the write; background wakes that arrive while a dialog is up are sent again after the answer (they used to wait for the next wake). Known, not changed (as with the old blocking dialog): timers keep firing while a dialog is up, since their handlers, which stop them, are skipped; for 2.4. 2.3d: the download questions ask: a language's server and a checker's program (`App::ask_to_download`, `Then::Download`, also from the Set up link and when a checker stops for want of its program) and Pyright (`Then::Pyright`; a second workspace that needs it before the answer shares the question). 2.3e: the Remove tools question (uninstalling an extension LightLine downloaded server programs for) asks first; `Then::Uninstall` runs `uninstall_extension`, which removes the extension, and the programs too on Delete. 2.3f: Recover unsaved work at startup asks (`start_session`, `Then::Recover`); the session opens once it's answered, then the file or folder LightLine was started with, in the same order as before; `restoring` stays on until then. 2.3g: the AI Assistant's Send a secrets file? asks (`ai_ask_about_secrets`, `Then::SendQuestion`); the question is sent on Send, and kept in the box on Don't Send. 2.3h: closing a tab asks Save changes? (`ask_to_save`, `Then::CloseTab`); Yes saves and closes it if the save went through, No closes it, Cancel keeps it. 2.3i: closing the window and closing the workspace ask Save changes? for each unsaved tab in turn (`can_close_window`, `Then::Closing`); when all are answered the window gets WM_CLOSE again with `close_confirmed`, so its own handler saves the session and closes it; Cancel stops. 2.3j: File changed on disk while saving asks (`ask_keep_own_version`, `Then::SaveOverDisk`). `save` answers false meanwhile, as for Cancel; each caller hands it what to do once saved (`save_then`, `save_if_dirty`: Run, Run test, Debug, Restart, run configurations run again; closing a tab or the window goes on), which runs after Overwrite or Save Again, the save going to the path that was asked about (`overwrite_confirmed`). Reload and Cancel stay as before. With that no blocking dialog is left: `show_dialog` and its nested message loop are removed |
| 2.4 | Window services, clipboard, file dialogs | open | #255–#259 | 2.4a **merged** (#255): the window's size, mouse capture, pointer shape, keyboard focus, maximized state and title are `Win` methods (`client_rect`, `capture_mouse`, `release_mouse`, `set_cursor` with LightLine's own `Cursor`, `take_keyboard`, `is_maximized`, `set_title`). Only `window_handle.rs` and `dialog.rs` make those Win32 calls. Pixel-identical, no slowdown (Rust typing 5.23 vs 5.56 Mcycles/key for v0.22.0, run 52309633713). 2.4b **merged** (#256): the system popup menus (Explorer right-click, color themes, .editorconfig rules) are lists of `MenuItem` that `Win::popup_menu` shows (new `popup_menu.rs`); `Win::open_externally` opens links and files. On Windows the menu still waits for its choice; Linux and macOS need one that answers later, or LightLine's own drawn menus. Pixel-identical, no slowdown (run 52314454411). 2.4c **merged** (#257): `Win::pick_file`, `pick_files`, `save_file` and `pick_folder` (`file_dialog.rs`) replace three copies of the file dialog code; `copy_text`, `paste_text` and `paste_image` wrap the clipboard; `reveal_file`, `event_time` and `double_click_ms` the rest. The file dialogs still wait for their answer. Pixel-identical, no slowdown (run 52319101587). 2.4d **merged** (#258): `minimize`, `toggle_maximized`, `is_minimized`, `request_close`, `dpi`, `watch_mouse_leave` and `set_dark_frame`. The UI uses no IME or registry calls, so there is nothing to move for those. 2.4e **merged** (#259): `measuring(font, f)` and `Win::measuring` (`canvas.rs`) hand out the canvas text is measured with outside a paint, in place of about 20 copies of the `GetDC` code. `GetDC` stays, by design, where the drawing backend itself is made (Step 3): the frame copy, fonts and font lists, images. 2.4f: a timer due while a dialog is up waits for the answer (new `timers.rs`), a wake posted by `Waker::wake_timer` is kept, and the real focus is read after the answer, since focus messages are skipped meanwhile. That is the last part of 2.4 |
| 2.5 | Library platform code behind traits | todo | | |
| 2.6 | Linux/macOS `cargo check` job | todo | | |
| 3.1a, 3.1b | `SkiaCanvas`: shapes and text | written | | `src/skia_canvas/`, in the library, on Linux and macOS only; the Windows build has no new crates. Every method of `Canvas`, surfaces that move, copy and show their rows, whole-pixel glyph advances, fonts opened by path and the rest on a worker. To measure: `cargo run --release --example measure_drawing`. Not measured yet. Known gaps: GNOME's font setting isn't read (fontconfig's choice is used); a character no font has is looked for in every font once |
| 3.2–3.4 | Linux/macOS window, CI and speed check | todo | | |
| 4.1–4.3 | Terminal, processes, paths, tools | todo | | |
| 5.1–5.3 | Linux | todo | | |
| 6.1–6.4 | macOS | todo | | |
| 7 | Docs and handover | todo | | |

## Speed numbers

### Step 0.1: text drawing (`tools/port-spike`, GitHub runners)

49 rows of `src/lsp.rs` at 1400×940, 14 px font. "Skia" is the planned Linux/macOS stack: tiny-skia + cosmic-text. Medians; the keystroke redraws the longest visible row (84 characters).

| | Windows GDI (today) | Windows skia | Linux skia | macOS skia (arm64) |
| --- | ---: | ---: | ---: | ---: |
| Keystroke (1 row) | 116 µs | 64–70 µs | 62–64 µs | 49–50 µs |
| Scroll (3 new rows) | 113 µs | 118–128 µs | 84–111 µs | 74–101 µs |
| Full repaint, rows cached | 2.5 ms (GDI has no cache) | 514–524 µs | 570–590 µs | 396–426 µs |
| Full repaint, rows reshaped | | 2.2–2.5 ms | 1.7–1.8 ms | 1.6 ms |
| First paint, nothing cached (basic / advanced shaping) | | 3.5 / 5.9 ms | 2.7 / 5.8 ms | 2.9 / 13.7 ms |

GDI and skia were measured on the same Windows runner in the same run, so that comparison is fair; the other columns are different machines. Verdict: the skia stack is as fast as GDI or faster on every path that matters for typing and scrolling, so the speed bar (≤1.5× Windows) is met with room.

Font loading: loading **every** system font costs 67–384 ms on Linux, 600 ms on macOS and 9.7 s on Windows; loading only the editor font costs ~0.1 ms everywhere. So the editor font loads at start and the rest load lazily on a worker (for fallback glyphs), never on the startup path.

### Step 0.2: input and event loop (`tools/port-spike`, `events`)

| Check | Linux (Xvfb) | macOS |
| --- | --- | --- |
| Keys sorted as LightLine does | "hello", Ctrl+S shortcut, AltGr+Q → "@" (German layout), dead key ´ + e → "é" via IME | no key driver on the runner |
| Worker wakeups received | 250/250 | 250/250 |
| Wakeup latency, median | 22–166 µs | 85 µs |
| Dialog as a second window, no nested loop, worker events still handled | yes, 50/50 | yes, 50/50 |
| Caret timer (530 ms) ticks in 2 s | 4 | 4 |
| Idle wakeups in 3 s | 0 | 0 (the count shows 1: one loop pass at 0 ms, the instant the idle window starts, as macOS re-runs the loop after the control flow changes; nothing in the 3 s after it) |

## Open problems

- **macOS wakeup latency spikes of 26–39 ms** (median 85 µs) on the CI runner, whose window is never in front. Likely macOS timer coalescing / App Nap for background apps. To check on a real Mac with the window focused (part of the user's real-machine test); if it shows there, LightLine opts out of App Nap while work is pending.
- **macOS keys** aren't driven in CI (no key injection on the runner). The AltGr/Option rule is the same code as on Linux; it is checked on a real Mac at the end.
