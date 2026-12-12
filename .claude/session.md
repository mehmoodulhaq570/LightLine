# LightLine session notes

Updated 2026-12-12 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Where things stand

- v0.15.0 is released (2026-12-08): pictures in the AI chat (#143), Claude Code's permission questions and Undo these changes (#141, #142). Release run, GitHub release and Scoop manifest (`4025676`) are all in. [Unreleased] in CHANGELOG is empty.
- `main` is at `4025676`. **In progress: branch `feat/claude-code-resume`** (not committed): Claude Code M4 part 1. Kept chats store the session (`StoredChat.claude_session`, index `claude` flag); opening one resumes it; the empty panel shows a "Continue …?" card after a restart (`claude_offer_check` on panel open, once per chat folder); `CLAUDE_IDLE_TIMER` (34, one-shot, 10 min; debug `LIGHTLINE_CLAUDE_IDLE_MS`) stops `claude` after an answer; `Event::ResumeLost` (Claude Code's `startup_failure_reason: resume_target_not_found`) re-asks in a new conversation with a note. CHANGELOG and USER_GUIDE done. All tests, fmt, Clippy pass. Live-checked 2026-12-12 (haiku): idle stop, resume after idle, Continue after restart, lost session fallback. Idle wakeups: ~1/s in the debug build with or without Claude Code (same as baseline).
- Part 1 is PR #145 (pushed, not merged). **Part 2 on branch `feat/claude-code-queue`** (from part 1): queue (`ai.claude_queued`, MAX_QUEUED 5, "Next:" rows via `paint_ai_queued`; sent by `claude_send_queued` on Done; Stop/new chat put them back in the box via `claude_unqueue`), cost per answer (`total_cost_usd` adds up per program, so the Reader sends the difference as `ClaudeNews::Cost`; shown only when `init`'s `apiKeySource` isn't "none"; debug `LIGHTLINE_CLAUDE_BILLED=1` forces it), usage from `rate_limit_event` (`unifiedWindows.five_hour/seven_day.utilization`) on the last answer's row as bars (`paint_claude_usage`; amber from 80%, red from 95%). Part 2 committed and pushed (`feat/claude-code-queue`, no PR yet; it sits on #145). Tests, fmt, Clippy pass; live-checked 2026-12-12 (queue order, ✕, Esc back to box, cost, usage). Docs and CHANGELOG done.
- This file and `session-history.md` were updated after the release and are uncommitted on purpose: commit them with the next PR (branch first, `main` takes changes by PR).
- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author). CI uses Rust 1.98, so its clippy can be stricter than the local 1.97 (the picture PR failed once on `chunks_exact_mut`).
- Releasing is allowed when the maintainer says so (v0.15.0: notes PR, merge on green CI, `gh workflow run release.yml -f version=X.Y.Z`).

## Next (start here)

1. **Loose ends from v0.15.0** (small, do first):
   - Try a real Ctrl+V of a Win+Shift+S screenshot in the question box (only the bitmap-to-PNG step is unit-tested; the maintainer's clipboard was left alone).
   - Published `lightline.exe` was not hashed or launched (download too slow). Expected SHA-256: `742ccb0d55a2890b692b3c1302063f0d1e8cdb85085ddc24c16f3d74c3dbd3d7`. Optional: hash it and check start time and idle wakeups against v0.14.0.
   - Pictures not run against the real Anthropic API, nor with Claude Code (it gets "Look at the image <path>"; a file in `%TEMP%` may trigger Claude Code's own permission question).
   - `debug::tests::debugpy_session_*` (2 tests) fail on clean `main` too, with debugpy installed (panic at `debug.rs:1077`). Find out why. `syntax::multiline_comments_and_strings_keep_state`, the prettier test and `a_server_that_goes_quiet_can_still_be_stopped` failed once each in a full run and passed alone: load flakiness.
2. **Recommended next feature: Claude Code M4** (resume a chat after LightLine restarts, queue the next question while Claude Code works, cost line under each answer). Needs a plan and the maintainer's go-ahead first.
3. **Not approved yet**:
   - Claude Code M2: AI panel restyle (step lines, inline diffs, task list).
   - Other Claude Code ideas (2026-12-03 list): end the idle `claude` program after ~10 min and `--resume`; Fix with Claude Code from Problems; usage line from `rate_limit_event`; Continue in terminal (`claude --resume <id>`); "Uses CLAUDE.md" tag / offer `/init`; thinking progress from `thinking_tokens`. Mockup of today vs next: `design/claude-code-next-design.html`.
   - Pictures: thumbnails on the chips (left out on purpose: a GDI draw and decode on every composer paint); keeping pictures in saved chats (they store only the chip).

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
- Never `taskkill /IM lightline.exe`: it can kill the maintainer's own editor (the classifier blocks it). Find the test PID by its exe path (copy the exe into the scratchpad first) and kill by PID.
- Downloading a release exe can crawl (about 0.5 MB/min on 2026-12-08). Run it in the background and compare against the asset size from `gh release view --json assets`.
- Hooks in this setup ask for facts before the first edit of a file, a new script file, or a destructive command (rm): state them in text, then retry the same call.
- Keys that must reach loop hooks have to be **posted**, not sent. Launch with `SW_SHOWNOACTIVATE` so the test window never takes the maintainer's keystrokes.
- Idle counts use `\Thread(lightline*)`, so the exe must be named `lightline.exe`. psutil's process context-switch count goes negative when threads exit; use the per-thread counter.
- Portable toolchains (Go, clangd, gopls) live in `D:\DevTools\lightline`.
