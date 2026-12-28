# LightLine on Linux and macOS: one-go build plan

**How this works:** the maintainer reads this plan and says **"go"**. Claude then builds native Linux and macOS versions of LightLine from start to end and stops only for the blockers listed in §4. Saying "go" approves every decision in §1.

**The idea in one line:** keep all of LightLine's editor code. Windows keeps drawing with GDI exactly as today. Linux and macOS get a new drawing and window layer behind the same small interfaces.

**Time (rough guesses, not promises):** about 3–6 weeks of Claude's work, spread over many sessions. That's the earlier estimate plus room for surprises in text drawing and keyboard input. The calendar time depends on CI and on how quickly sessions are restarted.

---

## 1. Decisions made by saying "go"

| # | Decision | What it means |
| --- | --- | --- |
| 1 | **Claude merges its own PRs** | A PR is merged (squash) only when all of these hold: CI is green on x64 and ARM64 (and Linux/macOS once those jobs exist), the perf-guard review finds nothing, `perf.yml` shows no slowdown for any change that touches painting or input, and the screenshot check shows no unexpected change on Windows. Anything less, and Claude fixes it or stops (§4). |
| 2 | **Speed bar for Linux and macOS** | On the same CI runner as the Windows build: cold start ≤ 1.5× Windows, cycles per keystroke ≤ 1.5× Windows, **0 idle wakeups**. Miss it after a real attempt to fix, and Claude stops (§4). |
| 3 | **Windows keeps GDI** | Windows users get the same drawing, the same speed and the same look. Every Windows change is a refactor checked pixel by pixel. |
| 4 | **macOS is built unsigned** | Signing and notarization need the maintainer's Apple Developer account ($99/year) and its secrets. Claude prepares the workflow steps behind a `MACOS_SIGNING_ENABLED` variable, off by default, like SignPath today. |
| 5 | **Nothing is released** | Claude adds Linux and macOS to CI and to the build workflow (`build.yml`), so downloadable builds exist as CI artifacts. `release.yml` changes, version bumps and releases wait for the maintainer. |
| 6 | **Real-machine testing at the end** | Claude checks everything in CI with tests, screenshots and speed numbers. At the end, the maintainer (or someone they ask) tries the builds on real Windows, Linux and Mac machines; Claude fixes what they report. |

---

## 1a. Permissions granted with "go"

| # | Permission | Limits |
| --- | --- | --- |
| P1 | Create and push branches named `claude/port-*` | Never push to `main` directly, never force-push `main`, never touch other people's branches |
| P2 | Open PRs and **squash-merge Claude's own PRs** into `main` | Only under the merge rules in §1b |
| P3 | Add and change CI workflows: experiments, the screenshot check, and Linux and macOS jobs | Never `release.yml`; `build.yml` gains Linux and macOS artifacts only from Step 5 |
| P4 | Add dependencies | Linux/macOS-only crates under `[target.'cfg(not(windows))'.dependencies]`; experiments in their own crate under `tools/`, outside the workspace |
| P5 | Edit docs: `docs/port/`, `docs/TECHNICAL_DIRECTION.md`, `ARCHITECTURE.md`, `CLAUDE.md`, README, User Guide, CHANGELOG | Changelog bullets under `[Unreleased]` only |
| P6 | Run `perf.yml` and `build.yml` by hand on Claude's branches | |
| P7 | **Revert** Claude's own merged PR if `main` goes red or Windows changes | Reverts are PRs too, merged as soon as CI is green |
| P8 | Merge PR #223 (the Wine docs) | Already green |

**Never, even after "go":** publish a release, bump the version, tag, edit `release.yml`, add or read secrets, spend money, change repository settings, post on or close issues, comment on other people's PRs, or merge anything that isn't Claude's.

## 1b. Merge rules (what makes this safe while the maintainer sleeps)

1. **Prove the safety check works before trusting it.** The screenshot check (Step 0.3) lands first. Claude then pushes a throwaway commit that changes one pixel and confirms the check **fails**, then removes it. Until that's done, no app code merges.
2. **What may merge, and when:**

   | Kind of PR | Merges when |
   | --- | --- |
   | `tools/` experiments, docs, CI jobs that don't gate releases | CI green |
   | App refactors (Steps 1–2) | CI green, screenshot check identical, debug scroll check 0, `perf.yml` no slowdown, perf-guard finds nothing |
   | Linux/macOS code (Steps 3–6) | All of the above, plus the Windows exe's dependency tree unchanged (`cargo tree --target x86_64-pc-windows-msvc` compared with `main`) |

3. **App PRs that touch the same files go one at a time:** the next one starts from the merged `main`, so a problem is always traced to one PR. Independent parts (the library, the drawing backend, experiments, docs) may run beside them on their own branches, as the maintainer asked on 2026-12-28. Each passes every gate on a branch that contains the latest `main`.
4. **Watch `main` after each merge:** if CI on `main` goes red, revert first (P7), investigate second.
5. **The Windows exe stays the same size** (±1%) through Steps 1–2, and gets no new dependencies at any step.

---

## 2. The riskiest parts, ranked, and how the plan handles each first

The plan is ordered so the things most likely to sink the project are tested first and cheaply, before the big refactors.

| Rank | Risk | Why it's risky | Where the plan handles it | If it goes wrong |
| --- | --- | --- | --- | --- |
| 1 | **Text drawing too slow** on Linux/macOS | Text is most of LightLine's paint cost; 2–3 ms per keystroke is the selling point | **Step 0.1**: an experiment in the first days, before any refactor | Try caches and native text per OS; if still too slow, stop (§4.1) with nothing in Windows changed |
| 2 | **Keyboard input and the event loop** | `winit` owns the loop (inverted control); IME, dead keys, AltGr, `Option`/`Cmd`; macOS demands the main thread | **Step 0.2**: an experiment that types into a `winit` window with the real key rules, under CI on Linux and macOS | Fix the key model before Step 2.1 is designed around it; stop only if `winit` can't deliver the keys |
| 3 | **Nested dialog loops** | `dialog.rs` line 439 runs its own `GetMessageW` loop; `winit` and macOS forbid that | **Step 0.2** also shows a non-blocking dialog; **Step 2.3** reshapes the callers | Move dialog answers to events; no feature dropped |
| 4 | **A refactor changes Windows** | Steps 1–2 touch 85 of 103 UI files | **Step 0.3** screenshot check, `perf.yml` and the scroll check gate every merge; **Windows keeps GDI** (§1.3) | The PR isn't merged until the difference is gone |
| 5 | **`Canvas` copies GDI's "select, then draw" style** | 356 `SelectObject` calls; a GDI-shaped trait makes every new backend fake it | **Step 1**: one-call trait (`fill(rect, color)`, `text(pos, font, color, str)`); `GdiCanvas` caches GDI objects | Step 1 takes longer, which the estimate allows for |
| 6 | **Estimates too optimistic** | Input and text have many edge cases | Estimates already ×1.5–2 (3–6 weeks); `PROGRESS.md` tracks real time per step | The maintainer sees the overrun step by step, not at the end |
| 7 | **Cost of keeping three platforms** | More CI time, Linux-only bugs, packaging, signing renewals | **§7** lists the costs; the Wine docs measure demand meanwhile | A product decision for the maintainer; nothing ships until they release it |

---

## 3. How Claude keeps going across sessions

- **Progress file:** `docs/port/PROGRESS.md` on `main` lists every PR below with its status (todo, open, merged, blocked), the current step, the latest speed numbers and open problems. It's updated in each PR.
- **New session:** the maintainer says *"continue the Linux/Mac work"*. Claude reads `PROGRESS.md` and picks up the next item.
- **Progress reports:** a short update in chat after each step, with what merged and the numbers.
- **Windows is never broken:** every merged PR leaves `main` releasable for Windows.

---

## 4. When Claude stops and asks

Claude stops only for these, and says exactly what is needed:

1. **The speed bar fails** (§1.2) after a real attempt to fix it.
2. **A Windows change it can't explain:** a screenshot difference or slowdown that isn't intended and can't be removed.
3. **Something only the maintainer has:** an account, a secret, or a repository setting.
4. **A design choice with no safe default** that changes what users get, for example dropping a feature on one platform.
5. **CI or GitHub is down for a long time**, or a dependency has a security finding with no fix.

Everything else (failing tests, Clippy, review findings, flaky builds) Claude fixes and continues.

---

## 5. The build, in order

### Step 0: test the riskiest parts first (~3–5 days, 2–3 PRs)

- **0.1 Text drawing experiment.** A small benchmark binary under `tools/` draws the visible lines of a 3,000-line Rust file (colors, tabs, non-ASCII, a selection) with `tiny-skia` + `cosmic-text` (plus a glyph cache), and the same with GDI, on the same runner. It measures the cost of one typed character and of a scroll.
  - **Passes the bar in §1.2:** continue.
  - **Fails:** try the fixes in order: glyph and shaping caches, drawing only changed rows (as LightLine already does), and native text per OS (CoreText on macOS, FreeType through `cosmic-text`/`swash` on Linux). If none passes, **stop** (§4.1).
- **0.2 Input and event-loop experiment.** A small `winit` app under `tools/`, run in CI on Linux (Xvfb) and macOS:
  - types text through LightLine's real key rules, including AltGr and `Option` as text keys, dead keys, and `Cmd` shortcuts on macOS;
  - wakes the window from a worker thread (the `Waker` design);
  - runs a timer only while needed, then idles at 0 wakeups;
  - shows a dialog without a nested loop.

  Its findings shape the event types for Step 2.1 and the dialog design for Step 2.3. IME can't be fully driven in CI, so it's listed for the real-machine check.
- **0.3 Groundwork.**
  - Add `docs/port/PLAN.md` (this plan) and `PROGRESS.md`.
  - Mark the macOS section of `docs/TECHNICAL_DIRECTION.md` as in progress.
  - Add the **Windows screenshot check** to CI. It runs the PR's build and `main`'s build on the same runner, captures the editor, palette, sidebar, terminal panel and diff view, and fails on any pixel difference unless the PR says it changes the look.

### Step 1: a drawing interface (~4–6 days, 4 PRs)

The `Canvas` trait takes everything in one call, with no "selected pen" state: `fill(rect, color)`, `line(a, b, color, width)`, `text(pos, &Font, color, &str)`, `measure(&Font, &str)`, `prefix_widths`, `image`, `clip`, `blit_rows` (for `scroll_blit`). `GdiCanvas` implements it, caching GDI pens, brushes and fonts so no extra calls are added.

| PR | Scope |
| --- | --- |
| 1.1 | Trait + `GdiCanvas` over the backbuffer; `render/primitives.rs` |
| 1.2 | Code area: `code_pane.rs`, `editor.rs`, `scroll_blit.rs`, `minimap.rs`, `sticky.rs`, `inlay.rs` |
| 1.3 | The rest of `render/`: panels, completion, hover, welcome, git, debug, terminal, extensions, AI |
| 1.4 | Remaining drawing files: `icons.rs`, `image_view.rs`, `markdown_view.rs`, `menu_bar.rs`, `find_widget.rs` and the others |

**Done when:** no file outside `platform/windows/` touches `HDC`, `SelectObject` or `ExtTextOutW`, Windows screenshots are pixel-identical, the debug scroll check reports 0, and `perf.yml` shows no slowdown.

### Step 2: platform services (~5–8 days, 6 PRs)

| PR | Scope |
| --- | --- |
| 2.1 | **Input:** Win32 messages become LightLine's own key, text and mouse events; `input.rs` stops reading `GetKeyState`. Keeps the AltGr rule from #222 |
| 2.2 | **Redraw, timers, wakeups:** `invalidate(rect)`, `set_timer`, and a `Waker` for worker, LSP, terminal and watcher threads (replaces 442 `InvalidateRect`, 74 timer and 24 `PostMessageW` calls) |
| 2.3 | **Dialogs without nested loops:** `dialog.rs` runs its own message loop (line 439), which `winit` and macOS don't allow. Dialogs become non-blocking, with their answer delivered as an event; the callers are reshaped |
| 2.4 | **Window services:** cursor, DPI, title, size, opening URLs and files, clipboard, file dialogs, registry |
| 2.5 | **Library:** the 15 Windows-touching library files go behind small traits or `cfg`: clipboard, credentials (`keyring`), jobs (process groups on Unix), watcher (`notify` on Unix), terminal (`portable-pty` on Unix), paths |
| 2.6 | A `cargo check` CI job for Linux and macOS against a stub platform |

**Done when:** nothing outside `platform/windows/` calls Win32, Windows screenshots are identical, `perf.yml` shows no slowdown, and the Linux/macOS check builds.

### Step 3: the Linux and macOS backend (about 20 PRs)

The parts below are the outline. [STEP3.md](STEP3.md) is the detailed plan, corrected after three reviews; where they differ, STEP3.md counts.

| PR | Scope |
| --- | --- |
| 3.1 | `SkiaCanvas`: `tiny-skia` + `cosmic-text` (or the text option Step 0 picked) + `softbuffer` |
| 3.2 | `WinitPlatform`: `winit` window and event loop, `rfd` file dialogs, `arboard` clipboard, AccessKit's winit adapter for screen readers |
| 3.3 | The app starts and runs on Linux under Xvfb in CI: open a folder, type, scroll, palette, screenshots |
| 3.4 | `perf.yml` measures Linux and macOS against Windows on the bar in §1.2 |

### Step 4: terminal, processes, paths and tools (~3–5 days, 3 PRs)

| PR | Scope |
| --- | --- |
| 4.1 | Terminal on `portable-pty` with `$SHELL` (bash or zsh); profile list for Unix |
| 4.2 | Child processes in process groups that die with LightLine; `/` paths and `file://` URIs; config in `~/.config/LightLine` and `~/Library/Application Support/LightLine` |
| 4.3 | Runners, debuggers and tool downloads for Unix (`python3`, `node`, `go`, `lldb-dap`/`gdb`; Linux and macOS builds of debugpy, codelldb and Pyright, each pinned with SHA-256) |

**Done when:** unit tests and the `tests/*_live.rs` live tests pass on `ubuntu-latest` and `macos-latest`.

### Step 5: Linux (~3–5 days, 3 PRs)

| PR | Scope |
| --- | --- |
| 5.1 | Linux job in CI (build, test, Clippy, screenshots) |
| 5.2 | X11 and Wayland: fontconfig fonts, clipboard, IME (Chinese, Japanese, Korean input), HiDPI |
| 5.3 | `build.yml` produces `lightline-linux-x64.tar.gz` and an AppImage as CI artifacts; no release changes (§1.5) |

### Step 6: macOS (~4–6 days, 4 PRs)

| PR | Scope |
| --- | --- |
| 6.1 | macOS job in CI (build, test, Clippy, screenshots) |
| 6.2 | `Cmd` for `Ctrl` in shortcuts and the menu bar list, `Option` as a text key like AltGr, the native menu bar, Retina scaling |
| 6.3 | A `.app` bundle in a `.dmg` (Apple Silicon and Intel) as CI artifacts |
| 6.4 | Signing and notarization steps, off until `MACOS_SIGNING_ENABLED` is set (§1.4) |

### Step 7: wrap-up (~1–2 days, 1–2 PRs)

- **Docs:** README, User Guide (install, shortcuts per OS, paths), `ARCHITECTURE.md` diagram, `CLAUDE.md` (platform layer rules, how to build on Linux/macOS), and CHANGELOG entries.
- **Handover:** a test checklist for the real-machine check (§1.6), the final speed table for all three systems, and the list of known gaps.

---

## 6. Done means

- `main` builds and passes tests, Clippy and the screenshot check on Windows x64, Windows ARM64, Linux and macOS.
- Windows looks the same and is as fast as before (pixel-identical screenshots and `perf.yml`).
- Linux and macOS meet the speed bar, and can open a folder, edit, save, search, run the terminal, use language servers and Git, and run and debug code, all checked in CI.
- Downloadable Linux and macOS builds exist as CI artifacts.
- Docs and `PROGRESS.md` are complete.
- **Left for the maintainer:** trying the builds on real machines, Apple signing, and deciding when to release.

## 7. The cost of keeping it running

These continue after the build is done, and they're the maintainer's decision. Building the versions doesn't commit anyone to releasing them.

| Cost | Size |
| --- | --- |
| CI per PR | Adds a Linux and a macOS job beside the two Windows ones. They run in parallel, so wall time barely grows, but runner minutes about double; macOS minutes count extra on private repositories |
| Bug reports | New Linux- and macOS-only issues (fonts, Wayland, keyboard layouts, packaging) |
| Each release | Two more sets of assets to build and check; the release workflow grows |
| macOS signing | $99 a year, plus renewing certificates |
| Two drawing backends | GDI for Windows, the portable one for Linux and macOS. They share the `Canvas` interface, so a new feature is drawn once; only backend bugs are separate |

**Demand meanwhile:** the Wine docs (PR #223) let Linux users try LightLine now. Their issues and requests are a cheap signal of how much a native version is wanted before anything is released.

---

## 8. Other risks

| Risk | How the plan handles it |
| --- | --- |
| Text drawing too slow on Linux/macOS | Tested first in Step 0, before any big change |
| A refactor changes Windows | Pixel-diff screenshot check and `perf.yml` gate every merge |
| Fonts look different from Windows | Expected; native font rendering per OS, judged in the final real-machine test |
| Wayland and IME edge cases | `winit`/`arboard` cover most; listed for the real-machine check |
| Bigger exe from new crates | Only Linux/macOS builds pull them in; the Windows exe gets no new dependencies |
| More CI time per PR | Linux and macOS jobs run in parallel with the Windows ones |
| Long project, many sessions | `PROGRESS.md` on `main`; each PR leaves Windows releasable |
