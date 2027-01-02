# LightLine session notes

Updated 2027-01-02 (Asia/Karachi). Keep this file short. Finished work goes in `.claude/session-history.md` (date order, newest last); look there for how something was built, measured or tested.

## Now (start here)

**The website's film, the comparison with other editors and the README's pictures are done and live (2027-01-02, #301-#308).** How each was made: `session-history.md`, "Website film and editor comparison". The cloud session that made them is deleted (the maintainer said so beforehand); everything needed to go on is in the repo: `design/film/`, `tools/compare_editors.py`, `tools/compare_editors_linux.py`, `docs/EDITOR_COMPARISON.md`.

**Next, in this order (nothing here is started):**
1. **Sharing LightLine.** The maintainer posts it; Claude never does. The drafts are in `posts.md` in their `lightline-film-source.zip`.
2. **Look at the live page on a real phone, in Safari and in Firefox.** Only Chromium was tried.
3. **Zed and RSCode, fairly:** they draw with a graphics card, so they need a Windows PC that has one. Add them to `tools/compare_editors.py` and run it on the maintainer's PC (about 40 min; it takes over the screen). Ask first. The Linux numbers in `docs/EDITOR_COMPARISON.md` aren't fair to them and stay off the website.
4. **A feature table beside other editors**, if the maintainer still wants it: language servers, debugging, Git, terminal, extensions, AI, systems, price, open source. Show where others win.
5. **The next release.** `[Unreleased]` has the Linux security fix (`zbus`, #298).

**Website SEO (2027-01-02):** #302 is live: title, description, intro and JSON-LD. Next, the maintainer adds the site to Google Search Console (HTML tag method) and the tag goes into `site/index.html`.

**How the maintainer likes to work on this:** simple words, a mockup before anything visual is built, and nothing live before they say so. They said no to taking the floor's reflection out of the film.

**[v0.23.0](https://github.com/mehmoodulhaq570/LightLine/releases/tag/v0.23.0) is published (2026-12-30), the first full release with Linux and macOS.** The maintainer chose to release without the remaining hand tests. Issue #35 is answered and closed. winget is sent separately (below).

**The [website](https://mehmoodulhaq570.github.io/LightLine/) is live (2026-12-31, #294).** How it is published: `CLAUDE.md`, "Docs, changelog and releases". **Redesigned (2027-01-01, #297, live) in the style of ytdn.netlify.app, which the maintainer asked for: cream or dark theme, serif second line in headings, tabbed downloads.** Its pictures in `site/shots/` are cropped from the `screenshots` artifact of `screenshot-check.yml` (status bar cut off).

**Waiting for the maintainer:**
- The hand tests that need a person: all of Windows (6) and macOS (8), and on Linux the look on a real GNOME or KDE, snapping and input methods. `docs/port/HANDOVER.md` has the ticks. A problem on Windows matters most: Scoop and Check for Updates offer v0.23.0 to everyone.
- What CI can't try: AltGr keyboards, and saving an AI key in the macOS Keychain. On Linux CI now does it with a real GNOME keyring (`portable.yml`).
- `Esc` in `vim` on Windows: older versions of Windows 10 may not pass on that a program fills the screen; `Shift+Esc` is documented for them. Not tried.
- Deleting the old `claude/port-*` and `claude/fix-*` branches on GitHub (HANDOVER.md says which); the proxy refuses it to Claude (HTTP 403).

If a problem is reported: fix it with a changelog bullet under `[Unreleased]`, and ask whether they want a v0.23.1.

Read these instead of old notes:
- `docs/port/HANDOVER.md`: hand tests per system, Apple signing, what is worth doing next.
- `docs/port/PROGRESS.md`, `STEP3.md`, `STEP6.md`: how the port was built, with the numbers.
- `docs/LINUX_MACOS.md`: the page for users.
- `CLAUDE.md`, "The platform layer": the rules for new code.

**Decided:**
- The macOS identifier is `io.github.mehmoodulhaq570.lightline` (2026-12-29). It can't change after the first release with macOS.
- macOS starts in about 0.2 s on GitHub's Mac, over the bar of 1.5 times Windows. An empty AppKit app needs as long, so the maintainer accepted it.
- The server list fetched from GitHub (`registry/servers.toml`) can't change how LightLine starts a server it knows: that comes from the built-in copy and needs a release.
- Screen readers on Linux and macOS wait for #173, whose tree has only the window so far.

**Known, not fixed** (more under "Worth doing next" in HANDOVER.md):
- Opening a Python file runs the project's own `.venv` through Pyright, without a question. The folder that is opened counts as trusted; a question for each new folder is the maintainer's decision.
- A setting changed in LightLine overwrites what another program changed in `settings.json` since it was read.
- Undoing or replacing several lines in a file with mixed line endings gives them all the usual one.
- The `tools` job in `portable.yml` can hit GitHub's limit of 60 anonymous lookups an hour ("extension lookups ... used up"). Run it again.

## Working on it in the cloud

**What a PR needs before Claude merges it** (PLAN §1b): CI green, 39 identical views with no more stale pixels than the base, no slowdown in `perf.yml`, the exe's size within ±1%, and a clean review (perf-guard too, for painting or input).

**CI:**
- Since #305, a change to only root `.md` files, `docs/`, `design/` or `site/` runs just `rustsec` and GitGuardian. `.claude/` isn't on that list, so these notes still start every check; none of them is required for merging.
- No check is required on `main`: GitHub lets a PR be merged while they run.
- A PR that conflicts with `main` starts no checks: only GitGuardian shows up.
- macOS runners are scarce. A job that waits about 15 minutes is cancelled ("completed cancelled", no steps). Queue few at a time and re-run them until they get a Mac. Good enough when the same library code passed on a Mac elsewhere; a failed job never is.
- Only a workflow on `main` can be dispatched, but one with a `push` trigger for your branch runs from there: that is how `compare-editors.yml` was tried.
- Artifacts can't be downloaded here. The app checks print their pictures into the log as `PNG <name> <base64>` lines.
- `perf.yml` runs five rounds, so single runs differ by up to 10%. Compare the rounds in pairs, or the two builds in turn on one runner.
- Try a change to `packages.yml` as a release runs it: `build.yml` with `test=true`. Without it the tests are left out.
- Only workflows that `main` knows can be dispatched. To measure something once, replace `perf.yml` on a throwaway branch.

**Tools:** `tools/linux_check.py` and `mac_check.py` drive LightLine, `linux_perf.py` and `mac_perf.py` measure it, `check_pins.py` compares pinned downloads with GitHub's digests.

**Local checks:** the Bash hook blocks any command whose text has a cargo build, test or clippy command in it, even inside a heredoc: write such files with Write or Edit. Clippy and the tests run only in CI. Give each worktree its own `CARGO_TARGET_DIR`.
- Windows: `CARGO_INCREMENTAL=0 cargo check --locked --target x86_64-pc-windows-gnu --all-targets` (needs `gcc-mingw-w64-x86-64` and the rustup target).
- Linux: the same without `--target`.
- macOS: `--target aarch64-apple-darwin --lib --bins --tests`, with a stand-in C compiler that only makes empty objects. Name it in `CC_aarch64_apple_darwin` (and `AR_...`), not as `cc` on PATH, which this computer's own build scripts use too.
- `cargo fmt --check`.

**Merging:** `gh api -X PUT repos/{owner}/{repo}/pulls/N/merge -f merge_method=squash -f sha=<head>`. After a squash, a branch that was stacked on it conflicts with `main` although it has everything: prove that `git diff <squashed head> origin/main` is empty, then `git merge -s ours origin/main`.

## Where things stand

- **v0.22.0 released 2026-12-27** (Latest); v0.23.0-rc.1 is a pre-release.
- Release notes format (#181, merged 2026-12-15): CHANGELOG sections open with `### Highlights` (3–4 bullets) and end with a `**Downloads:**` line; release.yml no longer uses `--generate-notes` (its @mentions put the maintainer in Contributors), it appends only the Full Changelog link. The live v0.18.0 release body was rewritten the same way. 2026-12-16: outside contributors get a `**Thanks** to @login …` line before Downloads (v0.18.0 now thanks @Adam-dods, #169).
- CI now has a `rustsec` job (`security-audit.yml`, cargo-audit 0.23.0) on every push and PR. A new RustSec advisory turns it red: `cargo update -p <crate>` and re-check.
- **winget: PR microsoft/winget-pkgs#507383 merged 2027-01-01** (`LightLine.LightLine` 0.18.0). 0.23.0 is sent as #524332 (2027-01-01). `WINGET_TOKEN` (expires 2027-12-31) and `WINGET_ENABLED=true` are set.
- **Chocolatey: `lightline` 0.23.0 uploaded for review 2027-01-02** (package in `installer/chocolatey`, tried by `chocolatey.yml`, #300). Answers come by email. Once it is approved, add `choco install lightline` to the README and website. Later versions are sent by hand: `make_package.py X.Y.Z`, `choco pack`, `choco push --source https://push.chocolatey.org/`. The key is in `%USERPROFILE%\.lightline-secrets`, not in the repo. VirusTotal: 4 of 70 engines flag `lightline-setup.exe` (Skyhigh, DeepInstinct, Arctic Wolf, SecureAge), probably false positives; Chocolatey treats it as a note. Reports are drafted for the maintainer to send.
- LocalManifestFiles is enabled in winget on this PC (maintainer did it); turning it off needs an admin terminal: `winget settings --disable LocalManifestFiles`.

## Next, from before the port (not checked since 2026-12-16)

Work on v0.23.0 comes first.

1. winget: `winget install LightLine.LightLine` works (0.18.0, 2027-01-01) and is in the README and on the website. Once #524332 (0.23.0) is published, remove the "0.18.0 for now" notes from `README.md`, `site/index.html` and `CHANGELOG.md`.
2. winget: on the next release, check that the winget job in release.yml (komac) really opens its PR; it has never run. Renew `WINGET_TOKEN` before 2027-12-31.
3. Loose ends from v0.15.0: a real Ctrl+V of a screenshot in the question box; pictures against the real Anthropic API and Claude Code.
4. Not tested: the ARM64 setup (no ARM PC). Unchecked: Claude Code's dollar cost with a real API key.

## Not approved yet

- Hover preview of a picture chip (in the design page, not built).

## Backlog (no code yet)

- LSP semantic tokens (measure their paint cost first).
- Accessibility (UIA), issue #173: the window is there; next is the editor's text and caret, which needs a go-ahead.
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
