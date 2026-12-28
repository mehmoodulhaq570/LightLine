# Step 3 in detail: making the editor run on Linux and macOS

Follows [PLAN.md](PLAN.md), Step 3. A first version was reviewed on 2026-12-28 from three sides (software engineering, design, Rust) against the real code and the sources of the crates. This is the corrected plan; what changed is at the end.

## Where we start

Compiling `src/windows_app` for Linux as it is gives 2,114 errors (2026-12-28). It is a lower bound: more appear once the names resolve.

| What is missing there | Share |
| --- | --- |
| Rectangle, point and size types (`RECT`, `POINT`, `SIZE`) | about 1,200 errors, in 61 files |
| Fonts (`HFONT`, `SelectObject`, `CreateFontW`) | about 230, mostly in 8 files |
| Pictures and icons (`HBITMAP`, `HICON`, GDI+) | about 150, in 4 files |
| The window shell: messages, regions, wakes, the dialog's own window | about 450, in 7 files |

The editor's own code is nearly portable; the Windows part sits in about a dozen files.

## Rules

1. Windows keeps its code, its look and its speed. Each PR passes the gates in PLAN §1b, and `main` could be released after any of them.
2. Portable code never says `cfg(windows)`. What differs has the same name in `platform/windows` and `platform/portable`, and `mod.rs` picks one. Both sides implement the same traits (`Canvas` and its like), so the compiler catches a mismatch.
3. Chosen when compiling: no trait objects and no type parameters through the UI.
4. No feature is dropped quietly. What a system can't do yet is listed in PROGRESS.md.
5. New crates are for Linux and macOS only.

## The parts, in order

**First, the two things that could sink the rest**

| Part | What |
| --- | --- |
| 3.0-check | The screenshot check sees more, since the parts below change more than its five views: Welcome, a dialog, an image tab, Settings, the AI panel, the terminal, Source Control, a diff, one run at 150%, and a mouse script (drag select, divider, tab drag, hover). Proven with a one-pixel change |
| 3.0-present | An experiment in `tools/port-spike`: what showing a frame costs. Step 0.1 measured drawing only. On macOS `softbuffer` 0.4.8 copies the whole window for every caret blink. Measured at 1400×940, at 1× and 2×, on Linux and macOS. If macOS misses the bar: a `CALayer` with an IOSurface of our own |

**A. The editor's code compiles anywhere.** One PR after another: each touches many files.

| Part | What |
| --- | --- |
| 3.0a | LightLine's own `Rect`, `Point` and `Size`, and the `Canvas` trait, in the library. `#[repr(C)]`, with constant checks of size and field order against Windows' types; conversions only where Win32 is called |
| 3.0b | `platform/windows` and `platform/portable`: the platform files move once. From here CI counts the errors on Linux, and the count may only fall |
| 3.0c | Fonts by role (code, UI, small, semibold, title) and size, not by handle or by the name "Segoe UI". No `SelectObject` outside the platform |
| 3.0d | The last drawing that calls GDI itself: the gradient card, folder and file icons, spaced headings, minimap pixels, icon blending |
| 3.0e | Pictures and icons: one `Picture` type. Windows keeps GDI+ to decode; elsewhere the `image` crate, with PNG, JPEG, GIF, BMP and ICO only |
| 3.0f | Surfaces and damage, the riskiest for speed, alone: `Surface` (copy, move rows, blend) and `Damage` (add, take, restore, shift, within, bounds). Windows keeps its regions inside them |
| 3.0g | Events, in three PRs: (1) timers and wakes as enums, `before_event` and `after_event` for what `run()` does around each message; (2) mouse, wheel and `cursor_at`; (3) keys with their text, focus, scale, close, leaving the app, and the dialog gate. Tests send events to `App` without a window |
| 3.0h | Answers that come later, in three PRs: (1) file dialogs take a `then`, tested by closing a window with two untitled tabs; (2) popup menus; (3) LightLine's dialog split into layout, paint, hits and keys, without a window |
| 3.0i | Starting, stopping and crashing: one shared start; a save-and-exit that `SIGTERM`, `SIGHUP`, `SIGINT` and Cmd+Q also use; one function for the config folder; paths inside a repository. (From Step 4.2: without it nothing is saved on Linux.) After it the Linux error count is 0 and the check gates |

**B. The drawing backend.** Beside A, from 3.0a on, in the library, tested on Linux and macOS from its first PR.

| Part | What |
| --- | --- |
| 3.1a | `SkiaCanvas`, shapes. Plain fills written straight to the rows; `tiny-skia` for what needs smooth edges; clips as a short list of rectangles |
| 3.1b | `SkiaCanvas`, text: `cosmic-text`, a glyph cache and a shaped-row cache |

**C. The window.** After A.

| Part | What |
| --- | --- |
| 3.2a | The `winit` window: events, one timer deadline, wakes, damage, showing the frame. Made hidden, screen reader support attached (AccessKit panics on a visible window), then shown |
| 3.2b | Title bar, edges, scale changes and moving between screens |
| 3.2c | Clipboard (`arboard`), file dialogs (`rfd`), opening links |
| 3.3 | The app runs under Xvfb in CI: opens a folder, types, scrolls, survives `kill -TERM`. Screenshots at scales 1, 1.25 and 2, dark and light, are looked at before the PR merges |
| 3.4 | `perf.yml` measures Linux and macOS |

**D. Beside all of it:** the terminal's Unix backend (Step 4.1) in `src/terminal/`. Its few changes in the UI wait for A.

That is about 20 PRs, not the 4 in PLAN §5.

## Choices

**Structure**
- **`Win` stays a small `Copy` value.** About 700 functions take it. On the portable side it is an id, not `Send`; the window's state lives in a thread-local that is never held while `App` runs. Calls that need winit's event loop (exit, wait until) are queued there and run in `about_to_wait`.
- **`SkiaCanvas` is the same kind of id**, into a table of surfaces. Each method borrows, draws and lets go; nothing is held while a caller's closure runs.
- **`Waker` stays `Copy`.** The event loop's proxy sits in a `static`; repeated wakes merge through a flag for each kind.
- **The folder keeps its name, `windows_app`, until Step 7.** Renaming it now would break every open branch.

**Drawing**
- **Colors stay `u32` in Windows' order (0x00BBGGRR)** in the UI. Pixels are stored the way the screen takes them, so showing a frame is a copy.
- **Each glyph's advance is a whole pixel**, as GDI's are. The terminal, wrapping, column selection and bracket guides multiply columns by `char_width`; with fractions, 80 columns would end about 34 px off. Tests: `n` code characters are `n × char_width` wide, and `measure(a) + measure(b) = measure(ab)`, at 1, 1.25, 1.5 and 2.
- **LightLine keeps its own backbuffer.** Showing it copies what changed in the last frames, by the buffer's age.
- **Fonts are opened by path, never searched for at start.** Lists: macOS, Menlo and the system's UI font, else Helvetica Neue; Linux, the desktop's monospace and UI fonts, else Cascadia, Adwaita, Ubuntu, Noto and DejaVu. The paths found are remembered. The rest load on a worker into a copy of the same database, so ids stay valid; then rows are shaped again.

**Look and feel**
- **The title bar's shape comes from the platform:** left inset, right inset, and whether LightLine draws the buttons. Linux: no system frame, LightLine's own bar and buttons, and resize edges inside the window. macOS: the system's frame and buttons over a transparent title bar.
- **Dialogs and popup menus are drawn inside the main window** on Linux and macOS. Wayland can't place a second window over the first, so "Save changes?" could open behind it. File dialogs stay the system's.
- **Scrolling carries an amount,** in lines or pixels, on both axes. Today every wheel message moves 3 rows whatever its size; a touchpad sends dozens for one flick. The remainder is kept, and the view moves by whole rows. Windows doesn't change.
- **`Modifiers` has `command` and `control`.** Both are Ctrl on Windows and Linux. On macOS they are Cmd and Control, or Ctrl+C would never reach the shell.
- **winit's default macOS menu is off:** its Quit skips "Save changes?".
- **Idle means asleep:** no timeout unless a timer is due. The caret is the only repeating timer, and only while focused.

## Not in LightLine today, so not to port

A single instance, dropping files from outside, printing, and remembering the window's place.

## Known gaps to carry

- Screen readers see the window but not the text, on every system.
- Input methods: their calls are reserved in 3.0g and drawn in Step 5.2.
- Shortcut labels say "Ctrl" until Step 6.2; "Reveal in File Explorer" needs each system's own name.
- After packaging: a list of the licences of the crates used.

## What the reviews changed

- **New:** the wider screenshot check, the presenting experiment, surfaces and damage, the last GDI shapes, starting and stopping, the title bar. No part owned them.
- **Corrected:** text widths are rounded per glyph, not per string. Dialogs are inside the window. `Waker` can't be the proxy itself. `SkiaCanvas` had nowhere to compile, so `Canvas` moves to the library first.
- **Split:** events into three PRs and dialogs into three; one of them holds the save path, where a mistake loses work.
- **Kept:** the platform chosen when compiling, `Win` as an id, colors, whole-pixel layout, one timer deadline, the folder's name.

## Known gaps after the review of 3.1 to 3.4

An independent review of the window code found fourteen things. Eleven are fixed, and `tools/linux_check.py` now checks the ones that lost work. Open:

- When an X11 server itself goes away, Xlib ends the program at once: up to five seconds of typing are lost, as in a power cut.
- After a crash the message goes to the terminal only. Started from the desktop, the window just closes; the work is offered back at the next start.
- `Win::is_maximized` asks X11's server once per full redraw, which `ssh -X` makes slow.
- Not there yet: AccessKit, pictures from the clipboard, IME text drawn while it's composed and its window at the caret, touch screens, copying on Wayland desktops without data-control where XWayland is off.
