# LightLine session notes

Updated 2026-12-08 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Where things stand

- v0.15.0 is released (2026-12-08): pictures in the AI chat (#143), Claude Code's permission questions and Undo these changes (#141, #142). [Unreleased] in CHANGELOG is empty.
- `main` is at the v0.15.0 release commit (after #143, `dc20532`). Nothing in progress.
- Merging PRs: squash with explicit `--subject`/`--body` (no maintainer co-author).

## Next

1. **Pick the next feature** (nothing approved). Pictures in AI chat shipped in v0.15.0: pictures are attachments (`Attachment.image`), `sent_image`, `ChatEntry.images`, Ollama vision check on the worker, `clipboard::paste_image`. Not live-tested: a real Ctrl+V paste, Anthropic, Claude Code with a picture. Chips have no thumbnail on purpose (GDI cost).
2. **Not approved yet**:
   - Claude Code M2: AI panel restyle (step lines, inline diffs, task list).
   - Claude Code M4: resume a chat after LightLine restarts, queue the next question while Claude Code works, cost line under each answer.
   - Other Claude Code ideas (2026-12-03 list): end the idle `claude` program after ~10 min and `--resume`; Fix with Claude Code from Problems; usage line from `rate_limit_event`; Continue in terminal (`claude --resume <id>`); "Uses CLAUDE.md" tag / offer `/init`; thinking progress from `thinking_tokens`. Mockup of today vs next: `design/claude-code-next-design.html`.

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

- Claude Code live driver: `live.py` + `send.py` in `C:\Users\mehmo\AppData\Local\Temp\claude\s\078306336275\scratchpad` (may be gone after a reboot). Hidden window, isolated APPDATA, commands via `cmd.txt`; `SCENARIO=dirty` with `PRETYPE`/`PREKEYS` types into the editor first.
- Keys that must reach loop hooks have to be **posted**, not sent. Launch with `SW_SHOWNOACTIVATE` so the test window never takes the maintainer's keystrokes.
- Idle counts use `\Thread(lightline*)`, so the exe must be named `lightline.exe`. psutil's process context-switch count goes negative when threads exit; use the per-thread counter.
- Portable toolchains (Go, clangd, gopls) live in `D:\DevTools\lightline`.
