# LightLine on Linux and macOS

LightLine also runs natively on Linux and macOS. **These versions are a preview:** releases have them from v0.23.0 on, but they have been tested by scripts on virtual machines more than by people, and the macOS app isn't signed by Apple yet. If something doesn't work, please [open an issue](https://github.com/mehmoodulhaq570/LightLine/issues/new).

The editor is the same on all three systems, so the [User Guide](USER_GUIDE.md) applies. This page says what is different.

- [Getting it](#getting-it)
- [Shortcuts on macOS](#shortcuts-on-macos)
- [What is different](#what-is-different)
- [Known gaps](#known-gaps)

## Getting it

Download one of these from the [releases](https://github.com/mehmoodulhaq570/LightLine/releases), v0.23.0 or later (its pre-releases have them too):

| Package | For |
| --- | --- |
| `lightline-linux-x64.AppImage` | Linux on x64. One file: make it executable (`chmod +x`) and start it |
| `lightline-linux-x64.tar.gz` | Linux on x64. The program, a menu entry and an icon; `README.txt` says where they go |
| `lightline-macos-arm64.dmg` | Macs with Apple Silicon. Open it and drag LightLine to Applications |
| `lightline-macos-x64.dmg` | Macs with an Intel processor |

**Linux** needs X11 or Wayland and glibc 2.35 or later (Ubuntu 22.04, Debian 12, Fedora 36). The file dialogs come from `xdg-desktop-portal`, which GNOME, KDE and others install.

**macOS** 11 or later. The app isn't signed by Apple, so macOS refuses to open it the first time. Go to **System Settings → Privacy & Security**, find LightLine near the bottom, and choose **Open Anyway**. Only do that for a file you got from this project's releases.

To check a download first, compare it with the release's `SHA256SUMS.txt`: `sha256sum <file>` on Linux, `shasum -a 256 <file>` on macOS.

**To update,** choose **Help → Check for Updates...**, which says which file to get, or download the new one as before. Settings and history stay.

### Build it yourself

You need [Rust](https://rustup.rs) and a C compiler (`gcc` or `clang` on Linux; on macOS run `xcode-select --install`).

```bash
git clone https://github.com/mehmoodulhaq570/LightLine.git
cd LightLine
cargo build --release
./target/release/lightline
```

## Shortcuts on macOS

On **Linux** every shortcut is the one in the User Guide.

On **macOS**, Command is what `Ctrl` is elsewhere: `Ctrl+P` is ⌘P. LightLine's menus, palette and tooltips show the Mac's keys. These are the exceptions:

| On Windows and Linux | On macOS | |
| --- | --- | --- |
| `Alt` with a letter or sign, such as `Alt+Z` | ⌃⌥ and that key | Option types characters (`@`, `{`, `ż`) |
| `Ctrl+Left`, `Ctrl+Right` | ⌥← and ⌥→ | By words |
| `Home`, `End` | ⌘← and ⌘→ | Ends of the line |
| `Ctrl+Home`, `Ctrl+End` | ⌘↑ and ⌘↓ | Ends of the file |
| `Ctrl+Backspace` | ⌥⌫ | ⌘⌫ deletes to the start of the line |
| `Ctrl+H` | ⌥⌘F | Replace; ⌘H hides LightLine |
| `` Ctrl+` `` | ``⌃` `` | The terminal; ``⌘` `` is the system's |
| `Ctrl+Tab`, `Ctrl+Space` | ⌃⇥ and ⌃Space | As elsewhere |

- **In the terminal,** Control goes to the shell (⌃C stops a program), and ⌘C and ⌘V copy and paste.
- **F11** (Step Into) and **⌃Space** (completions) may be taken by macOS itself. Turn them off in **System Settings → Keyboard → Keyboard Shortcuts**, or bind other keys.
- **In `keybindings.json`** write `cmd` and `option`; `option` with a letter or sign means ⌃⌥ and that key. The Control key alone can't be bound, nor can ⌘Q, ⌘H, ⌘M, ⌘, and ``⌘` ``.

## What is different

| | Linux | macOS |
| --- | --- | --- |
| Settings, history and chats | `~/.config/lightline`, or `$XDG_CONFIG_HOME/lightline` | `~/Library/Application Support/LightLine` |
| AI keys | The desktop's keyring (Secret Service) | The Keychain |
| Terminal | Your own shell first, then bash, zsh, fish and sh, and PowerShell if it's installed | The same |
| Tools (compilers, language servers, `git`) | Found on your shell's PATH, also when LightLine is started from the desktop | The same, with Homebrew |
| Debugging Rust | `lldb-dap`, or gdb 14 or later; otherwise LightLine offers to download CodeLLDB | `lldb-dap`, or CodeLLDB |
| Capitals in file names | `Main.rs` and `main.rs` are two files | One file, as on Windows |
| Window buttons and menus | LightLine's own, as on Windows | The system's three buttons, and a small menu bar beside LightLine's menus |

- **Programs from other people's folders:** what lies above the folder you opened (a `.venv`, `node_modules`, `package.json` or `Cargo.toml`) counts only if it belongs to you or the system. The folder you open itself is trusted, as on Windows: its language server may run the project's `.venv` or its build scripts, so open only projects you trust.
- **What LightLine starts ends with it,** also when it crashes.

## Known gaps

- **Screen readers** get nothing yet. (On Windows they get the window, but not its text.)
- **Voice typing** in the AI Assistant is Windows only.
- **Linux:**
  - Copying and pasting on GNOME's Wayland desktop goes through XWayland, which has to be there.
  - Touch screens don't scroll or click.
  - When an X11 server ends under a running LightLine, up to five seconds of typing can be lost.
- **macOS:**
  - The emoji picker and dictation don't type into LightLine.
  - ⌘G is Go to Line, not the next match.

Found something else? [Open an issue](https://github.com/mehmoodulhaq570/LightLine/issues/new) and say which system and desktop you use.
