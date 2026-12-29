# LightLine session notes

Updated 2026-12-29 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Now (start here)

**The Linux/macOS port is finished and merged (#224–#278, 2026-12-28).** LightLine runs natively on Windows, Linux and macOS from one codebase. Nothing is released; Linux and macOS are a preview behind `--cfg port_ui`.

Read these instead of old notes:
- `docs/port/HANDOVER.md`: what is left for the maintainer (hand tests per system, Apple signing, how to release) and what is worth doing next.
- `docs/port/PROGRESS.md`: every PR, and all the numbers. `STEP3.md` and `STEP6.md` beside it say why things are as they are, with known gaps.
- `docs/LINUX_MACOS.md`: the page for users.
- `CLAUDE.md`, "The platform layer": the rules for new code.

**Waiting for the maintainer:**
- Trying the packages by hand, Windows first: Open and Save As, closing with unsaved new files, the Explorer's right-click menu. Packages of `fba7c90`: run 52389803515, kept until 2027-01-04; after that run `build.yml` again.
- When to release. Unreleased on `main` for Windows: see `CHANGELOG.md`. It names no Linux or macOS on purpose, since that section becomes the next release's description; the text for them is in HANDOVER.md.
- The macOS identifier `io.github.mehmoodulhaq570.lightline`, before the first macOS release.
- Closing PR #246 (an old version of these notes) and deleting merged `claude/port-*` and `claude/fix-*` branches on GitHub: the proxy refuses it to Claude (HTTP 403).

**Decided on 2026-12-28:**
- macOS starts in about 0.2 s on GitHub's Mac, over the bar of 1.5 times Windows. An empty AppKit app needs as long, so the maintainer accepted it.
- The server list fetched from GitHub (`registry/servers.toml`) can't change how LightLine starts a server it knows: that comes from the built-in copy and needs a release.
- Screen readers on Linux and macOS wait for #173, whose tree has only the window so far.

**Known, not fixed:**
- Double-clicking the right half of a word's last letter selects what comes after the word: a click counts for the nearest gap, and `word_around` (`ai_composer.rs`) looks at the character after it. In the editor since #247, and in the AI question box before.
- The `tools` job in `portable.yml` can hit GitHub's limit of 60 anonymous lookups an hour ("extension lookups ... used up"). Run it again.

## Working on it in the cloud

**What a PR needs before Claude merges it** (PLAN §1b): CI green, 39 identical views with no more stale pixels than the base, no slowdown in `perf.yml`, the exe's size within ±1%, and a clean review (perf-guard too, for painting or input).

**CI:**
- A PR that conflicts with `main` starts no checks: only GitGuardian shows up.
- macOS runners are scarce. A job that waits about 15 minutes is cancelled ("completed cancelled", no steps). Queue few at a time and re-run once. Good enough when the same library code passed on a Mac elsewhere; a failed job never is.
- Artifacts can't be downloaded here. The app checks print their pictures into the log as `PNG <name> <base64>` lines.
- `perf.yml` runs five rounds, so single runs differ by up to 10%. Compare the rounds in pairs, or the two builds in turn on one runner.
- Only workflows that `main` knows can be dispatched. To measure something once, replace `perf.yml` on a throwaway branch.

**Tools:** `tools/linux_check.py` and `mac_check.py` drive LightLine, `linux_perf.py` and `mac_perf.py` measure it, `check_pins.py` compares pinned downloads with GitHub's digests.

**Local checks:** the Bash hook blocks any command whose text has a cargo build, test or clippy command in it, even inside a heredoc: write such files with Write or Edit. Clippy and the tests run only in CI. Give each worktree its own `CARGO_TARGET_DIR`.
- Windows: `CARGO_INCREMENTAL=0 cargo check --locked --target x86_64-pc-windows-gnu --all-targets` (needs `gcc-mingw-w64-x86-64` and the rustup target).
- Linux: the same without `--target`, with `RUSTFLAGS="--cfg port_ui"`.
- macOS: `--target aarch64-apple-darwin`, with a stand-in C compiler on PATH that only makes empty objects.
- `cargo fmt --check`.

**Merging:** `gh api -X PUT repos/{owner}/{repo}/pulls/N/merge -f merge_method=squash -f sha=<head>`. After a squash, a branch that was stacked on it conflicts with `main` although it has everything: prove that `git diff <squashed head> origin/main` is empty, then `git merge -s ours origin/main`.

## Where things stand

- **v0.22.0 released 2026-12-27** (Latest).
- Release notes format (#181, merged 2026-12-15): CHANGELOG sections open with `### Highlights` (3–4 bullets) and end with a `**Downloads:**` line; release.yml no longer uses `--generate-notes` (its @mentions put the maintainer in Contributors), it appends only the Full Changelog link. The live v0.18.0 release body was rewritten the same way. 2026-12-16: outside contributors get a `**Thanks** to @login …` line before Downloads (v0.18.0 now thanks @Adam-dods, #169).
- CI now has a `rustsec` job (`security-audit.yml`, cargo-audit 0.23.0) on every push and PR. A new RustSec advisory turns it red: `cargo update -p <crate>` and re-check.
- **winget: PR microsoft/winget-pkgs#507383 open**. CLA signed 2026-12-15 (`license/cla` SUCCESS); now Microsoft's validation pipeline and a moderator review (days). Fork `mehmoodulhaq570/winget-pkgs`, branch `LightLine.LightLine-0.18.0`. If a check fails, fix the files on that branch through the contents API (no clone: the repo is huge, D: is tight).
- LocalManifestFiles is enabled in winget on this PC (maintainer did it); turning it off needs an admin terminal: `winget settings --disable LocalManifestFiles`.

## Done 2026-12-24

- v0.20.0 vs v0.19.0 speed check (table in CHANGELOG v0.20.0). Script: `tools/perf_check.py`; now a release step in CLAUDE.md.
- Idle wakeups are 0/s in both (2026-12-25). The old 5-10/s was Windows' UAC Input Indicator thread on the hidden desktop; the script now skips it.
- Markdown code-block typing: #207's coloring costs ~0.7 M cycles (~0.2 ms)/key in a 6 KB block (A/B on v0.20.0, 2026-12-25). Accepted, not fixed.

## Next, from before the port (not checked since 2026-12-16)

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
