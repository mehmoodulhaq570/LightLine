# LightLine: extra project context

The root `CLAUDE.md` covers commands, crate layout, UI structure, settings, debug hooks and releases. This file adds only what isn't there. Detail lives in `docs/TECHNICAL_DIRECTION.md`, `ARCHITECTURE.md`, `docs/USER_GUIDE.md`, `docs/extension_implementation_plan.md`, `docs/RELIABILITY_VERIFICATION.md` and `CONTRIBUTING.md`.

## Product rules

- One portable `.exe` (plus an Inno Setup installer, `installer/lightline.iss`). No Electron, no admin rights.
- Speed numbers to protect: cold start ~0.1 s, keystroke to screen ~2–3 ms (3,000-line Rust file with rust-analyzer), 0 wakeups/s idle and unfocused.
- Complexity is opt-in: editing must stay fast and savable with LSP, Git, terminal, extensions and AI off or failing.
- Never start a process at launch, never add a repeating timer (the 530 ms caret blink while focused is the only one), never copy a whole document per keystroke, never invalidate the whole window for a small change.
- Portability: no Win32 calls in `src/` outside `windows_app/`, `terminal/windows.rs`, `clipboard.rs`, `geometry.rs` (conversions only) and the `windows.rs` files of `credentials/`, `jobs/` and `watcher/`. In `windows_app/` they stay in `platform/windows/`. Linux and macOS have files beside those; they are released as a preview from v0.23.0 on (`docs/LINUX_MACOS.md`, `docs/port/HANDOVER.md`), and issue #35 is answered and closed after the first full release with macOS. New crates for them go under a `cfg(not(windows))` target, never into the Windows build.
- Privacy: no telemetry; network only on a user action (extensions, Git push/pull/fetch, Install debugpy, allowed Markdown web images, Pyright and checker downloads after asking, Check for Updates, the AI Assistant). Checker downloads are pinned with SHA-256 in `extensions/tool_download.rs`. AI keys go in Windows Credential Manager, never in LightLine's files.

## UI details not in the root file

- Mouse `y` is in window coordinates; sidebar code subtracts `chrome_top()`. The side panel paints from `side_origin()` (hides the top `SIDE_SHIFT` px of each header); clicks use the same origin.
- Layout sizes are constants in `windows_app/mod.rs` (35 px title bar, tabs, panel headers; 22 px rows and status bar).
- A new glyph Segoe UI lacks goes in `warm_font_fallback` or is drawn as vectors, or the first paint stalls.
- Icons are SVG glyphs (`DebugGlyph` in `icons.rs`) drawn through the shared atlas with `draw_glyph` / `glyph_in`. Never make an HICON per icon.
- Animations (`motion.rs`) run 16 ms frames only while something moves and check `App::motion()`. Never animate typing. The bottom panel's on-screen height is `terminal_panel()`, not `terminal_height`.
- Tabs and split panes are views of one shared document. Never copy text per view. Session restore is lazy (`Tab::unloaded`).
- `WM_APP` message ids: +7 LSP, +8 terminal, +9 debugger, +10 AI, +11 workers, +12 file watcher (`Wake` in `events.rs`), +13 screen reader, +14 a dialog's answer, +15 show a file dialog or menu. Timers are named in `events.rs` too (`Timer`).
- Dialogs, file dialogs and popup menus answer later: `App::ask`, `App::pick` and `App::popup` take what to do then (`ask.rs`). Never wait for one.

## Extensions

- The catalogue is the Zed registry (`zed-industries/extensions`). No own marketplace, no `.vsix`.
- Install (`installer.rs`): shallow fetch of the pinned commit into staging, validate, move into place with backup and rollback. Needs `git` on PATH; installs are serialized by a lock file. Entries with a `path` fetch only that folder (`fetch_folder`, sparse checkout); `installer::valid_folder_path` guards every path.
- Updates: `installed_version` (from `extension.toml`) vs `version` (the pin); `has_update` uses `lightline_list::newer`. Checked only when the panel opens or on Check for Updates.
- Supported: icon themes, color themes, language extensions (grammar built with the PC's C compiler, servers from PATH), snippet packs, and tool servers (typos, codebook, harper, cspell) that run beside the file's own server. Tool problems are tagged with `LspDiagnostic::origin`. Anything else: "isn't supported yet".
- LightLine's own list: `registry/extensions.toml` (`extensions/lightline_list.rs`). When changing it, run `cargo test --lib lightline_list` and `-- --ignored` before merging. An extension's id is its folder name.
- LightLine's own extensions are in `mehmoodulhaq570/lightline-extensions` (`D:\Projects\lightline-extensions`), ids `lightline-*`; its `scripts/check.py` checks manifests, theme keys, contrast and snippets. A change there reaches users only when `registry/extensions.toml` moves the commit. Their icons are SVGs in `windows_app/own_icons.rs`.

## Measuring performance

- Wakeups: `\Thread(lightline*)\Context Switches/sec` via typeperf or Get-Counter, after posting `WM_KILLFOCUS`. Busy LSP reader threads (~90/s) are message traffic, not polling.
- CPU: compare `QueryThreadCycleTime`, not wall-clock.
- Paint: a temporary `WM_PAINT` logger, not timers around GDI calls.
- Compare against the official release exes instead of building old versions.

## Driving the app live

The maintainer is using the PC. Keep the window invisible, unfocused and dialog-free.

- Make the driver DPI-aware first: `SetProcessDpiAwarenessContext(-4)` (125% display; otherwise clicks land ~48 px off).
- Hide it, don't park it off-screen: add `WS_EX_LAYERED | WS_EX_TRANSPARENT`, alpha 0, move to 0,0 at the bottom of the z-order with `SWP_NOACTIVATE`, capture with `GetDC` + `BitBlt`. Before every capture, check it is still layered, transparent and alpha 0.
- Give focus back right away: `AttachThreadInput` to the foreground thread, then `SetForegroundWindow(previous)`.
- Fresh `APPDATA` profile per run. Open a workspace with `session.json`: `{"root": "<dir>", "active": 0, "tabs": [{"path": "<file>"}]}`. For `.py` files, copy `%APPDATA%\LightLine\pyright` into the profile.
- Keys with `SendMessage`, not `PostMessage`. Ctrl/Shift chords: attach to the UI thread, `SetKeyboardState`, send `WM_KEYDOWN`, clear. Alt chords as `WM_SYSKEYDOWN`. Clicks are `WM_LBUTTONDOWN`/`UP` in client pixels.
- Shortcuts: `Ctrl+Shift+R` run, `+X` Extensions, `+P` palette, `+D` Run & Debug, `+G` Source Control.
- If a `LightLineDialog` window appears, close the instance. Afterwards kill all test instances and delete profiles and downloaded exes.

## Issues and GitHub

- Always pass `-R mehmoodulhaq570/LightLine` to `gh`. Read reports with `gh issue view N --json author,body,createdAt`.
- Before calling something a bug: read the code path, run the matching live tests, and drive the published release the user runs (`gh release download vX.Y.Z -R mehmoodulhaq570/LightLine -p lightline.exe -p SHA256SUMS.txt -D <dir>`, check the hash).
- Common user-side causes: old build, missing toolchain, no GitHub access, no `git` on PATH, installing an unsupported extension.
- Never post or close without the maintainer's approval; show the draft. Write in the maintainer's voice, plainly, ending with "Warm regards". If it doesn't reproduce, say what was tested on which version and ask for their version and the exact message or a screenshot. Unreleased fixes are "in the next release".
- #13 stays open until releases are code-signed. #35 is macOS.

## Releases: extra notes

- Branch before committing on `main`.
- Speed changes in the changelog include measurements. Update the `ARCHITECTURE.md` diagram when a core system is added.
- Assets: `lightline.exe`, `lightline-arm64.exe`, `lightline-setup.exe`, `lightline-setup-arm64.exe`, a zip per architecture, `lightline-linux-x64.AppImage`, `lightline-linux-x64.tar.gz`, `lightline-macos-arm64.dmg`, `lightline-macos-x64.dmg`, `SHA256SUMS.txt`. `release.yml` checks that all are there. The Linux and macOS ones come from `packages.yml`, which `build.yml` uses too. Also `scoop install lightline`. The website links to these names (`releases/latest/download/<name>`), so renaming one means changing `site/index.html` too.
- winget (`LightLine.LightLine`): first version by hand with `python installer/winget/make_manifests.py X.Y.Z`, `winget validate`, show the maintainer the PR text, then PR to `microsoft/winget-pkgs`. After that, `WINGET_ENABLED=true` plus the `WINGET_TOKEN` secret lets release.yml submit later versions with komac.
- SignPath signing stays off until `SIGNPATH_ENABLED` is `true`. Until then users see SmartScreen and are told to check the hash and use More info → Run anyway.
