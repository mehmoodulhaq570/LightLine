# LightLine session notes

Updated 2026-12-28 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Linux/macOS port (start here)

The plan is `docs/port/PLAN.md`; the maintainer said "go" with permissions P1–P8, and asked Claude to keep going step by step without waiting for a command each time. Progress, with numbers for every PR, is in `docs/port/PROGRESS.md`; its first section, "The idea in plain words", explains the adapter (plug and socket). Nothing is released.

Claude merges its own `claude/port-*` PRs when they meet PLAN §1b:
- CI is green;
- screenshots are identical;
- stale pixels after scrolling are no more than on the base;
- `perf.yml` shows no slowdown;
- the review is clean;
- the exe size is within ±1%.

**Done and merged:**
- Step 0: the experiments and the screenshot check.
- Step 1: Canvas (#228–#238).
- Step 2.1: input (#239–#241).
- Step 2.2: the window, redraw, timers, `Waker`, and the paint entry (#242–#245).
- Step 2.3: dialogs that don't block (#248–#254). `App::ask(hwnd, Ask { .., then: Then })` in `ask.rs` shows the dialog and returns at once. The answer comes back as DIALOG_ANSWER_MESSAGE (WM_APP+14), and `answered` runs the `Then`. While a dialog is up, window.rs handles only the answer and WM_PAINT. Background wakes are kept in `missed_wakes` and sent again afterwards. Close and save prompts go on through `close_from`/`closing_answered` (`Closing::Window | Workspace`, `close_confirmed`).

**2.3j, merged as #254:**
- "File changed on disk" while saving asks (`ask_keep_own_version`, `Then::SaveOverDisk`).
- Callers pass what to do once saved: `save_then(hwnd, after)` and `save_if_dirty(hwnd, again)`. After Overwrite, Run, Debug and similar commands run again, and closing goes on (`overwrite_confirmed` makes the second save skip the question).
- `show_dialog` and its nested message loop are removed.
- A review found one bug, fixed in ff7a6c3: a run configuration showed a false error after Overwrite. While asking it now returns "handled".
- Not tried in the real app: Ctrl+S, Run and closing a tab on a file another program changed or deleted.

**Next:**
- 2.4 is merged (#255–#260); 2.5 and 2.6 are #261 (branch `claude/port-2.5-2.6`). Then Step 3, by `docs/port/STEP3.md`; PROGRESS.md has a row for each part.
- On 2026-12-28 the maintainer approved an overnight run through all steps, with parallel branches and worktrees where parts are independent: merge each PR once every check passes, find the cause of any failure, and plan before anything unsure.
- Give each worktree its own `CARGO_TARGET_DIR`: sharing one mixes up their builds of the library.

**PR #246** (`claude/port-session-notes`, an older version of this section) is out of date; this file replaces it. It can be closed once the maintainer agrees.

**Branches:** about 34 merged or superseded `claude/` branches are still on GitHub. The proxy here refuses branch deletion (HTTP 403), so the maintainer deletes them with `git push origin --delete …`.

**Local checks** (in the cloud container): the Bash hook blocks any command whose text contains a cargo build, test or clippy command, even inside a heredoc, so write notes and PR bodies with Write or Edit. Clippy runs only in CI, so watch for lints such as `let_and_return`. Run:
- `CARGO_INCREMENTAL=0 cargo check -q --locked --target x86_64-pc-windows-gnu --all-targets` (needs `apt-get install gcc-mingw-w64-x86-64` and `rustup target add x86_64-pc-windows-gnu`);
- `cargo fmt --check`.

**The per-PR routine:**
1. Restart the branch from `origin/main` after the previous merge, and update PROGRESS.md.
2. Open the PR with `gh api repos/mehmoodulhaq570/LightLine/pulls` and `-F body=@file`.
3. Run `perf.yml` on the branch (`gh api -X POST …/actions/workflows/perf.yml/dispatches -f ref=<branch>`). For exe size, run `build.yml` on the branch and on `main`.
4. Subscribe to the PR, and start a correctness review agent (plus perf-guard when the change touches paint or input).
5. When the checks finish, read the pixels log (`^\| [a-z]|Wheel`) and the perf log (`^(rust|markdown) (release|new) \{'wakeups`).
6. Squash-merge with `gh api -X PUT …/pulls/N/merge -f merge_method=squash -f sha=<head>`.

## Where things stand

- **v0.18.0 released 2026-12-15** (Latest; installer, Check for Updates, streamed-code speedup, security updates). v0.18.0-rc.1 stays as a pre-release. Scoop is on 0.18.0. Unreleased on `main`: #186 (outline/indents) and #187 (keybindings.json).
- Release notes format (#181, merged 2026-12-15): CHANGELOG sections open with `### Highlights` (3–4 bullets) and end with a `**Downloads:**` line; release.yml no longer uses `--generate-notes` (its @mentions put the maintainer in Contributors), it appends only the Full Changelog link. The live v0.18.0 release body was rewritten the same way. 2026-12-16: outside contributors get a `**Thanks** to @login …` line before Downloads (v0.18.0 now thanks @Adam-dods, #169).
- CI now has a `rustsec` job (`security-audit.yml`, cargo-audit 0.23.0) on every push and PR. A new RustSec advisory turns it red: `cargo update -p <crate>` and re-check.
- **winget: PR microsoft/winget-pkgs#507383 open**. CLA signed 2026-12-15 (`license/cla` SUCCESS); now Microsoft's validation pipeline and a moderator review (days). Fork `mehmoodulhaq570/winget-pkgs`, branch `LightLine.LightLine-0.18.0`. If a check fails, fix the files on that branch through the contents API (no clone: the repo is huge, D: is tight).
- LocalManifestFiles is enabled in winget on this PC (maintainer did it); turning it off needs an admin terminal: `winget settings --disable LocalManifestFiles`.

## Done 2026-12-24

- v0.20.0 vs v0.19.0 speed check (table in CHANGELOG v0.20.0). Script: `tools/perf_check.py`; now a release step in CLAUDE.md.
- Idle wakeups are 0/s in both (2026-12-25). The old 5-10/s was Windows' UAC Input Indicator thread on the hidden desktop; the script now skips it.
- Markdown code-block typing: #207's coloring costs ~0.7 M cycles (~0.2 ms)/key in a 6 KB block (A/B on v0.20.0, 2026-12-25). Accepted, not fixed.

## Next (start here)

1. #507383 passed validation (`Azure-Pipeline-Passed`, `Validation-Completed`, 2026-12-16); waiting for a moderator. Reply to moderator questions (show the maintainer any comment first).
2. After it merges: maintainer creates a `public_repo` token as secret `WINGET_TOKEN` and sets variable `WINGET_ENABLED=true`; from then release.yml's winget job (komac) sends each release.
3. Loose ends from v0.15.0: a real Ctrl+V of a screenshot in the question box; pictures against the real Anthropic API and Claude Code.
4. Not tested: the ARM64 setup (no ARM PC). Unchecked: Claude Code's dollar cost with a real API key.

## Done 2026-12-19

- `feat/uia-step0` (committed, not pushed): AccessKit (`accesskit` 0.25, `accesskit_windows` 0.35) in `windows_app/accessibility.rs`. Adapter starts only if SPI_GETSCREENREADER is on (launch or WM_SETTINGCHANGE) or on a UIA client's first WM_GETOBJECT (that one gets DefWindowProc, start is posted as WM_APP+13). Tree = one Window node with no label, so UIA names it from the title bar. Checked hidden with .NET UIAutomationClient (`uiacheck\check.py`): first ask Win32, second ask AccessKit, name "README.md — LightLine IDE"; threads 6 without a client, 13 after. Next: plan step 1 (editor text + caret as a UIA text pattern), needs go-ahead.

## Done 2026-12-17

- Merged #186 (2026-12-18): extension `outline.scm` fills Ctrl+P `@` without a language server; `indents.scm` decides Enter's indent.
- PR #189 `feat/injections` (2026-12-18, pushed): extension `injections.scm` colors embedded code (`src/syntax/injections.rs`): one tree per embedded language over its parts (included ranges, file coordinates, so the host's InputEdit applies); parts kept and moved with edits, re-found only on changed rows (a whole-file query cost 27-50 ms/key); a language untouched by an edit isn't reparsed; parts that came/went parse that language afresh. Release measure, 3,000 lines with 300 parts: 1.4 ms/key with or without. Host spans carved out inside parts (overlapping spans draw text twice). Tests: unit (Rust host, raw strings as JSON, random edits = fresh parse) and `tests/injections_live.rs` (real HTML ext, `<script>` as JS); screenshot hidden (`injcheck\make.py`). Not done: Markdown fences in the editor (own code, not tree-sitter; separate step).
- PR #188 `feat/keybinding-chords` (2026-12-18, pushed): two-step shortcuts (`"ctrl+k ctrl+s"`): lib `parse_keys`/`keys_label`, `Binding::then`; Keymap keys are `(Chord, Option<Chord>)` plus `starts`; `App::pending_chord` waits, status bar says so (kept past 5 s), `chord_ate_char` + `ANY_CHAR` stop the keys typing; click/focus loss cancel; a one-step key that starts a chord is skipped. Live-checked hidden (`chordcheck\make.py`). Mockup: `design/chords-injections-a11y-design.html` (also injections and UIA). Next: injections.scm, then a UIA plan.
- Merged #187 (2026-12-18, squash `d671eb4`, branch deleted): `keybindings.json` (lib `keybindings.rs` parser; `windows_app/keybindings.rs` Keymap, checked at the top of `key()` after the full-window cards; bound Alt chords beat menu Alt+letters in window.rs). Command id 80 = Open Keyboard Shortcuts (JSON). Live-checked hidden: remap, key off, Alt+G, menu shows F6, skipped entry named at startup. 2026-12-18: Command Palette rows show the user's key (`Keymap::palette_keys`; keeps non-chord keys like Go to Line's `:`), screenshot-checked hidden (`kbcheck\make_kb.py` builds a driver from `live.py`). Not done: two-step chords. Flaky under load: `ai::tests::a_server_that_goes_quiet_can_still_be_stopped` (500 ms cancel can beat the first piece), Prettier/debugpy live-ish tests.

## Done 2026-12-16

- Merged as #184: right-click a problem in Problems → Explain / Fix with AI ("Fix with Claude Code" asks Claude Code to edit the file; busy Claude Code queues it; the problem under the cursor wins over a worse one on the line); 24x16 picture thumbnails on chips (decoded once on a worker, cached per path, max 64); saved chats copy pictures into `chats\<ws>\<id>\` and reload the newest 8. Live-checked in a hidden window with real Claude Code (Haiku). Design: `design/claude-code-six-design.html`.
- Dropped after review with the maintainer: thinking-token progress, CLAUDE.md tag, Continue in terminal. Idle stop, usage line and resume were already built (v0.15.0–v0.17.0).

- Private vulnerability reporting on; `SECURITY.md` + README Security section (PR #183, closes #172).
- Real Claude Code check on the published v0.18.0 exe (Haiku, throwaway repo): Search/Edit/Run step lines with results, edit card with diff, Run output, refused step in red with reason, folded summary "Looked at 2 places · 1 change", "7 steps · 1 min 48 s". All 14 child processes died with LightLine. Note: `claude` loads the maintainer's global CLAUDE.md and hooks, so answers mention "edit gate" facts and offer commits; not a LightLine issue.
- v0.18.0-rc.1 release body rewritten with Highlights first, no @mentions.
- Deleted `%LOCALAPPDATA%\Temp\llbench` (644 MB; the PATH backup in it matched the current PATH except a Warp folder that no longer exists).

## Not approved yet

- Hover preview of a picture chip (in the design page, not built).

## Backlog (no code yet)

- LSP call hierarchy and semantic tokens (measure semantic-token paint cost first).
- Markdown editor: color fenced code by its language (preview already does).
- Accessibility (UIA), issue #173.
- Later or blocked: code signing (SignPath; closes #13, unlocks auto-update); MCP for the AI Assistant, debug adapter recipes, WASM extensions.

## Decisions that still apply

- 2026-11-30: mature the project before new features. MCP, debug adapter recipes and WASM wait.
- The Run configuration panel stays drawn by LightLine, never native Windows controls.
- 2026-12-04: per-key syntax cost (1.8-2.3 ms worker CPU) and startup (86-93 ms) measured; no change needed.
- 2026-12-15: winget ID `LightLine.LightLine`; komac pinned with hash, not the WinGet Releaser Action.
- Releases: try a risky workflow change as `X.Y.Z-rc.N` first (pre-release: not Latest, Scoop and winget skip it).

## Working notes

- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author; `Co-authored-by` for outside contributors whose commits we take). CI uses Rust 1.98; local is 1.97.
- Releasing when the maintainer says so: notes PR (CHANGELOG section + `Cargo.toml` version + `cargo check`), merge on green CI, `gh workflow run release.yml -f version=X.Y.Z`, then check assets, Scoop commit, and run the installer test.
- Outside PRs: check pinned versions and SHAs really exist; "Allow edits by maintainers" off means taking the commit into our own branch.
- Hooks here ask for facts before the first Bash call, new files, and anything with `rm`/`reset --hard`/`Remove-Item`: state them, then retry. `reset --hard` stays blocked even then; use a fresh branch instead.
- Git Bash rewrites `/D...` flags for Windows programs (ISCC): run those from PowerShell.
- D: is tight (9 GB free after `cargo clean --profile dev` on 2026-12-15). Build with `CARGO_INCREMENTAL=0`.
- cargo-audit 0.23.0 prebuilt: `%TEMP%\claude\s\audit023\` (`cargo-audit.exe audit --file Cargo.lock`).
- Never run a LightLine exe directly to read its version: it has no `--version` and opens a window on the maintainer's screen.

## Live testing notes

- Claude Code live driver: `live.py` + `send.py` in `C:\Users\mehmo\AppData\Local\Temp\claude\s\802082950132\scratchpad` (`KEEP=1`, `procs`, `measure N`). Ctrl+Shift+P right after launch sometimes types into the editor: check the first screenshot. `SCENARIO=dirty` (`PRETYPE`/`PREKEYS`), `SCENARIO=review` (`ENDPOINT`, `MODEL`, `ACCESS`).
- A 40-line fake Ollama server checks request shapes without a real model. Attach a workspace file with `type @name`, `key ENTER`.
- `send.py` of `quit` never gets "done": run it under `timeout 20`.
- Never `taskkill /IM lightline.exe`: find the test PID by its exe path and kill by PID.
- Release downloads can crawl: run them in the background.
- Keys that must reach loop hooks are **posted**, not sent. Launch with `SW_SHOWNOACTIVATE`.
- Idle counts use `\Thread(lightline*)`, so the exe must be named `lightline.exe`; use the per-thread counter, not psutil's.
- Portable toolchains (Go, clangd, gopls) live in `D:\DevTools\lightline`.
