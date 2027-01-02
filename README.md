<div align="center">

<img src="LightLine-icon.png" alt="LightLine icon" width="96" height="96">

# LightLine

**A fast, lightweight code editor for Windows, written in Rust. Linux and macOS in preview.**

[Website](https://mehmoodulhaq570.github.io/LightLine/)

[![Rust](https://github.com/mehmoodulhaq570/LightLine/actions/workflows/rust.yml/badge.svg)](https://github.com/mehmoodulhaq570/LightLine/actions/workflows/rust.yml)
[![Release](https://img.shields.io/github/v/release/mehmoodulhaq570/LightLine?color=blue)](https://github.com/mehmoodulhaq570/LightLine/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2B%20%7C%20Linux%20%7C%20macOS-0078D6)](#get-started)
[![Language](https://img.shields.io/badge/language-Rust-DEA584?logo=rust&logoColor=white)](Cargo.toml)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)

<br>

<a href="https://mehmoodulhaq570.github.io/LightLine/"><img src="design/screens/readme.webp" alt="The LightLine window with a Rust file open, framed by a line of light, beside the LightLine bolt and name" width="820"></a>

</div>

---

LightLine is a code editor that feels like VS Code but starts fast and stays light. On Windows it's a single portable `.exe`, with an optional installer: no Electron, no admin rights. Linux and macOS have native versions of the same editor, in preview. LightLine draws its own window instead of running in a browser engine, so it uses little memory and keeps typing and scrolling smooth. In our tests on Windows it starts in about a tenth of a second and a keystroke reaches the screen in about 3 ms. Idling in the background it runs no timers and does no work of its own: it wakes only when the system or another program asks it something. New features are measured so they don't slow it down: v0.23.0 is as fast as v0.22.0 ([numbers](CHANGELOG.md#v0230---2026-12-30)).

Opening the same Rust file on GitHub's Windows machines (medians of 20 starts):

| | LightLine | Notepad++ | Sublime Text | VS Code |
| --- | --- | --- | --- | --- |
| File on screen | **0.16 s** | 0.41 s | 0.46 s | 2.56 s |
| Memory | **8 MB** | 16 MB | 38 MB | 897 MB |
| Download (zip) | 8 MB | 8 MB | 27 MB | 348 MB |

Those machines have no graphics card, which VS Code normally uses, and VS Code does more than the others. [All the results, and how we measured](docs/EDITOR_COMPARISON.md).

## Features

- **Menu bar**: File, Edit, Selection, View, Go, Run, Terminal and Help menus in the title bar, as in VS Code, with each item's shortcut beside it. `Alt` and a letter opens a menu from the keyboard; in a narrow window they fold into one button.
- **Custom shortcuts**: `keybindings.json` binds keys (including two-step ones like `Ctrl+K Ctrl+S`) to any command or menu item, or turns a key off; saving it applies it at once.
- **Compact, sharp interface**: VS Code's proportions, icons drawn sharp at any display scale, and panels that ease open (switch it off in Settings, or with Windows' Show animations). Smooth scrolling if you want it.
- **Smart editing**: syntax colors, colored bracket pairs, highlighted TODOs, code folding, an optional minimap, find and replace in a file or across the project (with regular expressions, match case and whole word), go to line, multiple cursors, column selection, color swatches beside color codes, word wrap or horizontal scrolling for long lines, a split editor, tabs you can drag into order, and your project's `.editorconfig`.
- **Unsaved-work recovery**: periodic local checkpoints for modified files and untitled text, with a Restore/Discard choice after restarting. If LightLine ever crashes, it saves your unsaved work first.
- **Local History**: every save keeps a copy of the file, so you can compare an earlier version with the file now and restore it, even if you never committed it. Cursor movement and deletion preserve combined characters and joined emoji.
- **Stays in step with your files**: files changed by another program reload by themselves; if you have unsaved edits, saving asks whether to keep your version or reload. Auto save, after a pause or when you switch away, is one setting away.
- **Language support**: errors as you type, written after their line and listed in a Problems panel, completions with fill-in arguments that also add the import they need, parameter hints, inline type hints, highlighted uses of the name at the caret, go to definition and to symbols in the file or the whole project, call hierarchy, rename across files, formatting (on save if you like), quick fixes, organize imports, and hover docs for Rust, Python, C/C++, JavaScript/TypeScript and Go, through their language servers.
- **Run and debug**: run Python, C/C++, JavaScript, TypeScript, Go or Rust with one key or the **Run** link beside `main`, run a single test from the **Run test** link beside it, and debug Rust and Python with breakpoints, stepping, variables and a Debug Console to evaluate expressions. The Run and Debug panel keeps the controls in one bar, shows variables in the editor's colours, and opens a call-stack frame or a breakpoint's line with a click; the status bar turns amber while you debug.
- **Saved Run configurations**: choose an entry file or command, arguments, environment variables and working directory in a panel that follows LightLine's theme. Each workspace remembers its configurations and selected default.
- **Git built in**: see changed lines in the margin and who last changed the current line, then stage a file or a single changed block, commit, push, pull, stash and review diffs without leaving the editor. Source Control lists each file by name with a one-letter status, offers whatever comes next in one button (**Commit**, **Push 2 commits**, **Pull 3 commits**), shows recent history one line per commit, and keeps up when you push or pull in the terminal. Merge conflicts get **Accept Current / Incoming / Both** links on each conflict.
- **Terminal**: PowerShell, Command Prompt, Git Bash or WSL on Windows, and your own shell (bash, zsh, fish) on Linux and macOS, as in VS Code: one Terminal tab with a list of your shells at its side, a profile menu, and a maximize button. oh-my-posh and Starship prompts draw properly, with their arrows and, from a Nerd Font, their icons.
- **Markdown preview**: see your README rendered beside the file as you type. In the editor, fenced code (` ```rust `, ` ```python `...) is colored as its language.
- **AI Assistant (optional)**: ask about your code using a model on your own PC through [Ollama](https://ollama.com), bring your own API key for Claude, OpenAI, OpenRouter, Groq or another OpenAI-compatible service, or use Claude Code installed on your PC with your Claude sign-in. **AI: Choose Provider** sets it up in one card: pick the service, paste the key, and it checks the connection and lists the models. Under the question box, **+** attaches files, problems or your uncommitted changes, a chip sets whether the model may read the project, `/` lists commands and the microphone starts voice typing. Type `@` to attach project files to a question, or let the model search and read the open folder (it asks first and lists every step) and propose changes you review in the diff view and apply, unsaved, with one Ctrl+Z to undo. Off until you turn it on.
- **Extensions, themes and icons**: see installed and recommended extensions together, filter to themes, snippets, languages or checkers, search LightLine's own list of tested extensions and the whole Zed registry, install, update or uninstall in one click, and see the formatter, file icon theme and color theme in use. Color themes can be changed from there, including LightLine's own **Daylight** (light) and **Contrast** (high contrast) themes. Language extensions add more languages, built with the C compiler on your PC: their colors (including code inside other code, such as JavaScript in an HTML `<script>`), comments (`Ctrl+/`), brackets and indentation, a place in the language picker, and their language server: from your PATH, or for TOML, Lua, XML, Zig, LaTeX, HTML, Dockerfile, PHP, SCSS, Svelte and Prisma, downloaded at a tested version when you agree. Snippet packs (python-snippets, react-snippets, LightLine's own C and C++ snippets and about 50 more) add their snippets to `Ctrl+Space`, and spell checkers such as typos, codebook and harper check your files beside the language server when their command is on your PATH.
- **Picks up where you left off**: your folder, tabs and cursor positions come back when you reopen it.

## Get started

On Windows 10 or 11, get it from the [latest release](https://github.com/mehmoodulhaq570/LightLine/releases/latest) in one of these ways:

- **Installer**: download **`lightline-setup.exe`** and run it. It installs LightLine for your account (no admin rights), adds it to the Start menu and Settings → Apps, and can add **Open with LightLine** to Explorer's right-click menu and `lightline` to your PATH. ([More](docs/USER_GUIDE.md#installing-and-uninstalling))
- **Portable**: download **`lightline.exe`** and double-click it. There's nothing to install; keep it in any folder or on a USB stick.

On a Windows on ARM PC, such as a Snapdragon laptop, use **`lightline-setup-arm64.exe`** or **`lightline-arm64.exe`** instead. Both ways share the same settings.

**Or install it with winget**, which comes with Windows 10 and 11:

```powershell
winget install LightLine.LightLine
```

winget has version 0.18.0 for now; 0.23.0 is waiting for Microsoft's review. For the newest version, use the downloads above or Scoop.

**Or install it with [Scoop](https://scoop.sh)**, which also keeps it up to date:

```powershell
scoop bucket add lightline https://github.com/mehmoodulhaq570/LightLine
scoop install lightline
```

Update with `scoop update lightline`. Scoop adds LightLine to the Start menu and lets you run `lightline` from any terminal.

LightLine isn't code-signed yet, so Windows may show **"Windows protected your PC"** the first time. Click **More info**, then **Run anyway**.

**On Linux and macOS**, LightLine runs natively as a preview. The [latest release](https://github.com/mehmoodulhaq570/LightLine/releases/latest) has these files:

- **Linux** (x64): **`lightline-linux-x64.AppImage`** is one file; make it executable and start it. `lightline-linux-x64.tar.gz` has the program with a menu entry.
- **macOS** 11 or later: **`lightline-macos-arm64.dmg`** for Apple Silicon, **`lightline-macos-x64.dmg`** for Intel. The app isn't signed by Apple yet, so the first start needs **System Settings → Privacy & Security → Open Anyway**.

[LightLine on Linux and macOS](docs/LINUX_MACOS.md) has the shortcuts, the differences and the known gaps.

**On every system**, compare your download with the release's `SHA256SUMS.txt` before you first start it, to check that it's genuine (how to: [Windows](docs/USER_GUIDE.md#verifying-a-download), [Linux and macOS](docs/LINUX_MACOS.md#getting-it)). **Help → Check for Updates** tells you when there's a newer version; a copy installed with the Windows installer can download and install it from there.

**Build it yourself** with [Rust](https://rustup.rs) and a C compiler (the Visual Studio C++ Build Tools on Windows, `gcc` or `clang` on Linux, the Xcode command line tools on macOS):

```bash
git clone https://github.com/mehmoodulhaq570/LightLine.git
cd LightLine
cargo run --release
```

## Essential shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+P` | Open a file by name; type `>` for all commands |
| `Ctrl+Shift+O` | Open a folder |
| `Ctrl+F` / `Ctrl+H` | Find / replace |
| `Ctrl+Shift+F` | Search, and replace, in all files |
| `Ctrl+G` | Go to a line |
| `Ctrl+Shift+R` | Run the selected configuration, or detect the current file automatically |
| `F5` | Start debugging |
| `` Ctrl+` `` | Show or hide the terminal |
| `Ctrl+Shift+G` | Source control |
| `Ctrl+B` | Show or hide the side panel |
| `Ctrl+,` | Settings |

On macOS, press `⌘` instead of `Ctrl`, with [a few exceptions](docs/LINUX_MACOS.md#shortcuts-on-macos) such as the terminal (``⌃` ``).

See the **[User Guide](docs/USER_GUIDE.md)** for every shortcut and setting, and how to set up Rust, Python, debugging, formatting and the AI Assistant.

## Run your code

Click **Run** or press **Ctrl+Shift+R**. No runner extension is needed; install the language's runtime or compiler first. JavaScript uses Node.js, TypeScript/JSX/TSX uses `tsx`, Go runs a package or standalone file, and Rust uses Cargo or `rustc`. Python uses the selected interpreter, and C/C++ uses GCC or Clang. JavaScript/TypeScript projects use their `start` or `dev` script when one is available. Programs run in **Output**, accept keyboard input, and retain their output and exit status. Use **Stop Running Program** in the Command Palette to stop a run.

Open **... → Run Configurations...** in the editor, or **Run: Configure / Select Saved Configuration** in the Command Palette, to customize a run. Click **New**, fill in the fields, then **Save & Select**. Arguments use one line per argument; environment variables use one `NAME=value` per line. Paths are relative to the workspace. **Automatic** restores language detection.

The dropdown beside **Run** shows the selected configuration and switches between saved configurations and **Automatic** without opening the full panel. Choose **Configure...** to edit configurations. Missing runtimes or compilers show a LightLine error message with setup guidance; install the tool, add it to PATH, and restart the editor.

The panel uses LightLine's own controls, theme and fonts, with keyboard navigation, clipboard editing and scrolling in smaller windows. Configurations are saved in the workspace's `.lightline/run.json`; environment values apply only to the launched program and its children. See [Direct language runners](docs/USER_GUIDE.md#direct-language-runners) and [Saved Run configurations](docs/USER_GUIDE.md#saved-run-configurations) for setup and shortcuts.

## Documentation

- [User Guide](docs/USER_GUIDE.md): shortcuts, settings, language setup, AI Assistant, extensions
- [Linux and macOS](docs/LINUX_MACOS.md): how to get it and what is different
- [Beside other editors](docs/EDITOR_COMPARISON.md): every speed and memory test against other editors
- [Changelog](CHANGELOG.md): what's new in each release
- [Contributing](CONTRIBUTING.md) and [Code of Conduct](CODE_OF_CONDUCT.md)
- [Architecture](ARCHITECTURE.md): how LightLine is built

## Privacy

LightLine collects no usage data and sends nothing on its own. It uses the network only when you:

- open the Extensions panel, which reads the Zed registry's list and LightLine's list of tested extensions, or install extensions;
- push, pull or fetch with Git;
- run **Python: Install debugpy**;
- allow web images in a Markdown preview;
- open a Python file without Pyright installed, when it asks before downloading Pyright;
- open a file a spell checker extension checks without its program installed, when it asks before downloading that program from its official GitHub release;
- choose **Help → Check for Updates**, which asks GitHub for the latest release's version (LightLine never checks on its own; for an installed copy it can then download the new setup, checked against the release's hashes, when you click **Download and Install**);
- use the AI Assistant. With Ollama (the default) everything stays on your PC. If you choose a cloud service such as OpenAI in **AI: Choose Provider**, your questions, the code you include and the files the model reads are sent to that service, and the panel names it before you ask; the model reads the project only after you allow it, and each file it reads is listed. Your API key is kept in Windows Credential Manager (on Linux in your desktop's keyring, on macOS in the Keychain), never in LightLine's files, and is sent only to that service. With **Claude Code**, LightLine runs your installed `claude` program, which works in the open folder and sends what it reads to Anthropic with your own Claude account; LightLine itself sends nothing.

LightLine stores preferences, caches, the AI Assistant's earlier chats (the last 50 per folder, unless **Keep earlier chats** is off) and, if it ever crashes, a `crash.log` in `%APPDATA%\LightLine` (`~/.config/lightline` on Linux, `~/Library/Application Support/LightLine` on macOS); these stay on your PC. It edits the files you open, and saves Run configurations in the workspace's `.lightline/run.json`. Standalone Rust runs and configured C/C++ runs create executables in a `lightline-run` folder in your temp directory; runtimes, compilers and project commands may create their own files or use the network. **Python: Install debugpy** also installs into your Python. To remove LightLine, delete the program (or, if you used the Windows installer, uninstall it in **Settings → Apps**) and, if you like, that folder.

## Security

Found a security problem? Please report it privately through the **Security** tab (**Report a vulnerability**), not in a public issue. [SECURITY.md](SECURITY.md) says what's covered and what happens next.

## Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Signing will start once the project is approved; until then, releases are unsigned.

Release builds of `lightline.exe` are built from this repository by the GitHub Actions [release workflow](.github/workflows/release.yml). Only binaries built from this repository's source are signed.

| Role | Member |
| --- | --- |
| Author (trusted to modify code) | [Mehmood-Ul-Haq](https://github.com/mehmoodulhaq570) |
| Reviewer (reviews external contributions) | [Mehmood-Ul-Haq](https://github.com/mehmoodulhaq570) |
| Approver (approves release signing) | [Mehmood-Ul-Haq](https://github.com/mehmoodulhaq570) |

## License

[MIT](LICENSE)
