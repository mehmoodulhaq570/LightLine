# LightLine session notes

Updated 2026-12-14 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Where things stand

- v0.17.0 released 2026-12-13: #150 History layout, #151 branch pills and commit card, #152 section headings (`paint_section_heading`, `heading_font`), #153 Cargo.toml follows the release version (release.yml checks it; bump it in the notes PR). Pull `main` after the release for the Scoop commit.
- Unchecked: Claude Code's dollar cost with a real API key (no `ANTHROPIC_API_KEY` on this PC).
- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author). CI uses Rust 1.98, so its clippy can be stricter than the local 1.97.
- Releasing is allowed when the maintainer says so (notes PR, merge on green CI, `gh workflow run release.yml -f version=X.Y.Z`).
- The live driver for History is `scm.py` in the session scratchpad (`SCENARIO=remote` with `mkrepo.sh` makes a repo 4 ahead, 3 behind).

- 2026-12-13: Source Control layout (`design/scm-panel-layout-design.html`): tags as release lines (`GitRow::Release`), branch chips at the right, dimmed `feat(x):` prefixes (`conventional_prefix`), 2 px graph line, (its branch card and "Commit N files" were reverted in #151). Live driver: `scm.py` + `mkrepo.sh` in session 389784035419's scratchpad (adds SW_SHOWNOACTIVATE and NOACTIVATE/TOOLWINDOW).

## Next (start here)

0. **Done 2026-12-15 (#170, `54dc926`): incremental highlight for streamed AI code blocks.** Re-checked on `main`: snippet tests pass; timing 73 ms fresh vs 7 ms incremental (PC idle). Old notes: (backlog item: ~120 ms pauses while a long code block streams in). On branch `perf/ai-code-highlight`, changes **uncommitted** in the working tree (the stash was popped and dropped): `SnippetHighlighter` in syntax.rs (keeps the last `Parsed`, `Parsed::become_text` applies the new text as one edit + `reparse`), shared by the chat's snippets through `SnippetFonts.1` (markdown_view.rs, `Layouter::highlighter`; the preview still uses `highlight_snippet`). Done: `cargo fmt --check` and Clippy clean; the 2 new tests pass (`a_streamed_snippet_gets_the_same_colors_as_a_fresh_parse`, `a_snippet_highlighter_follows_shrinking_and_other_code`). 2026-12-15: full `cargo test` passes; release timing (56 KB block, per 100-byte piece) fresh 143–152 ms vs incremental 16–19 ms (3 runs); CHANGELOG bullet added. Left: commit, PR, CI, squash-merge, re-check on `main`. A live check could stream a long code answer from the fake Ollama server.
0. Done 2026-12-14 (#168, `efec58a`): Claude Code M2 (tool lines, inline diffs, task list; `design/claude-code-next-design.html` part 2). Tested with a fake `claude` only; not yet against the real program (it assumes the task list comes as `TodoWrite`). `ToolLine`/`tool_diff`/`todo_tasks` in ai_project.rs, `tool_line`/`finished_step` in claude_code_chat.rs, `ai_tool_line`/`ai_tasks` in render/ai_assistant.rs, Open diff = `claude_show_answer_diff` (mode `claude_answer_diff`). Live driver: `drive.py` + `send.py` + fake `claude` (`fake_claude.py`, `bin/claude.cmd`, `FAKE_RUN_DELAY`) in `%TEMP%\claude\m2live`; it launches with SW_SHOWNOACTIVATE (the old live.py didn't, and once took the maintainer's keystrokes).
   Next after the highlight fix: one short question to the real Claude Code (Haiku, throwaway folder) to confirm the task card and step results.
0. Done 2026-12-13 (#151): branch row and Commit button back to v0.16.0 (the #150 card and `GitButton::Sync` are gone); branch pills (`paint_git_ref_pill`, `ref_name_parts`); new commit card (`GitCard` in git_history.rs, `paint_git_card`; `semibold_font` and `DebugGlyph::Cloud` added). Design: `design/scm-refs-card-design.html`.

1. **Loose ends from v0.15.0**: a real Ctrl+V of a screenshot in the question box; pictures against the real Anthropic API and Claude Code. (2026-12-14: `debug::tests::debugpy_session_*` pass 6 of 6 runs on `main`, alone and in the full suite; the earlier panic at `debug.rs:1077` was the 30 s event timeout, most likely when the PC was busy.)
2. **Not approved yet**:
   - Other Claude Code ideas (2026-12-03 list): end the idle `claude` program after ~10 min and `--resume`; Fix with Claude Code from Problems; usage line from `rate_limit_event`; Continue in terminal (`claude --resume <id>`); "Uses CLAUDE.md" tag / offer `/init`; thinking progress from `thinking_tokens`. Mockup of today vs next: `design/claude-code-next-design.html`.
   - Pictures: thumbnails on the chips (left out on purpose: a GDI draw and decode on every composer paint); keeping pictures in saved chats (they store only the chip).

## Installer (2026-12-15, branch `feat/installer`)

- Inno Setup 6.7.3 (`installer/lightline.iss`, PNG pictures from `installer/make_images.py`); release.yml builds `lightline-setup.exe` / `-arm64.exe` after packaging (pinned download + SHA-256), SignPath steps gated. Per-user, tasks: desktop icon (off), Open with LightLine (files, folders, folder background), PATH. Folder argument now opens as workspace (window.rs). Tested: silent install/uninstall checks (`%LOCALAPPDATA%\Temp\llbench\installer_test.ps1`), wizard pages on hidden desktop (`wizard.py`), the workflow step run locally. Not tested: a real release run; ARM64 setup only compiled. Inno Setup is installed on this PC via winget (user scope).

## Updates and winget (planned 2026-12-15; no release until the maintainer says)

- Plan 1, Check for Updates (branch `feat/check-updates`): `src/updates.rs` (GitHub latest-release API, only when chosen; `LIGHTLINE_UPDATE_URL` in debug builds), `windows_app/updates.rs` (palette id 79, Help menu, dialog per install kind: installer / portable / Scoop). No auto-download until signed releases (#13). Live-checked hidden with `live_update.py` (fake server: newer, same, offline).
- Plan 2, winget: ID decided **`LightLine.LightLine`** (publisher shown as Mehmood-Ul-Haq). Part A now: manifest template in `installer/winget/` + komac step in release.yml gated by `WINGET_ENABLED` (needs a winget-pkgs fork + `WINGET_TOKEN` secret from the maintainer). Part B after the next release: validate, test-install, first manual PR to microsoft/winget-pkgs (show the PR text first).
- Issues opened 2026-12-15: #172 SECURITY.md, #173 accessibility (UIA). Private vulnerability reporting still off; asked whether to turn it on.

## Competitor: RSCode (github.com/rokartur/rscode)

- 2026-12-15: VS Code 1.150 port on GPUI + Bun extension host, ~9.4k stars in 3 weeks. Benchmarked on this PC with their method (`%LOCALAPPDATA%\Temp\llbench\bench.py`, hidden desktop, VS Code 1.150.0 checkout, 22,370 files, median of 5): LightLine 0.17.0 vs RSCode 1.150.0.1: window 0.05 vs 0.39 s; ready 0.30 vs 3.95 s; CPU until ready 1.08 vs 4.28 s; peak private 99 vs 491 MiB; at 90 s private 6 vs 337 MiB, working set 32 vs 264 MiB; idle 0.10 vs 0.78 % of a core; quit 0.05 vs 0.09 s.

## Backlog (no code yet)

- Custom keybindings (`keybindings.json`; `key()` and the menu bar need a lookup table).
- LSP call hierarchy and semantic tokens (measure semantic-token paint cost first).
- Language extensions: `indents.scm`, `injections.scm`, `outline.scm`.
- Later or blocked: code signing (SignPath; closes #13); MCP for the AI Assistant, debug adapter recipes, WASM extensions.

## Decisions that still apply

- 2026-11-30: mature the project before new features. MCP, debug adapter recipes and WASM wait.
- The Run configuration panel stays drawn by LightLine, never native Windows controls.
- 2026-12-04: per-key syntax cost (1.8-2.3 ms worker CPU) and startup (86-93 ms) measured; no change needed.

## Live testing notes

- Claude Code live driver: `live.py` + `send.py` in `C:\Users\mehmo\AppData\Local\Temp\claude\s\802082950132\scratchpad` (2026-12-12 copy; adds `KEEP=1` to keep the profile across restarts, `procs` (child processes) and `measure N` (thread context switches/s after WM_KILLFOCUS)). The Ctrl+Shift+P chord right after launch sometimes misses and types into the editor: check the first screenshot. Hidden window, isolated APPDATA, commands via `cmd.txt`; `SCENARIO=dirty` with `PRETYPE`/`PREKEYS` types into the editor first. `SCENARIO=review` takes `ENDPOINT`, `MODEL`, `ACCESS` (`ask`/`always`/`off`) env vars for any OpenAI-style server.
- No real model needed: a 40-line fake Ollama server (`/v1/models`, `/api/show` capabilities, `/v1/chat/completions` SSE, logs each request body) checks request shapes. Attach a workspace file with `type @name`, `key ENTER` instead of the clipboard or a file dialog.
- `send.py` of `quit` never gets a "done" and waits 300 s: run it under `timeout 20`.
- Never `taskkill /IM lightline.exe`: it can kill the maintainer's own editor (the classifier blocks it). Find the test PID by its exe path (copy the exe into the scratchpad first) and kill by PID.
- Downloading a release exe can crawl (about 0.5 MB/min on 2026-12-08). Run it in the background and compare against the asset size from `gh release view --json assets`.
- Hooks in this setup ask for facts before the first edit of a file, a new script file, or a destructive command (rm): state them in text, then retry the same call.
- Keys that must reach loop hooks have to be **posted**, not sent. Launch with `SW_SHOWNOACTIVATE` so the test window never takes the maintainer's keystrokes.
- Idle counts use `\Thread(lightline*)`, so the exe must be named `lightline.exe`. psutil's process context-switch count goes negative when threads exit; use the per-thread counter.
- Portable toolchains (Go, clangd, gopls) live in `D:\DevTools\lightline`.
