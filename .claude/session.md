# LightLine session notes

Updated 2026-12-13 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Where things stand

- `main` is at `868b4ce`: PR #145 (Claude Code M4 part 1: idle stop, resume, Continue card) squash-merged 2026-12-13. Last release v0.15.0 (2026-12-08).
- **PR #146** `feat/claude-code-queue` (M4 part 2, rebased on `main`): queue questions while Claude Code answers; cost per answer on API-key sign-ins; Session/Week usage bars. Waiting for CI and the maintainer's merge.
- Release build checked live 2026-12-13 (haiku, Pro subscription): usage bars show; idle 0 wakeups/s before and after an answer (one 187 burst right after the answer, not repeated in 60 s); `claude.exe` gone after the 10-min idle stop.
- **Designs waiting for approval** (uncommitted, in `design/`): `column-selection-design.html` (Shift+Alt/middle drag, Ctrl+Shift+Alt+arrows, Column Selection Mode, 10,000-line cap) and `scm-history-design.html` (branch/tag labels, open a commit's files, file diff, hover card, copy menu, to push/pull, this file's history, Load more; screenshot in `design/screens/scm-history-current.png`).
- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author). CI uses Rust 1.98, so its clippy can be stricter than the local 1.97 (the picture PR failed once on `chunks_exact_mut`).
- Releasing is allowed when the maintainer says so (v0.15.0: notes PR, merge on green CI, `gh workflow run release.yml -f version=X.Y.Z`).
- This file is updated on `feat/claude-code-queue` and not committed: commit it with part 2's PR.

## Next (start here)

1. **Merge #146** when CI is green (squash, explicit `--subject`/`--body`). Still not checked: the dollar cost with a real API key (no key on this PC; checked with debug `LIGHTLINE_CLAUDE_BILLED=1`).
   - Then the maintainer reviews the two designs above. Open questions are listed at the end of each design file.
2. **Loose ends from v0.15.0** (small; the maintainer said "later"):
   - Try a real Ctrl+V of a Win+Shift+S screenshot in the question box (only the bitmap-to-PNG step is unit-tested).
   - Published `lightline.exe` not hashed or launched. Expected SHA-256: `742ccb0d55a2890b692b3c1302063f0d1e8cdb85085ddc24c16f3d74c3dbd3d7`.
   - Pictures not run against the real Anthropic API, nor with Claude Code.
   - `debug::tests::debugpy_session_*` failed on clean `main` before (panic at `debug.rs:1077`) but passed in both full runs on 2026-12-12: likely load flakiness, still unexplained.
3. **Not approved yet**:
   - Claude Code M2: AI panel restyle (step lines, inline diffs, task list).
   - Other Claude Code ideas (2026-12-03 list): Fix with Claude Code from Problems; Continue in terminal (`claude --resume <id>`); "Uses CLAUDE.md" tag / offer `/init`; thinking progress from `thinking_tokens`. Mockup: `design/claude-code-next-design.html`.
   - Pictures: thumbnails on the chips (left out on purpose: a GDI draw and decode on every composer paint); keeping pictures in saved chats.

## Backlog (no code yet)

- Column/box selection (Alt+Shift+drag).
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
- Live Claude Code tests use the maintainer's real Claude limits (2026-12-12 runs took the 5-hour session from 67% to 94%): keep questions short and runs few.
- Never `taskkill /IM lightline.exe`: it can kill the maintainer's own editor (the classifier blocks it). Find the test PID by its exe path (copy the exe into the scratchpad first) and kill by PID.
- Downloading a release exe can crawl (about 0.5 MB/min on 2026-12-08). Run it in the background and compare against the asset size from `gh release view --json assets`.
- Hooks in this setup ask for facts before the first edit of a file, a new script file, or a destructive command (rm): state them in text, then retry the same call.
- Keys that must reach loop hooks have to be **posted**, not sent. Launch with `SW_SHOWNOACTIVATE` so the test window never takes the maintainer's keystrokes.
- Idle counts use `\Thread(lightline*)`, so the exe must be named `lightline.exe`. psutil's process context-switch count goes negative when threads exit; use the per-thread counter.
- Portable toolchains (Go, clangd, gopls) live in `D:\DevTools\lightline`.
