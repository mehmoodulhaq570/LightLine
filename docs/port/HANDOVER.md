# Handover: what is left for the maintainer

The Linux and macOS versions are built and checked by CI ([PROGRESS.md](PROGRESS.md)). Three things need a person: trying them on real machines, an Apple account, and the decision to release.

## Try it by hand

CI types, clicks and looks at pictures on virtual screens. It can't judge the look, and it has no real desktop, keyboard or graphics card. Get the packages from the pre-release, or for a branch from the **Build exe** workflow (its run's **Artifacts**, kept for seven days).

### Windows

The port moved every Windows call behind one layer. Screenshots, tests and the speed check say nothing changed, but these aren't covered by them:

- [ ] `Ctrl+O`, `Ctrl+Shift+O` and Save As: the dialog opens, Cancel does nothing, and picking works
- [ ] Close the window with two unsaved new files: it asks for each, and Cancel keeps LightLine open
- [ ] Right-click in the Explorer: every item works, and `Esc` closes the menu
- [ ] Move LightLine between two monitors with different scales
- [ ] Shut Windows down with unsaved work: it's offered back at the next start
- [ ] The Debug panel's **Install** link, with a Python that has no debugpy

### Linux

On GNOME (Wayland) and one of KDE, or a desktop with X11:

- [ ] The AppImage starts with a double click, and the `.tar.gz` shows up in the applications menu with its icon (by script: both start, and the menu entry is valid)
- [ ] Text looks right beside other programs, at the desktop's own scale
- [ ] Moving, resizing at the edges, maximizing, snapping to a side (by script on X11: all but snapping)
- [x] Open, Save As and Open Folder open in front of LightLine (by script, GTK dialogs on X11)
- [ ] Copy and paste to and from a browser, and a screenshot into the AI Assistant
- [ ] A Chinese, Japanese or Korean input method: the text shows at the caret, and its list opens beside it
- [ ] Started from the applications menu: a language server and Run find tools that only your shell knows (`nvm`, `pyenv`, `~/.cargo/bin`)
- [ ] The terminal with your own shell and prompt; `vim` or `htop` in it (by script: bash and `vim`)
- [ ] Debug a Rust and a Python program

### macOS

- [ ] The `.dmg` opens, and LightLine starts after **Open Anyway**
- [ ] The three window buttons sit well in the title bar; dragging it moves the window, and a double click zooms
- [ ] Sharp on a Retina screen, and when moved to another one
- [ ] ⌘ shortcuts, ⌥ for `@` and accents (⌥E, then E), holding a key repeats it
- [ ] ⌃C in the terminal, ⌘C and ⌘V there and in a file dialog
- [ ] A file opened with LightLine from Finder, while it runs and while it doesn't
- [ ] ⌘Q and a logout with unsaved work
- [ ] Scrolling a long file in a full-screen window on a large screen: is it smooth?

## Before a macOS release

- **The identifier** is `io.github.mehmoodulhaq570.lightline` (`installer/macos/Info.plist`). Settings, the Keychain and permissions hang on it, so it can't change afterwards.
- **Signing** needs an Apple Developer account ($99 a year). The job `macos-signed` in `build.yml` does it for `main` only, once the repository variable `MACOS_SIGNING_ENABLED` is `true`. The comment above it lists the secrets, which belong in a GitHub environment named `macos-signing` that asks you before it runs.
- Without signing, everybody has to go through **Open Anyway**.

## To release them

Done for v0.23.0: a plain build works on Linux and macOS, `release.yml` builds, tests, starts and attaches the four packages (through `packages.yml`), Check for Updates names the right file, and the README and changelog say so.

Left:

v0.23.0 was released on 2026-12-30, and issue #35 is closed.

1. The hand tests above that have no tick, with v0.23.0.
2. Once macOS signing is set up: let `release.yml` take the files of `macos-signed` instead of the unsigned ones.

## Worth doing next

- **Ask before trusting a folder.** Opening a Python file runs the project's own `.venv` through Pyright, and a Rust one its build scripts, as on Windows. A question for each new folder, as VS Code has, would make opening a stranger's project safe.
- **One kind of request for the editor.** Completions, renames and code actions each check by hand whether file, version and pane are still the same. One type that carries them, and a pretend language server to test late answers with, would keep the mistakes fixed in v0.23.0 from coming back.
- **Mixed line endings.** Undoing or replacing several lines in a file with both kinds of endings gives them all the usual one.
- **Settings changed twice.** Changing a setting in LightLine overwrites what another program or a second window changed in `settings.json` since it was read.
- **X11 with 30-bit color:** the window stays empty.
- **Screen readers.** AccessKit works on all three systems, but on Windows LightLine shows only its window so far (#173). The editor's text should come first, then all three at once.
- **Text without composition on macOS** (emoji picker, dictation): winit drops it. Either a fix there, or replacing `insertText:` in its view.
- **Pyright** installs through npm without pinned hashes, on every system. The other npm servers have lockfiles (`registry/npm`).
- **Linux on ARM64** builds nowhere yet; the code has no reason not to.

## Cleaning up

These branches were for measuring or are merged, and can be deleted on GitHub (Claude's access doesn't allow it): every `claude/port-*` and `claude/fix-*` whose pull request is merged or closed, `claude/port-perf-*`, `claude/port-present-spike`, `claude/port-profile`, `claude/port-session-notes` and `claude/port-proof-*`.
