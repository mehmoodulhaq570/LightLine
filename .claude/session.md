# LightLine session notes

Updated 2026-12-13 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Where things stand

- `main` is at `ea8c6d3` (v0.16.0 released 2026-12-13, Scoop commit pulled). In v0.16.0: #146 (Claude Code queue and cost line), #147 (column selection, palette id 78), #148 (fuller History: `windows_app/git_history.rs`, `workflow.rs` `HistoryQuery`/`commit_files`/`commit_details`/`commit_diff`, timer 35 = card delay). [Unreleased] is empty.
- Unchecked: Claude Code's dollar cost with a real API key (no `ANTHROPIC_API_KEY` on this PC).
- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author). CI uses Rust 1.98, so its clippy can be stricter than the local 1.97.
- Releasing is allowed when the maintainer says so (notes PR, merge on green CI, `gh workflow run release.yml -f version=X.Y.Z`).
- The live driver for History is `scm.py` in the session scratchpad (`SCENARIO=remote` with `mkrepo.sh` makes a repo 4 ahead, 3 behind).

- 2026-12-13: Source Control layout (`design/scm-panel-layout-design.html`): tags as release lines (`GitRow::Release`), branch chips at the right, dimmed `feat(x):` prefixes (`conventional_prefix`), 2 px graph line, (its branch card and "Commit N files" were reverted in #151). Live driver: `scm.py` + `mkrepo.sh` in session 389784035419's scratchpad (adds SW_SHOWNOACTIVATE and NOACTIVATE/TOOLWINDOW).

## Next (start here)

0. Done 2026-12-13 (#151): branch row and Commit button back to v0.16.0 (the #150 card and `GitButton::Sync` are gone); branch pills (`paint_git_ref_pill`, `ref_name_parts`); new commit card (`GitCard` in git_history.rs, `paint_git_card`; `semibold_font` and `DebugGlyph::Cloud` added). Design: `design/scm-refs-card-design.html`.

1. **Loose ends from v0.15.0**: a real Ctrl+V of a screenshot in the question box; pictures against the real Anthropic API and Claude Code; `debug::tests::debugpy_session_*` fail on clean `main` (panic at `debug.rs:1077`).
2. **Not approved yet**:
   - Claude Code M2: AI panel restyle (step lines, inline diffs, task list).
   - Other Claude Code ideas (2026-12-03 list): end the idle `claude` program after ~10 min and `--resume`; Fix with Claude Code from Problems; usage line from `rate_limit_event`; Continue in terminal (`claude --resume <id>`); "Uses CLAUDE.md" tag / offer `/init`; thinking progress from `thinking_tokens`. Mockup of today vs next: `design/claude-code-next-design.html`.
   - Pictures: thumbnails on the chips (left out on purpose: a GDI draw and decode on every composer paint); keeping pictures in saved chats (they store only the chip).

## Backlog (no code yet)

- Custom keybindings (`keybindings.json`; `key()` and the menu bar need a lookup table).
- LSP call hierarchy and semantic tokens (measure semantic-token paint cost first).
- Language extensions: `indents.scm`, `injections.scm`, `outline.scm`.
- AI answers: a growing code block under 64 KB is re-highlighted on each relayout (~120 ms pauses near the limit). Fix idea: highlight the open block only when finished, or incrementally.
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
