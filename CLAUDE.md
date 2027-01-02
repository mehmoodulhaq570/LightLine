# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

LightLine is a native code editor in Rust (no Electron, no GUI toolkit) for Windows, with Linux and macOS as a preview. It draws every pixel itself: through Win32 + GDI on Windows, tiny-skia elsewhere. The product's differentiator is speed, so **performance ranks above features**: startup time, idle wakeups, and typing/scroll paint cost are treated as constraints on every change (see "Decision rules" in `docs/TECHNICAL_DIRECTION.md`).

## Commands

**Build on GitHub, not on the dev PC** (it is short on RAM and disk). Locally run only `cargo fmt --check`; push a branch and open a PR so CI builds, tests and runs Clippy. For an `.exe` to try, run `gh workflow run build.yml --ref <branch>`. Merging and releasing still wait for the maintainer. The commands below are for CI and for when a local build is asked for.

On Windows: the Rust toolchain and the Visual Studio C++ Build Tools. On Linux a C compiler, on macOS the Xcode command line tools. CI pins Rust 1.98.0 and runs on Windows x64 and ARM64 (`rust.yml`), Linux and macOS (`portable.yml`, `linux-app.yml`). A change to only the root `.md` files, `docs/`, `design/` or `site/` skips those builds and tests (`paths-ignore`), so don't wait for them. A test that starts to read one of these files must take it off that list.

```powershell
cargo run                                  # debug build; debug-only test hooks are compiled in
cargo build --release                      # what users get (much faster paint than debug)
cargo fmt --check                          # CI gate
cargo clippy --locked --all-targets -- -D warnings   # CI gate: any warning fails
cargo test --locked                        # CI gate

cargo test --lib text_search               # single test/module in the library crate
cargo test --bin lightline merge_conflict  # tests inside src/windows_app (the binary crate)
cargo test --test lsp_live -- --ignored    # live tests: need real tools (rust-analyzer, pyright, clangd, Go...)
```

To compare LightLine's latest release with VS Code, Sublime Text and Notepad++ on GitHub: `gh workflow run compare-editors.yml` (`tools/compare_editors.py`; the table is in the run summary).

The tests in `tests/*_live.rs` are mostly `#[ignore]` because they start real language servers and toolchains.

Disk space on the dev machine is tight. Prefer `CARGO_INCREMENTAL=0` for long sessions; `cargo clean --profile dev` is the safe way to reclaim space.

## Crate layout

- **`src/lib.rs` → crate `lightline`**: everything that doesn't touch Win32 windows. That includes:
  - the text model (`document.rs`) and Tree-sitter syntax (`syntax.rs`, run on a worker with incremental edits);
  - the LSP client (`lsp.rs`) and DAP client (`debug.rs`);
  - terminals (`terminal/`: ConPTY in `windows.rs`, a pseudoterminal in `unix.rs`) and the language runners (`runner.rs`, `run_config.rs`);
  - settings (`settings.rs`);
  - Git, search, session and diff helpers (`workflow.rs`);
  - matching for Find/Search (`text_search.rs`) and save history (`local_history.rs`);
  - extensions and themes (`extensions/`, `color_theme.rs`, `icon_theme.rs`);
  - child-process lifetime (`jobs.rs`).

  This crate runs on Windows, Linux and macOS. What differs sits in files beside each other (`jobs/windows.rs`, `jobs/unix.rs`).
- **`src/main.rs` + `src/windows_app/` → binary**: the whole UI, on every system (the folder's name is older than that).

## How the UI is structured

- **One `App` struct** (`windows_app/app.rs`) holds all editor state. Features don't get their own types for UI state. Each feature file adds an `impl App { ... }` block and starts with `use super::*;`. `windows_app/mod.rs` re-exports the shared imports and types (`Document`, `Pos`, `Matcher`, Win32 items...).
- **The platform layer** (`windows_app/platform/`) is the only place in the UI that calls the system. `windows/` (Win32, GDI) and `portable/` (Linux and macOS: winit, softbuffer, `src/skia_canvas`) offer the same names: `Win`, `Waker`, `Canvas`/`Dc`, `Surface`, `Paint`, `Cursor`, `make_font`... `platform/mod.rs` picks one.
  - A new system call goes in there, under one name for all three systems. Outside it, `cfg!(windows)` is for texts and conventions only.
  - Text is drawn and measured on a `Canvas`; shapes and pictures too. Positions are whole pixels.
  - Never wait for an answer: dialogs, file dialogs and menus go through `App::ask`, `App::pick` and `App::popup` (`ask.rs`), which run the rest later. Linux and macOS have no nested message loop.
  - Pixels must not change on Windows: `tools/screenshot_check.py` compares 39 views in CI.
- **Events**: each `platform/*/window.rs` turns the system's events into calls on `App` (`events.rs`, `mouse.rs`): `key_pressed`, `typed`, `left_press`, `timer_due(Timer)`, `woken(Wake)`...
  - Keys go through `input.rs`. On Windows, Alt chords arrive as `WM_SYSKEYDOWN` and reach `App::key` only if `App::alt_key_pressed` lists them.
  - Modifiers are in `App::modifiers`. `ctrl` is the shortcut key (Command on macOS), `control` the Control key.
- **Painting** goes into a persistent backbuffer (`render/editor.rs::paint`) and redraws only the invalid region:
  - `paint_code_area_only` is the fast path. Typing, the caret blink and wheel scrolls must stay on it.
  - The full-frame path redraws the chrome.
  - Code that changes state should invalidate the smallest rect that changed. `scroll_blit.rs` moves rows inside the backbuffer on a wheel notch instead of redrawing them.
  - Each drawn text row costs real time (GDI `ExtTextOut`), so per-row work matters.
- **No polling timers.** Background work runs on threads and wakes the window:
  - Workers send a `WorkerMessage` through a `WorkerSender`, which wakes the window (`Waker::wake`).
  - The file watcher (`watcher.rs`) uses `ReadDirectoryChangesW`, inotify or FSEvents.
  - LSP, DAP and terminal events each have their own `Wake` (`events.rs`); on Windows it's a `WM_APP+n` message.
  - Results carry ids or generations, so stale ones can be dropped.
- **Child processes** (LSP, DAP, formatters, runs, git clone) go into a kill-on-close job (`jobs.rs`; a session of their own on Linux and macOS). They die with LightLine. LSP clients are kept per (language, workspace root).
- **Quick Open is several modes in one box**: `>` commands, `@` file symbols, `#` workspace symbols, `:` go to line. Picker flags such as `language_pick` and `history_pick` reuse the same box. Adding a mode means touching each of these:
  - `quick_count`
  - `activate_quick_item` (and `run_command` for a command)
  - the title, rows and hints in `render/panels.rs::paint_quick_open`
- **Command Palette entries** are `(name, numeric id)` pairs in `panels.rs::QUICK_COMMANDS`, run by id in `run_command` (which `activate_quick_item` calls). Ids are global; pick an unused one.
- **The menu bar** (`menu_bar.rs`) lists its items as data: each replays its shortcut through `key` (with `replayed_modifiers`, never the thread's key state) or runs a palette id. A new command that belongs in a menu goes in its list there.
- **"Links after a line"** (▶ Run, Debug, Run test, merge-conflict Accept…) all go through `codelens.rs`. `lens_on_line` decides, `lens_links` lists, paint records hit spans, and `lens_click` acts.
- **The diff view** (Git review, Local History compare, and AI proposals in `ai_edits.rs`) is gated by `App::showing_diff()` and closed by `close_diff()`; the compare modes share their header buttons through `compare_header`. Use these instead of checking `review_file` directly.
- **Edits must go through `App::replace_range`**, which also notifies LSP and syntax. Wrap multi-step edits in `doc_mut().begin_group()`/`end_group()` so Ctrl+Z undoes them in one step.

## User data and settings

- Per-user state lives in `%APPDATA%\LightLine\` (`~/.config/lightline` on Linux, `~/Library/Application Support/LightLine` on macOS): `settings.json`, `session.json` (tabs plus unsaved-text recovery), `history\` (Local History), `chats\` (earlier AI chats, one folder per workspace), `extensions\`, `pyright\`.
- **Adding a setting means editing `settings.rs` in five places**: the struct field, `Default`, parsing, serializing, and the `OWN_KEYS` list. Document it in the settings table in `docs/USER_GUIDE.md`.
- Settings the library needs globally are pushed in at load and on reload via setters, such as `syntax::set_parse_limit_kb` and `local_history::set_enabled`. Do the same for any new one.

## Debug-build test hooks

Debug builds answer these `WM_APP` messages, used by live UI checks:

- `+94` `SETUP_MESSAGE`: asks whether anything still changes the picture, shows fixed terminals... (`screenshot.rs`, used by `tools/screenshot_check.py`)
- `+95` `SHOT_MESSAGE`: writes the backbuffer to `$LIGHTLINE_SHOT_PATH.<n>.raw` (`scroll_blit.rs`); a LightLine dialog writes itself (`dialog.rs`)
- `+96` geometry (`minimap.rs`)
- `+97` `SCROLL_CHECK_MESSAGE`: pixels in the backbuffer that differ from a full redraw (`scroll_blit.rs`). Set `LIGHTLINE_SCROLL_CHECK_LOG` to get where they are.
- `+98` `HOVER_TEST_MESSAGE`
- `+99` crash test

When driving the app live:

- Use an isolated `APPDATA` folder.
- Keep the window off-screen. The maintainer is often using the PC.
- Avoid anything that opens a LightLine dialog. A folder passed as the command-line argument does in v0.17.0 and earlier (later versions open it as the workspace). So does a `.py` file in a fresh profile without `pyright\`. To open a workspace without a dialog, write `session.json` with a `root` instead.

## Docs, changelog and releases

- Every user-facing change gets a bullet under `## [Unreleased]` in `CHANGELOG.md`: `#### Added` / `Changed` / `Fixed`, with a **bold title** and a plain-language description of what the user sees.
- Shortcuts and settings are documented in `docs/USER_GUIDE.md`. The README's feature list summarises them.
- **The website** (https://mehmoodulhaq570.github.io/LightLine/) is one page, `site/index.html`, with a 6-second film at the top (`site/film/`: made in Blender from `design/film/`, as AV1 and H.264 in two sizes, plus its last frame as the still picture). The film plays once and then nothing moves. `pages.yml` publishes `site/` to GitHub Pages when it changes on `main`. Update it when the main features, the speed numbers or the supported systems change. Its graphs beside other editors are two runs of `compare-editors.yml` (20 starts); measure again before changing a number, and change the date and versions below them. All results are in `docs/EDITOR_COMPARISON.md`; the README has the same short table.
- **To release**:
  1. Rename the Unreleased section to `## [vX.Y.Z] - date` and start it with `### Highlights` (3–4 short bullets of what users get; GitHub's feed shows only the first lines), keep Added/Changed/Fixed, and end with a short `**Downloads:**` line listing the assets. v0.18.0 shows the format. Only outside contributors get an @mention, in one line before Downloads: `**Thanks** to @login for <what> (#PR).` (use the login from their own PR, even when we merged their commit through ours). Never @mention the maintainer: mentions fill the release's Contributors row. In the same change, set `version = "X.Y.Z"` in `Cargo.toml` and run `cargo check` so `Cargo.lock` follows; the release workflow stops if they don't match.
  2. Compare speed with the previous release before shipping. Run `gh workflow run perf.yml --ref <branch>`: it runs `tools/perf_check.py` on GitHub, comparing that build with the latest release on one runner, and the table is in the run summary. Put the table under `#### Performance` in the version's `CHANGELOG.md` section.
  3. Push.
  4. Run the Release workflow (`gh workflow run release.yml -f version=X.Y.Z`), or comment `/release X.Y.Z` on an issue.

  The workflow:
  - tests and builds Windows x64 and ARM64, and Linux and macOS (`packages.yml`);
  - publishes the GitHub release, using the version's `CHANGELOG.md` section as the description (it fails if that section is missing);
  - commits the Scoop manifest update (`bucket/lightline.json`) to `main`. Pull after a release.
  - when `WINGET_ENABLED` is `true`, sends the version to winget (`LightLine.LightLine`) as a PR to `microsoft/winget-pkgs`. The first version goes in by hand with `installer/winget/make_manifests.py`.
- Code signing (SignPath) is wired into `release.yml` but stays disabled until the repository variable `SIGNPATH_ENABLED` is `true`.
