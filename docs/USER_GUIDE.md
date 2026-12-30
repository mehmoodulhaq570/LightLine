# LightLine User Guide

LightLine on Windows. [What is different on Linux and macOS](LINUX_MACOS.md) has a page of its own.

Everything the [README](../README.md) leaves out: every shortcut, every setting, and how to set up languages, the debugger, the AI Assistant and extensions.

- [The Welcome page](#the-welcome-page)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Settings](#settings)
- [Unsaved-work recovery](#unsaved-work-recovery)
- [Local History](#local-history)
- [Merge conflicts](#merge-conflicts)
- [Languages, formatting and debugging](#languages-formatting-and-debugging)
- [AI Assistant](#ai-assistant)
- [Extensions and themes](#extensions-and-themes)
- [Installing and uninstalling](#installing-and-uninstalling)
- [Verifying a download](#verifying-a-download)
- [Running on Linux with Wine](#running-on-linux-with-wine)

---

## The Welcome page

LightLine opens on the Welcome page when no files are restored; `Ctrl+Shift+H` brings it back at any time, and `Esc` leaves it when a folder is open.

- **Start**: New File (`Ctrl+N`), Open File (`Ctrl+O`) and Open Folder (`Ctrl+Shift+O`).
- **Recent**: the last folders you opened (LightLine remembers ten; eight show in a wide window, five in a narrow one), each with the folder it's in and how long ago it changed. Click one to open it; point at it and click **×** to take it off the list (the folder itself isn't touched). **File → Open Recent** lists the same folders.
- **Get started**: the Command Palette (`Ctrl+Shift+P`), Go to File (`Ctrl+P`), Search in Files (`Ctrl+Shift+F`), the terminal (`` Ctrl+` ``), Color Theme and Settings (`Ctrl+,`).
- **Learn**: the keyboard shortcuts, this guide, the release notes and a new issue, opened in your browser (the same links as the **Help** menu).
- **Started in … ms**: how long this start took, from launching LightLine to its first frame. It's measured once, when the window first draws, and costs nothing after that.

In a narrow window the two halves stack; in a narrow or short one, Get started drops its descriptions, and rows that don't fit are left out.

## Keyboard shortcuts

These are the keys on Windows and Linux. On macOS, Command takes the place of `Ctrl`, with [a few exceptions](LINUX_MACOS.md#shortcuts-on-macos).

### Menu bar

The title bar has **File**, **Edit**, **Selection**, **View**, **Go**, **Run**, **Terminal** and **Help** menus, as in VS Code. Each item shows its shortcut, and does exactly what that shortcut (or its Command Palette command) does. Items that need a file open are greyed out on the Welcome screen.

- Click a title to open its menu; while one is open, moving onto another title opens that one. A click on the open title, outside the menu, or the mouse wheel closes it.
- `Alt+F`, `Alt+E`, `Alt+S`, `Alt+V`, `Alt+G`, `Alt+R`, `Alt+T` and `Alt+H` open a menu. Holding `Alt` underlines each menu's letter, and in an open menu the underlined letter of an item runs it.
- Tapping `Alt` on its own puts the keyboard on the menu titles: `Left` / `Right` move between them, `Down` or `Enter` opens one, `Esc` leaves.
- In a menu: `Up` / `Down` move, `Right` opens a submenu (or the next menu), `Left` closes it (or goes to the previous menu), `Home` / `End`, `Enter` runs, `Esc` closes.
- **File → Open Recent** lists recently opened folders; **Help** opens the User Guide, the keyboard shortcuts, the release notes or a new issue in your browser, and shows LightLine's version.
- In a narrow window the titles fold into one ☰ button next to the logo; its list opens each menu beside it.
- In the terminal, `Alt` keys still go to the shell, and in the find box `Alt+R` still switches **Regular Expression**.

### Custom shortcuts

To change a shortcut, run **`>Open Keyboard Shortcuts (JSON)`** (or **File → Preferences → Keyboard Shortcuts (JSON)**). It opens `%APPDATA%\LightLine\keybindings.json`, created with examples the first time. Save the file and the shortcuts apply at once; an entry LightLine can't use is skipped and named in the status bar.

```jsonc
[
  // Ctrl+Alt+R runs the file, and Ctrl+Shift+R no longer does.
  { "key": "ctrl+alt+r", "command": "Run: Run File" },
  { "key": "ctrl+shift+r", "command": "-" },
  // F6 saves; a Command Palette name works too.
  { "key": "f6", "command": "File: Save" },
  { "key": "ctrl+alt+t", "command": "New Terminal: PowerShell" }
]
```

- `command` is a Command Palette command's name, or a menu item written as `Menu: Item` (`Edit: Copy`, `View: Command Palette`, `Preferences: Color Theme`). Case doesn't matter, and a trailing `...` or `(Ctrl+...)` can be left out.
- A `command` that starts with `-` turns the key off.
- `key` is one chord: `ctrl`, `shift` and `alt` with a letter, digit, `f1`–`f24`, an arrow, `home`, `end`, `pageup`, `pagedown`, `insert`, `delete`, `backspace`, `tab`, `enter`, `escape`, `space`, or one of `` ` - = [ ] \ ; ' , . / ``.
- Two keys separated by a space are pressed one after the other: `ctrl+k ctrl+s` is Ctrl+K, then Ctrl+S. After the first key the status bar says it's waiting; the second key runs the command, and Esc, a key that isn't bound after it, a click or leaving the window cancels. Nothing is typed while it waits. The second key can be a plain key (`ctrl+k z`). A key that starts a two-step shortcut can't also be a shortcut on its own; that entry is skipped.
- A key without `ctrl` or `alt` must be an F-key, so a binding can never take over typing.
- Your keys win over LightLine's own, everywhere except cards that take the whole window (the run choice, the AI provider card). A command you rebind keeps its original key too, unless you turn that one off.
- The menus and the Command Palette show your key next to the item. A key you turned off or bound to something else is no longer shown.

### Unsaved-work recovery

LightLine checkpoints modified documents and untitled text approximately every five seconds when the session changes. Checkpoints are stored in `%APPDATA%\LightLine\session.json`; they do not save over your original files. The next launch offers **Restore** or **Discard**, including when you launch LightLine with a file argument.

If an original file changed or disappeared while LightLine was closed, its recovered text opens as an untitled buffer. Use **Save As** to choose where to keep it. An explicit **No** in a save-on-close prompt discards that document's unsaved text. Empty, untouched untitled tabs and generated previews have no recovery text.

Recovery is a periodic checkpoint: edits made after the latest completed checkpoint can be lost in a crash. Recovery write failures appear in the status bar; a failed final checkpoint keeps the window open. Recovery is stored locally as plain text.

Arrow movement, Backspace and Delete treat combining characters and joined emoji as complete characters. This does not add bidirectional layout or change the renderer's font shaping.

### Source Control

`Ctrl+Shift+G` opens Source Control for the open folder's Git repository.

- **Commit**: type a message in the box at the top and press `Enter`, or click **Commit**. If nothing is staged, LightLine offers to stage everything first. With no message and nothing to commit, the same button pushes your commits (**Push 2 commits**) or pulls new ones (**Pull 3 commits**). Its **▾** lists Commit, Push, Pull and Fetch.
- **Branch row**: the branch and how far it is ahead or behind, with **Pull**, **Push** and **Fetch** buttons at the right. They run Git in the Output pane, where you see its output and can answer a password prompt. The status bar says when Git finished or failed, and the panel updates. The row also says when the branch is **not published**, **diverged**, has **no remote**, or the repository is in a **detached** HEAD. Push on a branch that isn't published runs `git push -u` to the remote.
- **No repository**: if the folder isn't a Git repository, the panel says so and the button becomes **Initialize Repository**. If Git isn't installed, the panel says how to get it.
- **Conflicts**: files with merge conflicts are listed with **!**. Commit is refused until they are resolved, and staging a file that still has conflict markers asks first.
- **··· in the header**: Commit, Refresh, Pull, Push, Fetch, Stage All Changes, Unstage All Changes, Discard All Changes, which asks first, and Stash Changes.
- **Stash**: **Stash Changes** sets all your work aside, new files included. A message typed in the box names it. It is listed under **STASHED**; **Bring Back** (or `Space`) restores it. If it conflicts with newer changes, Git keeps the stash.
- **Files**: each changed file shows its name, its folder, and a letter for the change: **M** modified, **A** added, **U** untracked, **D** deleted, **R** renamed, **!** in conflict. Click a file to see its diff. Point at it (or select it with the keyboard) for **Open File**, **Discard Changes** and **Stage** or **Unstage**. Pointing at a section's title shows **Stage All**, **Unstage All** or **Discard All**.
- **Part of a file**: in the diff of unstaged changes, each changed block has its own **Stage** button, so a commit can take some changes and leave the rest.
- **History**: the latest commits, newest first, on a graph line, with their age. A commit type such as `feat(ai):` is shown dimmed so the rest of the subject stands out. Each tag is a line above its commit (◇ **v0.16.0**, and how long ago), so you can see what went into each release. Other branches are small pills before the age, with a cloud when the branch is the same on the remote; a long name keeps its last part. The branch you're on is named on the branch row. Click a commit to list the files it changed (lines added and removed); click a file to see the change in the diff view (Esc closes it). Point at a commit for a card with its author, when it was made, its whole message, its branches and tags, its hash, and how many files and lines it changed. Right-click a commit for **Open Changes**, **Copy Commit Hash** and **Copy Commit Message**, or a file for **Open Changes**, **Open File** and **Copy Path**. **Load 50 more** at the end goes back up to 1,000 commits. Commits not pushed yet have a hollow amber dot. After a fetch, the commits waiting to be pulled are listed first, with hollow green dots. The file button in the HISTORY header shows only the commits that changed the file you're editing, and follows you as you switch tabs; click it again for the whole branch.

### Merge conflicts

When a merge, pull or rebase stops with conflicts, Git writes both versions into the file between markers:

```text
<<<<<<< HEAD
your version (current)
=======
the version being merged in (incoming)
>>>>>>> feature
```

Each `<<<<<<<` line shows three links. **Accept Current** keeps your version, **Accept Incoming** keeps the other, and **Accept Both** keeps yours followed by theirs; the markers are removed and `Ctrl+Z` undoes it. The status bar counts the conflicts left. The Command Palette has **Merge Conflict: Next Conflict** and **Merge Conflict: Accept All Current / Incoming / Both** for the whole file. When none are left, save the file and stage it in Source Control to finish the merge. A diff3 base section (`||||||| base`) is dropped whichever side you keep.

### Local History

Each time you save a file, LightLine keeps a copy of it, so you can go back to an earlier version even if you never committed it: after an accidental **Replace all**, a formatter that mangled the file, or an edit you regret. The first save of a file also keeps the file as it was before, so the version you opened is never lost.

1. Run **Local History: Show File History** from the Command Palette (`Ctrl+Shift+P`). The saved versions of the active file are listed, newest first, with when each was saved and its size.
2. Pick one and press `Enter`. It appears beside the file as it is now, with the changed lines colored. `F7` and `Shift+F7` jump between changes; click a line to go to it in the file.
3. Click **Restore** to put that version in the editor. It's an ordinary edit: `Ctrl+Z` undoes it, and nothing is written until you save. **Close** or `Esc` leaves without changing anything.

Versions are kept in `%APPDATA%\LightLine\history`, never next to your files: the last 50 versions of each file up to 1 MB. Saving a file without changing it adds nothing. An [auto save](#auto-save) adds a version only when the file's newest one is at least 5 minutes old, so frequent auto saves don't push out older versions. Turn it off with `"localHistory": false`; versions already kept stay until you delete that folder.

### Auto save

Auto save is off by default. Turn it on with **Auto save** in Settings (`autoSave`), or with **File: Toggle Auto Save** in the File menu or the Command Palette, which switches between off and after a delay.

- **After a delay** (`"afterDelay"`) saves every changed file a moment after your last edit. The delay is **Auto save delay** (`autoSaveDelay`, in milliseconds, 1000 by default). These saves write the text as it is: format-on-save and the `.editorconfig` whitespace trim run only on Ctrl+S, so the space you just typed isn't removed.
- **On focus change** (`"onFocusChange"`) saves when you switch to another tab or pane, open another file, or switch to another program. The file you leave is formatted and tidied as Ctrl+S would do it; an external formatter such as Prettier runs only when you switch to another program.

Auto save never asks anything. Untitled files wait for Ctrl+S. A file that another program changed since you opened it stays unsaved, and the status bar says so; press Ctrl+S to choose which version to keep.

### Files and workspace

| Shortcut | Action |
| --- | --- |
| `Ctrl+P` | Quick Open files; type `>` for the Command Palette |
| `Ctrl+N` / `Ctrl+W` | New tab / close the active tab |
| `Ctrl+O` / `Ctrl+S` | Open a file / save the active file |
| `Ctrl+Shift+O` | Open a folder as the workspace |
| `Ctrl+Shift+W` | Close the workspace and return to the Welcome screen (also `>Close Workspace`) |
| `F2` / `Delete` | In the Explorer: rename / delete the selected file or folder |

Find (`Ctrl+F`) and **Search** (`Ctrl+Shift+F`) have three switches at the right of the text: `Aa` **Match Case** (on to start with), `ab` **Whole Word** and `.*` **Regular Expression**. With `.*` on, the text is a [regular expression](https://docs.rs/regex/latest/regex/#syntax), such as `fn \w+_test` or `^\s*//`, and a replacement can use what it captured: find `(\w+)@(\w+)` and replace with `$2: $1`, or `${name}` for a named group. A pattern matches within a line, never across a line break. While the pattern isn't valid, the find box says **Invalid regex** and nothing is searched or replaced. The switches stay as set until LightLine closes.

Quick Open opens under the search box in the middle of the title bar, and you type in that box. The buttons along its bottom switch between files, **`>` Commands**, **`@` Symbols**, **`#` Workspace** symbols and **`:` Line**; click the lit one again to go back to files. Commands show their shortcut keys on the right.

Quick Open and **Search** (`Ctrl+Shift+F`) leave out what Git ignores: the patterns in each folder's `.gitignore`, the repository's `.git/info/exclude` and your own excludes file (`~/.config/git/ignore`, or `core.excludesFile`), as well as `.git`, `target`, `node_modules`, `.venv` and `__pycache__`. Build output, logs and downloaded packages don't crowd the results. The Explorer still shows every file.

### Editing and navigation

| Shortcut | Action |
| --- | --- |
| `Ctrl+F` | Find in the current file. `Enter` / `Shift+Enter` (or `F3` / `Shift+F3`) go to the next / previous match; `Esc` closes |
| `Ctrl+H` | Find and replace. `Tab` switches fields, `Enter` replaces the current match, `Alt+Enter` replaces all (one `Ctrl+Z` undoes it) |
| `Ctrl+Shift+F` | Search all files in the workspace; `Enter` moves to the results. `Tab` goes to **Replace with**; `Enter` there (or **Replace all**) replaces every occurrence in the workspace after asking. Open files undo with `Ctrl+Z`; files that aren't open are saved |
| `Alt+C` / `Alt+W` / `Alt+R` | In the find box or the Search panel's query: **Match Case**, **Whole Word**, **Regular Expression** (the `Aa`, `ab` and `.*` buttons at the right of the field) |
| `Ctrl+G` (or `Ctrl+P`, then `:`) | Go to a line: `42`, or `42:7` for its 7th character |
| `Ctrl+Space` | Show completions. A function goes in with its arguments as places to fill: type over the selected one, `Tab` / `Shift+Tab` move between them |
| `Tab` / `Shift+Tab` | Indent (spaces to the next tab stop) / outdent; with several lines selected, indent or outdent them all |
| `F1` | Show documentation for the symbol at the cursor |
| `F12` / `Shift+F12` | Go to definition / find all references |
| `Shift+Alt+H` | Show incoming calls (outgoing calls: Go menu) |
| `F2` | Rename the symbol at the cursor everywhere it's used (see [Rename Symbol](#rename-symbol)) |
| `Ctrl+.` | Quick fixes and refactorings at the cursor or selection (see [Quick Fixes](#quick-fixes-and-refactorings)) |
| `Ctrl+P`, then `@` | Go to a function, type or other symbol in this file; type to filter, `Enter` jumps |
| `Ctrl+T` (or `Ctrl+P`, then `#`) | Search the whole project's symbols by name; `Enter` opens the file at the symbol |
| `Ctrl+Shift+M` | Show or hide the **Problems** panel: every error and warning in the open files; click one to jump to it, right-click one to explain or fix it with AI (a click on the counts in the status bar opens it too) |
| `Ctrl+Shift+Space` | Show the parameters of the call at the cursor (they also show as you type `(` and `,`) |
| `Shift+Alt+O` | Organize imports (**Source Action...** in the Command Palette lists the other whole-file actions) |
| `Alt+Click` | Add a cursor there, or remove one (see [Multiple cursors](#multiple-cursors)) |
| `Ctrl+Alt+Up` / `Ctrl+Alt+Down` | Add a cursor on the line above / below |
| `Ctrl+D` | Select the word at the cursor; again, add the next match of the selection |
| `Shift+Alt`+drag, or middle-button drag | Select a column (box) of text: a cursor and selection on every line it crosses (see [Multiple cursors](#multiple-cursors)) |
| `Ctrl+Shift+Alt+Arrows` / `+PageUp` / `+PageDown` | Grow or shrink the column selection by a line, a column or a page |
| `Shift+Alt+F` | Format the document |
| `Alt+Z` | Toggle word wrap for this file (on by default for Markdown) |
| `Ctrl+/` | Comment out the caret's line or the selected lines, or uncomment them (also **Toggle Line Comment** in the Command Palette), with the marker the file's language uses: `// `, `# `, `-- `, or `<!-- -->` around the lines |
| `Shift+Wheel` | Scroll sideways when a line is wider than the editor and word wrap is off; a tilt wheel or a sideways touchpad swipe does the same. The view also follows the cursor as you type or move it |
| `Ctrl+Shift+V` | Preview a Markdown file (`>Markdown: Open Preview to the Side` shows it beside the file) |
| Gutter chevron | Fold or unfold a block (`⌄` / `›`) |
| Minimap | Click to jump there; drag the shaded part (the lines on screen) to scroll |
| **▶ Run** / **Debug** / **▶ Run test** | Links after `main` and test functions: run the file, debug it (Rust, Python), or run just that test in the Output panel |

#### Multiple cursors

Add cursors with `Alt+Click`, `Ctrl+Alt+Up` / `Ctrl+Alt+Down` or `Ctrl+D`. Typing, `Enter`, `Tab`, `Backspace`, `Delete` (with `Ctrl` for whole words), the arrow keys, `Home` and `End` (with `Shift` to select) then act at every cursor, and one `Ctrl+Z` undoes an edit at all of them. `Ctrl+C` copies each cursor's selection on its own line; pasting as many lines as there are cursors puts one line at each, otherwise the whole text goes at every cursor. `Esc` or a click goes back to one cursor; so does any other edit, such as formatting or undo. The status bar shows how many selections there are.

**Column selection.** Hold `Shift+Alt` and drag, or drag with the middle mouse button, to select a rectangle: every line it crosses gets a cursor that selects the part of the line inside it. A line that ends before the rectangle starts gets a cursor at its end, so typing still adds to it. With word wrap on, the rectangle follows the rows on screen. `Ctrl+Shift+Alt` with the arrows, `PageUp` or `PageDown` grows or shrinks it from the keyboard, starting from the cursor. **Selection → Column Selection Mode** (also in the Command Palette) makes a plain drag and `Shift`+arrows select a column until you turn it off; the status bar shows **Column** while it's on. A column selection stops at 10,000 lines.

### Layout

| Shortcut | Action |
| --- | --- |
| `Ctrl+B` | Show or hide the side panel (also the ☰ at the top of the left rail) |
| `Ctrl+\` | Split the editor / close the split |
| `Ctrl+1` / `Ctrl+2` | Focus the left / right pane |
| `Ctrl+Tab` / `Ctrl+PageUp` / `Ctrl+PageDown` | Switch to the next / previous / next tab |
| `Ctrl+Shift+PageUp` / `Ctrl+Shift+PageDown` | Move the active tab one place left / right. You can also drag a tab along the tab strip; the order is kept when LightLine restarts |
| `` Ctrl+` `` / `` Ctrl+Shift+` `` | Show or hide the terminal / open a new terminal. At a prompt `Esc` hides it too; a program that fills the screen, such as `vim`, gets `Esc` itself. `Shift+Esc` always goes to the program |
| `Ctrl+Shift+G` | Source Control |
| `Ctrl+Shift+D` | Run & Debug |
| `Ctrl+Shift+Y` | Show or hide the **Debug Console**: the debugger's messages, and a prompt to evaluate expressions while paused |
| `Ctrl+Shift+X` | Extensions |
| `Ctrl+,` | Settings |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset |

The bottom panel has four tabs: **Problems** (with its count), **Output**, **Debug Console** and **Terminal**. With two shells or more, a list at the side of the terminal shows them all, each with its shell's icon: click one to open it, point at it for 🗑 to close it, right-click it to rename it. The toolbar at the right has **+** (a new terminal with the default profile), **▾** (pick PowerShell, Command Prompt, Git Bash or WSL, or the default), 🗑 (close the open shell, or **Stop** a running program in Output), **^** (make the panel as tall as it goes; again to go back) and ✕ (hide the panel; the shells keep running). When a shell exits, the terminal says so; press `Enter` to close it.

Prompts made with oh-my-posh, Starship or Powerlevel draw properly: LightLine draws their arrows itself, and their icons (git branch, folder, language logos) come from a [Nerd Font](https://www.nerdfonts.com/) if one is installed. Set `terminalSymbolFont` to choose which.

### Run and debug

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+R` | Run the active Python, C/C++, JavaScript, TypeScript, Go or Rust file/project |
| `Ctrl+Shift+B` | Run Rust tests (`cargo test`) |
| `F5` / `Shift+F5` | Start (opens Run and Debug) or continue debugging / stop |
| `F10` | Step over |
| `F11` / `Shift+F11` | Step into / step out |
| `F9` or a click in the gutter | Toggle a breakpoint |

The **Run and Debug** panel (`Ctrl+Shift+D`) starts a session with its green **▶**; the picker beside it chooses **Automatic** (follows the open file), **Rust: Current Workspace** or **Python: Current File**. While you debug, the same bar holds Continue/Pause, Step Over, Step Into, Step Out, Restart and Stop, and the status bar turns amber. Below it:

- **Variables**: `name: value` for each scope; click an arrow to expand a struct or list.
- **Call Stack**: every frame, the paused one marked with the yellow arrow; click a frame to open its line.
- **Breakpoints**: those in open files; click one to go to it, point at it for **✕** to remove it, or point at the title to remove them all.

The **···** menu has Start Debugging, Select Configuration, Debug Console, Python: Install debugpy and Remove All Breakpoints.

In the search results and the Source Control list, `↑` / `↓` move, `Enter` opens, and `Space` stages or unstages. While your program runs in the Output pane, it receives what you type, including `Enter`.

### Direct language runners

Click the **Run** triangle or press **Ctrl+Shift+R**. LightLine saves changes first and runs the program in **Output**, with keyboard input and an exit status. Output stays visible after the program exits. Use **Stop Running Program** in the Command Palette, or the kill button while Output is selected, to stop it and its child processes. A second run is blocked until the first finishes or stops.

No runner extension is required. Install the language's runtime or compiler:

| Language | What Run executes | Required tool |
| --- | --- | --- |
| Python | The saved file with the selected interpreter | Python |
| C/C++ | Compile the file, then run it only if compilation succeeds | GCC/G++ or Clang/Clang++ on PATH |
| JavaScript (`.js`, `.mjs`, `.cjs`) | The file with Node.js | Node.js |
| TypeScript, JSX, TSX | The file with project-local `tsx`, or `tsx` on PATH | Node.js and `npm install --save-dev tsx` in the project, or `npm install -g tsx` |
| Go | `go run .` in the current package when a `go.mod`/`go.work` is found; otherwise `go run <file>` | Go |
| Rust | `cargo run` for Cargo source files, including named binaries/examples; loose files compile with `rustc` and then run | Rust/Cargo |

For JavaScript/TypeScript projects, a `start` script in the nearest `package.json` takes precedence; otherwise a `dev` script is used when present. These run from the package directory with `npm run`. Without a script, files run directly. Runtime configuration and project dependencies still apply; `tsx` runs TypeScript without type-checking it.

**A file Run doesn't recognize**, such as a script without an extension: click the language name in the status bar (or use **Run: Choose the File's Language** in the Command Palette) and pick Python, C, C++, JavaScript, TypeScript, Go or Rust. Run then treats the file as that language, and the choice is remembered for that file, also after you close it or restart LightLine (in `%APPDATA%\LightLine\run-languages.json`). **Auto Detect** goes back to what the file's name says. The same list has the languages of installed [language extensions](#extensions-and-themes): choosing one colors and edits the file as that language instead.

Rust **Run** executes the program; **Ctrl+Shift+B** and **Run Rust tests** run tests separately. Standalone Rust executables are built into a `lightline-run` folder in your temp directory, not beside the source file. Go packages must be executable `main` packages. JSON and other data files have no Run action.

### Saved Run configurations

Use the dropdown beside **Run** to switch between **Automatic** and saved configurations. Choose **Configure...** to edit them. The list supports arrow keys, Home/End, Enter, Escape and the mouse wheel. When the tab strip is crowded, use the editor's **...** menu or Command Palette to select a configuration.

Open the editor's **...** menu and choose **Run Configurations...**, or use **Run: Configure / Select Saved Configuration** in the Command Palette. **Automatic** keeps the language detection described above.

The panel is part of LightLine's workbench and follows the current editor theme. Select a configuration in the left-hand list, then edit its fields on the right. Use **Tab / Shift+Tab** to move between controls, **Ctrl+S** or **Ctrl+Enter** to save and select, and **Esc** to cancel. Inputs support selection, copy/paste, and undo/redo. In smaller windows, use the mouse wheel or drag the scrollbar; keyboard focus scrolls fields into view automatically.

Click **New**, enter a name, and customize any of these fields:

- **Entry file:** leave blank to follow the active file, or choose a fixed file.
- **Command:** leave blank to detect the language from the entry file, or enter an executable such as `npm`, `cargo`, or a full path. Put command options in Arguments; shell operators are not supported here.
- **Working directory:** leave blank for the detected directory, or enter another folder.
- **Arguments:** enter one argument per line. A line containing `hello world` is one argument; do not add shell quotes. For detected Cargo and npm runs, these are forwarded to the application or script.
- **Environment:** enter one `NAME=value` per line. These values apply only to the launched program and its children.

Paths are relative to the open workspace (or the saved file's folder when no workspace is open). **Save & Select** saves the configuration and makes it the default for **Run** / **Ctrl+Shift+R**. Select **Automatic** and click **Save & Select** to return to detection. **Delete** removes the selected saved configuration immediately. Use **Run** in the **...** menu to launch a saved project command while viewing a data file.

Configurations and the selected name persist in `.lightline/run.json`. Keep secrets out of this file if you share it or commit it to source control. Other open entry files with unsaved changes must be saved before launching.

---

## Settings

Click the **gear** at the bottom of the left rail, or press **`Ctrl+,`**, to open **Settings**. Changes apply at once and are saved to `%APPDATA%\LightLine\settings.json`.

- **Search settings**: type in the field at the top to show only the settings whose name (or `settings.json` key) holds what you typed. `Esc` clears it.
- **Changed settings** have a violet bar at their left. Point at one and click the arrow beside its control to put it back to the default.
- **Point at any setting** to see what it does and its key in `settings.json`.

To edit the file directly, click the **{ }** button in the panel's header, **Open settings.json** at the bottom of the panel, or run **`>Open Settings (JSON)`**. Anything you leave out keeps its default:

```json
{
  "fontFamily": "Consolas",
  "fontSize": 14,
  "tabSize": 4,
  "insertSpaces": true,
  "wordWrap": false,
  "autoClosePairs": true,
  "autoIndent": true,
  "linkedTagRename": true,
  "pathCompletion": true,
  "formatOnSave": false,
  "autoSave": "off",
  "autoSaveDelay": 1000,
  "inlayHints": true,
  "occurrencesHighlight": true,
  "stickyScroll": true,
  "bracketMatching": true,
  "indentGuides": true,
  "bracketPairColorization": true,
  "showMinimap": false,
  "gitBlame": true,
  "codeLens": true,
  "todoHighlight": true,
  "colorSwatches": true,
  "inlineDiagnostics": "errorsAndWarnings",
  "localHistory": true,
  "editorConfig": true,
  "animations": true,
  "smoothScrolling": false,
  "markdownLoadRemoteImages": false,
  "colorTheme": "Dracula",
  "aiEndpoint": "http://localhost:11434",
  "aiModel": "qwen2.5-coder:7b",
  "colors": {
    "editorBg": "#141820",
    "text": "#d8dee9",
    "selectBg": "#264f78",
    "keyword": "#4a90e2",
    "string": "#a3be8c",
    "comment": "#6b7280"
  }
}
```

| Setting | What it does |
| --- | --- |
| `fontFamily`, `fontSize` | The code font (if installed) and its size, 8–48 |
| `tabSize`, `insertSpaces`, `autoIndent` | Indentation: tab width, spaces or tabs, and indenting new lines |
| `wordWrap` | Wrap long lines in every file (Markdown wraps by default) |
| `autoClosePairs` | Type closing brackets and quotes for you |
| `linkedTagRename` | With the caret in a tag's name in HTML, XML, JSX/TSX, Vue or Svelte, both the opening and closing names are outlined, and typing or deleting in one changes the other too; one Ctrl+Z undoes both (on by default). A space or any other character ends the link; self-closing tags and names that already differ are left alone |
| `pathCompletion` | Typing `./` or `../` in a string lists the files and folders there, with their icons, narrowing as you type (the letters typed are highlighted, and the list's last line says which folder it is and how many entries match), leaving out what `.gitignore` ignores and `node_modules`, `target`, `.venv` and `__pycache__`; Enter or Tab inserts one, and a folder lists what's inside next (on by default). Ctrl+Space in such a path lists them too, with or without a language server |
| `bracketMatching`, `indentGuides` | Highlight matching brackets; draw indentation guides (the current block's is brighter) |
| `bracketPairColorization` | Color nested brackets in turn with three colors (not those in strings or comments) |
| `showMinimap` | Show the file in miniature at the right of the editor (off by default; it costs some typing speed) |
| `gitBlame` | After the caret's line, show who last changed it, when, and the commit message |
| `codeLens` | Show **▶ Run** / **Debug** after `main` and **▶ Run test** after test functions (Rust, Python, Go, C/C++) |
| `inlineDiagnostics` | Write each line's worst problem after it, from its language server: `"errorsAndWarnings"` (the default), `"errors"` or `"off"`. **+1** means the line has more; the full list is in Problems. Nothing is written after a line that fills the window |
| `todoHighlight` | Colour `TODO`, `FIXME`, `HACK` and `NOTE` inside comments, each in its own colour on a faint tint, with a mark at their place on the scrollbar (on by default). **Find TODOs in Workspace** (Command Palette, or Edit menu) lists the ones in comments across the whole folder with Search in Files |
| `colorSwatches` | A small square of the color before each `#rgb`, `#rrggbb` and `rgb()` code in style, markup, data and script files (on by default) |
| `localHistory` | Keep a copy of a file each time it's saved, for [Local History](#local-history) |
| `animations` | Ease the side panel and the bottom panel open and closed, fade in the button under the mouse, and fade in Quick Open, the menus and the editor's right-click menu. Short, and never while you type or while LightLine is idle. Windows' **Show animations** (Settings → Accessibility → Visual effects) turns it off too |
| `smoothScrolling` | A mouse-wheel notch or Page Up/Down glides into place instead of jumping (off by default: a glide draws three frames where a jump draws one). Needs `animations` |
| `formatOnSave` | Format the file before each save |
| `autoSave` | Save without Ctrl+S: `"off"` (the default), `"afterDelay"` or `"onFocusChange"`. See [Auto save](#auto-save) |
| `autoSaveDelay` | Milliseconds after the last edit before an `"afterDelay"` save, 100–600000 (1000 by default) |
| `editorConfig` | Follow the project's `.editorconfig` files (on by default): `indent_style`, `indent_size` and `tab_width` set what Tab inserts and the indent guides; at each save, `trim_trailing_whitespace`, `insert_final_newline` (`true`) and `end_of_line` (`lf` or `crlf`) are applied, as one step Ctrl+Z undoes. The status bar then says **Spaces: 2 · .editorconfig**; click it to see the rules and open the file. Tab characters are drawn `tab_width` columns wide |
| `inlayHints` | Show the language server's type and parameter-name hints inside the code (`let total: i32`) |
| `occurrencesHighlight` | Highlight the other uses of the name at the caret |
| `stickyScroll` | Pin the first lines of the blocks you're scrolled into (function, loop...) at the top of the editor |
| `markdownLoadRemoteImages` | Load web images in Markdown previews without asking |
| `colorTheme` | An installed color theme, such as `"Catppuccin Mocha"`; leave it out for LightLine's own. **Preferences: Color Theme** sets it for you |
| `aiEndpoint`, `aiModel` | Where the AI Assistant connects, and which model it uses |
| `aiProjectAccess` | Whether the AI Assistant's model may search and read the open folder: `"ask"` (once per chat, the default), `"always"` or `"off"` |
| `claudeCodeMode` | Claude Code's edit mode: `manual` (Ask before edits, the default), `acceptEdits`, `plan`, `auto` or `bypassPermissions` |
| `aiEffort` | How hard Claude's API models think in the chat: `low`, `medium`, `high`, `xhigh` or `max`; empty (the default) is `medium`. Only current Claude models take it |
| `claudeCodeEffort` | Claude Code's effort: `low`, `medium`, `high`, `xhigh` or `max`; empty (the default) lets Claude Code choose |
| `claudeCodeWeb` | Claude Code may search the web and fetch pages (off by default) |
| `claudeCodeAllowSkipQuestions` | Offer Claude Code's **Skip all questions** mode (off by default) |
| `aiKeepChats` | The AI Assistant keeps earlier chats on this PC, the last 50 per folder, in `%APPDATA%\LightLine\chats` (on by default; **Keep earlier chats** in Settings) |
| `aiIncludeOpenFile` | The AI Assistant offers the file you're in as a chip in the question box, sent with the question unless you take it off with its **✕** (on by default; **Include the open file** in Settings) |
| `languageServers` | Commands for the language servers of [language extensions](#extensions-and-themes), by the server's name or the language's, such as `{"lua-language-server": {"command": "C:\\tools\\lua-ls\\bin\\lua-language-server.exe", "args": []}, "Gleam": "gleam lsp"}`. A string is split at spaces; use `command` and `args` when a path has spaces. Used the next time a file of that language is opened |
| `terminalSymbolFont` | The font for the symbols in terminal prompts (a Nerd Font, such as `"CaskaydiaCove Nerd Font Mono"`); leave it out to use the first Nerd Font installed. The terminal's text keeps the editor's font |
| `colors` | Override individual theme colors, on top of the color theme |

---

## Languages, formatting and debugging

Colors, folding and search are built in. Running uses the language tools listed above. These add more:

- **Rust**: for errors, completions and go-to-definition, run `rustup component add rust-analyzer rust-src`.
- **Python**: install Node.js once (for example `winget install OpenJS.NodeJS.LTS`). The first time you open a Python file without Pyright, LightLine asks before downloading Pyright 1.1.414 (about 19 MB) into `%APPDATA%\LightLine\pyright`.
- **Debugging Rust**: needs `lldb-dap` on your `PATH`, with `lldb-server.exe` and `liblldb.dll` in the same folder. LLVM's Windows installer (`LLVM-<version>-win64` on LLVM's GitHub releases) has all three in its `bin` folder; the `clang+llvm` archives don't include LLDB.
- **Debugging Python**: needs `debugpy` in the Python that `Ctrl+Shift+R` uses (the selected one, a nearby `.venv`, or `python` on `PATH`). Run **Python: Install debugpy** from the Command Palette, or `python -m pip install debugpy`. Your program runs in the Output pane, so `input()` works while debugging.
- **C and C++**: files can be run, not yet debugged.
- **Formatting**: JSON and TOML format with nothing installed, keeping comments and key order. For JavaScript, TypeScript, CSS, HTML, Markdown and YAML, install Prettier in the project (`npm install --save-dev prettier`) or globally (`npm install -g prettier`); the project's copy is used first. LightLine only looks for it; it never installs it.

**Is the language server running?** The right end of the status bar says. It shows **Starting gopls…** while the server starts, and **Ready** once it runs. **gopls not installed** or **gopls stopped** appear in red when it can't run. Click it to see why, with a **Restart** button; **Restart Language Server** is also in the Command Palette and the **Go** menu. A server that isn't installed isn't tried again until you restart it, so install it first. A server that crashes starts again on its own, up to three times in a few minutes, then stays off until you restart it. Editing, running and saving work without a server.

### Rename Symbol

Put the cursor on a variable, function, type or other name and press `F2` (or right-click → **Rename symbol**, or **Rename Symbol** in the Command Palette). Type the new name in the box below it and press `Enter`; `Esc` cancels. The language server finds every use, in all files of the project:

- Open files change in the editor, and are saved straight away unless they already had unsaved changes. One `Ctrl+Z` undoes the rename in that file.
- Files that aren't open are changed and saved on disk. Undo doesn't reach them, so use Git to review or revert a large rename.
- When the server can't rename something (a name from a library, say), the status bar says why and nothing changes. A rename that would also rename or move files isn't supported yet.

It needs the language's server (see above): rust-analyzer, Pyright, clangd, typescript-language-server or gopls.

### Quick Fixes and refactorings

Press `Ctrl+.` (or right-click → **Quick fix...**) to see what the language server can do at the cursor: fixes for the problem on that line, such as adding a missing import, and refactorings such as extracting a selected expression into a variable or function. Pick one with the arrow keys and `Enter`, or click it; `Esc` closes the list.

The change lands like an edit you made: `Ctrl+Z` undoes it in each open file, and the file you're editing stays unsaved. Other files it changes are saved, as with Rename Symbol. What's offered depends on the server: rust-analyzer and typescript-language-server offer many actions, Pyright only a few.

---

## AI Assistant

The AI Assistant (the sparkle in the left rail) chats about your code with a model running **on your own PC** through [Ollama](https://ollama.com): free, private, and it works offline. It stays off until you connect it, and until then nothing runs or is sent anywhere.

1. Install Ollama and download a model, for example `ollama pull qwen2.5-coder:7b` (on smaller PCs, `qwen2.5-coder:1.5b`).
2. Open the AI Assistant and click **Connect to Ollama**. LightLine picks a model made for code.
3. Type a question and press **Enter** (**Shift+Enter** for a new line). What goes with it shows as chips at the top of the question box: selected code, such as *stats.rs · lines 2–4*, or else the file you're in (a quieter chip, sent unless you take it off with its **✕**; the `aiIncludeOpenFile` setting turns this off). A chip you take off stays off until you send. The box grows to 8 lines. The question box edits like a text field: click to put the caret anywhere, **Left**/**Right** (with **Ctrl**, a word at a time), **Home**/**End** (with **Ctrl**, the whole text), **Up**/**Down** between lines, **Delete** and **Backspace** (with **Ctrl**, a word). To select text, hold **Shift** with any of those moves, drag with the mouse, **Shift**+click, double-click a word, or press **Ctrl+A** for all of it. **Ctrl+C** copies the selection, **Ctrl+X** cuts it, and typing or pasting replaces it.

Answers appear as they're written. **Esc** stops one, and **+** at the top starts a new chat; the header shows the chat's first question. The row under the question box is the same for every provider:

- **+** (`Ctrl+Shift+A`): attach files, mention a project file (`@`), add a picture, send the current file's problems, or attach your uncommitted changes (`git diff HEAD`, as *uncommitted-changes.diff*).
- **Pictures**: **+ > Image or screenshot...** picks a PNG, JPEG, GIF or WebP file. **Ctrl+V** in the question box attaches a picture from the clipboard when it holds no text, such as a Win+Shift+S screenshot. A question carries up to 4 pictures of up to 5 MB each, and later questions in the chat keep seeing them. The model has to read pictures: with Ollama, pick one with vision (for example llava, gemma3 or qwen2.5vl); LightLine says so if it can't. A pasted picture is stored in `%TEMP%\lightline-ai` and removed after a day. A saved chat keeps a copy of each picture in its folder under `%APPDATA%\LightLine\chats\`, so a reopened chat shows them and follow-up questions still see them; deleting the chat deletes the copies. Each picture chip shows a small preview.
- **Project access** (`Shift+Tab` cycles it): **Ask first** (once per chat, before the model searches and reads files), **Reads project** (without asking) or **Chat only** (only your question and the files you attach). It is the `aiProjectAccess` setting. Edits the model proposes still go through review.
- **Effort**, for current Claude models on Claude's API: **Auto** (medium), **Low**, **Medium**, **High**, **XHigh** or **Max** (`aiEffort`; **Left**/**Right** while its menu is open). It applies from the next answer.
- **The model's name** (Claude's models by their names, such as *Claude Opus 5.5*) opens the model menu, to switch models, change provider or turn the assistant off.
- **The microphone** (`Ctrl+Shift+M`) starts Windows voice typing.
- **/** at the start of the box lists commands: `/clear` (new chat), `/explain` (the selection, or the whole file), `/fix`, `/tests` and `/comments` (on the selection) and `/review` (attaches the uncommitted changes and asks for a review).

With Claude Code the row holds Claude Code's own controls instead (below). A new chat offers **Explain this file**, **Fix problems in the selection** and **Write tests for the selection**. Drag the panel's left edge to make it wider or narrower (300 px up to half the window); LightLine remembers the width. Under a finished answer, the copy icon copies it (it turns into a green tick for a moment), the circular arrow (on the last answer) asks the same question again for a new answer, and the line beside them says how many steps it took and how long. To copy part of the chat, drag across questions and answers, **Shift**+click to extend, or double-click a word; after a click in the chat, **Ctrl+A** selects all of it and **Ctrl+C** copies the selection as plain text, with its line breaks. **Esc**, a click elsewhere or typing clears it.

When an answer can't finish, it says why in red under what arrived, with **Retry**: the service can't be reached or is busy, the connection was lost before the end, the model isn't installed (with the `ollama pull` command to install it), or the address isn't an AI service. An answer that reaches the model's length limit says so under it; ask the model to continue for the rest.

**Attaching files:** type `@` in the question box and a list of the project's files appears, matched as you type (names that start with what you typed come first). **Enter** or **Tab** attaches the chosen file, **Up**/**Down** choose, and **Esc** closes the list. **Add to AI Chat** on a file in the Explorer, or **Add file to AI chat** in the editor's right-click menu, attaches that file and opens the panel. Each attached file shows as a chip above the box, so you see what will be sent before you press Enter; **✕** on a chip, or **Backspace** in an empty box, takes it off. On Enter the files go with the question, each cut like selected code (400 lines or 24 KB) and 96 KB in all; the chips stay on the question in the chat and say how much was sent, such as *ai.rs · 1,320 lines, cut to 400*. An open file is sent as it is in the editor, unsaved edits included. Files the `.gitignore` hides aren't in the `@` list, but you can still attach one from the Explorer. A binary file can't be attached, and a file that looks like it holds secrets (`.env`, `*.pem`, `*.key`, `id_rsa`, `credentials`…) shows amber and asks before it's sent; **Don't Send**, the default, keeps your question.

**Letting the AI look through the project:** for a question like *where is this used?*, the model can ask LightLine to search the project, list its files, read a file (or some of its lines) and see the errors and warnings language servers report for open files. It only reads, and only inside the open folder: never files outside it, in `.git`, hidden by `.gitignore` (such as `node_modules` or `target`), or that look like secrets. The first time in a chat it asks, *Let Claude look through my-project?*, and says where what it reads goes (to the service, or that it stays on this PC with Ollama): **Allow in This Chat**, **Just Once** or **Don't Allow**. Each step then shows as a line in the answer, where it happened, such as *Read src/ai.rs 640–700* with *61 lines* on the right; the step running now reads like *Reading src/ai.rs…*. Click a Read line to open the file there. Once the answer is done, two or more steps in a row fold into one line, such as *Looked at 3 places · 2 searches, 1 file*; click it to see them again. A question takes at most 25 steps, a read at most 400 lines, and **Esc** stops it at any point. Open files are read as they are in the editor, unsaved edits included. This needs a model that can use tools: Claude, OpenAI's models and the other services' tool models do; with Ollama, models such as qwen2.5-coder and llama3.1 do. A model that can't answers without looking, and the panel says so once. **Project access** under AI Assistant in Settings (`aiProjectAccess`) chooses whether it asks per chat (the default), always may, or never does.

**Earlier chats:** each chat is kept on this PC when an answer finishes, the last 50 per folder (never uploaded or synced). The clock at the top of the panel, or **AI: Show Earlier Chats**, lists the folder's chats, newest first, under **TODAY**, **YESTERDAY** and **EARLIER**. Type to filter them by title, **Up**/**Down** and **Enter** (or a click) open one, and **Delete** (or the **✕** on the chosen row) deletes it. A reopened chat goes on where it ended; its proposed changes aren't kept, and the model asks again before looking through the project. **AI: Delete All Chats** deletes every kept chat, for every folder, after asking. **Keep earlier chats** in Settings (`aiKeepChats`) turns keeping them off.

**Proposed changes:** with project access allowed, the model can also propose changes: an edit to a file (it gives the exact text to replace) or a new file. Proposing changes nothing. The proposals collect in a **Proposed changes** card under the answer, one row per file with the lines added and removed. **Review** (or clicking a file's row) shows the change in the diff view, the file as it is now on the left and the proposal on the right, with **Apply**, **Skip** and **Next ›**; **Apply All** applies every file, and **Discard** drops them. Applied changes go into the editor and **aren't saved**: each file changes as one step that **Ctrl+Z** undoes, and **Ctrl+S** saves it as usual (Local History then keeps a copy). A new file opens in a tab of its own, unsaved, at the path the model gave (its folder is created if missing). If a file changed after the model proposed something and the proposal no longer fits, Apply says so and leaves the file alone. The model can't delete or rename files, run commands, or save anything.

Long lines in an answer's code wrap, each continued row starting a little past the line's own indent. Each code block has, at the top right:

- the arrow-onto-a-line icon, which inserts the code at the cursor;
- the copy icon, which copies it;
- **Apply**, which puts the code in place of the code you asked about (if that code hasn't changed since), else of the selection, else at the cursor. When the answer has a **Proposed changes** card, Apply isn't shown on its code blocks: the card is the one way to apply those changes.

Inserted code is indented to fit where it lands, and one **Ctrl+Z** undoes it.

**From the editor:** right-click selected code for **Explain**, **Fix**, **Write Tests** or **Add Comments**. Right-click a red or yellow underline for **Explain This Error** or **Fix This Error**. These are also in the Command Palette under `>AI:`.

- **Choosing a provider**: open **AI: Choose Provider...** from the Command Palette, **Change provider...** in the panel or at the bottom of the model menu, or click **Server** under AI Assistant in Settings. Pick **Ollama**, **OpenAI**, **Claude**, **Claude Code**, **OpenRouter**, **Groq**, or **Other** for any OpenAI-compatible server (type its address, such as LM Studio's `http://localhost:1234`). LightLine checks the connection, lists the models in **Model** (only ones that can chat) and picks a small, fast one (for Claude, Claude Opus 5.5); choose another if you like, then click **Save & Connect** (`Ctrl+Enter`).
- **Cloud services with your own API key**: after choosing OpenAI, Claude, OpenRouter or Groq, click **Get a key** to open the service's key page, then paste the key into **API key** (`Ctrl+V`). It shows only as dots and is checked at once. On **Save & Connect** it's saved in Windows Credential Manager under the service's name (never in `settings.json`), and it's only ever sent to that service. With a key already saved, the card says so and offers **Remove saved key**. If no key is saved, LightLine uses the `OPENAI_API_KEY` environment variable (`ANTHROPIC_API_KEY` for Claude). **AI: Set API Key...** opens the same card with the keyboard in the key field, and **AI: Remove API Key** forgets the key. The panel says which service answers, because your questions and the code you include are sent there. A rejected key or a used-up quota gets a plain message.
- **Claude**: LightLine talks to Claude through Anthropic's own API, not a compatibility layer. Get a key at platform.claude.com. Chat answers use Claude's medium effort setting, and inline completions (`Alt+\`) use low effort so they come back quickly; Claude thinks before it answers, so the first words can take a few seconds. If Claude's safety checks decline a question, another Claude model is asked where Anthropic offers one, and the panel says so if every one declines.
- **Claude Code**: uses the `claude` program installed on your PC ([setup](https://docs.anthropic.com/en/docs/claude-code/setup)), with the account you signed in to it with; there's no API key to paste. Choosing it runs `claude --version` and `claude auth status` to check it's installed and signed in. If it isn't signed in, run `claude` once in a terminal and sign in. The model list is the one Claude Code offers your account, read from Claude Code itself (no question is sent): its short names such as **opus**, **fable**, **sonnet** and **haiku** (the latest of each) come first, then older versions by full name. Claude Code works in the open folder (or the active file's folder): it reads and searches files itself, and each step shows as a line under the answer: a dot (green done, amber running, red failed), the tool in bold (*Read*, *Search*, *Edit*, *Run*…) with what it was given, and under it what came of it, such as *12 lines*, *3 found* or *+1 −1*. An edit shows its first changed lines with their numbers; click them, or **Open diff**, to see everything the answer changed in that file beside the file now (**Esc** closes it). A command shows its last lines of output. For a longer job, Claude Code's task list shows at the top of the answer and updates as it works: done tasks ticked and struck through, the current one in bold. A follow-up continues the same conversation; **+** starts a new one. After 10 minutes without a question, LightLine stops the `claude` program to free its memory; the next question starts it again in the same conversation. An earlier chat opened from the clock list also continues its Claude Code conversation, and after a restart the empty panel offers **Continue "…"?** for the last one in the folder (Claude Code keeps conversations for 30 days). If Claude Code no longer has it, the question goes to a new conversation and a note under the answer says so. While Claude Code answers, **Enter** queues the next question (up to 5): each shows as a **Next:** row above the box and is sent when the answer before it ends; its **✕** takes it back, and **Esc** (Stop) puts the queued questions back in the box unsent. Under each answer, when you use Claude Code with an API key, the line with its steps and time also says what it cost. With a Claude subscription, the last answer's row shows how much of your limits is used instead, as a bar and a percentage for **Session** (the current five hours) and **Week**, when Claude Code reports it. A bar turns amber from 80% and red from 95%. The row under the question box holds Claude Code's controls:
  - **+** (`Ctrl+Shift+A`): attach files, mention a project file (`@`), add an image (Claude Code reads the picture), ask it to fix the problems in the current file, ask it to review your uncommitted changes, and switch **Web search and pages** on or off (`claudeCodeWeb`, off by default; when off, Claude Code's web searches and page fetches are refused).
  - **The edit mode** (`Shift+Tab` cycles it): **Ask before edits**, **Accept edits** (edits go in without asking), **Plan first** (reads and plans, changes nothing) and **Auto** (Claude Code decides what's safe). **Skip all questions** runs edits and commands without asking; it's offered only when `claudeCodeAllowSkipQuestions` is `true`. The mode changes at once, even during a conversation, and is kept in `claudeCodeMode`.
  - **Effort** and the **model**: the model menu starts with **Default**, which follows Claude Code's recommended model, then the models by name with Claude Code's descriptions; older ones are under **Older models**. Its last row sets the effort: **Auto** (Claude Code's choice), **Low**, **Medium**, **High**, **XHigh** or **Max** (`claudeCodeEffort`; **Left**/**Right** while the menu is open). A new effort applies from the next question; the conversation carries on. **Change provider…** at the bottom switches to another AI provider.
  - **/**: typing `/` at the start lists Claude Code's commands for the folder, including the project's and your skills, once Claude Code has started there. **Enter** runs one, **Tab** puts it in the box. `/clear` starts a new chat.
  - **The microphone** (`Ctrl+Shift+M`): starts Windows voice typing (the same as `Win+H`) for the question box.

  In **Ask before edits**, Claude Code asks before it edits a file or runs a command, on a card in its answer. An edit shows the change as a small diff: **Yes**, **Yes, Allow Edits in This Chat** (no more questions about edits until a new chat), **Open in Diff View** (the whole file before and after, with **Allow** and **Don't Allow** in its header) or **No** (Claude Code stops and asks what you want instead). If the file has unsaved changes in a tab, the card shows the change on your text and offers **Save and Allow**: LightLine saves your changes, then makes Claude Code's change in the tab (one `Ctrl+Z` undoes it) and saves again, so you're asked only once. If your unsaved changes are in the part Claude Code wants to change, the card offers **Save and Ask Again** instead: Claude Code reads the saved file again and asks once more. A command shows in full: **Yes**, **Yes, This Command in This Chat** or **No**. While the question box is empty, **Enter** picks the first button, **Esc** says no and **1**–**4** pick a button. Under an answer in which Claude Code changed files, **Undo these changes** puts them all back as they were before that answer (files it created are deleted). A file with unsaved edits in a tab is left alone; files over 2 MB, and more than 50 files in one answer, aren't kept. Your own Claude Code settings, such as commands you always allow, still apply. Inline completion (`Alt+\`) isn't available with Claude Code. What Claude Code reads is sent to Anthropic.
- **Cloud models**: Ollama models whose names end in `cloud` run on ollama.com, not your PC. LightLine never picks one for you, and warns you if you do.

---

## Extensions and themes

The Extensions panel (`Ctrl+Shift+X`) installs extensions from the [Zed extension registry](https://github.com/zed-industries/extensions) into `%APPDATA%\LightLine\extensions`. Five kinds work today.

**LightLine's list.** Extensions tested with LightLine are on its own list, [`registry/extensions.toml`](../registry/extensions.toml) in LightLine's repository, and carry a **LightLine** badge. Their name, kind and a description are shown before you install them, where an extension that isn't on the list says *Install to see whether LightLine supports it yet*. A copy of the list is built into LightLine, so it works offline. When the panel opens, LightLine also reads the latest list from GitHub, next to the Zed registry's, so newly tested extensions appear without updating LightLine. Anyone can propose an extension for the list with a pull request; [CONTRIBUTING.md](../CONTRIBUTING.md#proposing-an-extension-for-lightlines-list) says how.

**LightLine's own extensions** are made for LightLine and kept in one repository, [lightline-extensions](https://github.com/mehmoodulhaq570/lightline-extensions), each in its own folder:
- **LightLine Themes**: the **LightLine Daylight** (light) and **LightLine Contrast** (high contrast) color themes, made to match LightLine Midnight.
- **C and C++ Snippets**.

Installing one downloads only its folder, at the commit LightLine's list pins. The same goes for a Zed registry extension that is a folder of a larger repository, such as Zed's own `html`.

The panel lists **Installed** extensions, then **Recommended** ones from LightLine's list (LightLine Themes, C and C++ Snippets, PowerShell Snippets, Prettier, Material Icon Theme, Dracula, Catppuccin, One Dark Pro, typos, Python Snippets, React Snippets, JavaScript Snippets, TypeScript Snippets and TOML), then what's **In Use**: the formatter, the file icons and the color theme (click it to change the theme). The **All**, **Themes**, **Snippets**, **Languages** and **Checkers** chips filter the lists; they wrap onto a second row when the panel is narrow. **All** shows the recommended extensions; the others show every extension of that kind on LightLine's list. Typing in the search box searches LightLine's list and the whole Zed registry: matches on LightLine's list come first, under **LightLine list**, and the rest follow under **Zed registry**. Each extension has one button: **Install**; a green ✓ once installed, which becomes **Uninstall** when you point at it (**Turn Off** for Prettier); or **Update** when a newer version is out. Click a section's title to fold it. The **···** menu has Show Installed, Show Recommended, Check for Updates, Update All (when there are updates) and Open Extensions Folder.

**Updates.** When LightLine's list or the Zed registry has a newer version of an installed extension, its row shows the version you have and the new one (`0.9.0 → 1.0.0`) with an **Update** button. The **INSTALLED** header counts the updates, and with two or more its **Update all** takes them all, one after another. Only a new version number counts. After an update, the color theme in use is applied again in its new colors (if its variant is gone, LightLine Midnight is used and the status bar says so), icons and languages reload, snippets are read again and checkers restart. A language extension whose grammar is in use can't be replaced while LightLine runs: it keeps working as it was, and the status bar says to restart LightLine, then update it. LightLine looks for updates only when you open Extensions or choose **Check for Updates** (or the ⟳ in the panel's header), which downloads both lists again and says what it found; nothing is checked at startup or in the background. Installing or updating a Zed registry extension looks it up through GitHub's API, which allows 60 lookups an hour from one network; if they're used up, the status bar says how many minutes until you can try again. LightLine's own extensions and the lists don't count against it.

Zed extensions have no icons of their own, so LightLine makes one: an installed color theme shows a swatch of its colors, an icon theme its own folder icon, and a language its file icon. An extension that isn't installed, or a snippet pack, shows the first letters of its name on a color that's always the same for it.

Updates download and validate a staged copy before replacing an installed extension. A failed download, invalid manifest, malformed theme, missing icon asset or a grammar that doesn't build leaves the existing installation intact. If replacement fails, LightLine attempts to restore the previous copy; any backup it cannot restore is retained and its location is reported.

- **Color themes** recolor all of LightLine, dark or light, including the terminal. Installing one, such as **Dracula**, switches to it at once and it's remembered. Themes with several variants (Catppuccin Latte, Frappé, Macchiato, Mocha) offer each in **Preferences: Color Theme**. For a light theme made for LightLine, install **LightLine Themes** and pick **LightLine Daylight**; **LightLine Contrast** is its high-contrast sibling.
- **Icon themes** change file and folder icons; **Material Icon Theme** is the popular one. Without one, LightLine uses its built-in icons.
- **Snippet packs** add snippets for a language or a framework, such as **python-snippets**, **react-snippets** or **fastapi-snippets** (search the registry for "snippets"; it has about 50), or LightLine's own **C and C++ Snippets** (`main`, `for`, `struct`, `class`, include guards, and `malloc` and `fopen` with their error checks). Type the start of a snippet's prefix and press `Ctrl+Space`: the snippets whose prefix starts with what you typed are listed first, marked **~** with their description, ahead of the language server's suggestions (or alone in a file with no language server). `Enter` or `Tab` inserts one, and `Tab` then moves through its placeholders, as with a language server's snippets. A pack's file for a language, such as its `python.json`, is used in files of that language, including languages added by a language extension; a `snippets.json` file is used in every language. The status bar says how many snippets a pack added and for which languages. The snippets are read the first time you press `Ctrl+Space` in a file of that language, never at startup or while you type.
- **Languages** add languages LightLine doesn't know itself, such as Lua, Zig, TOML or Elixir. Installing one downloads the language's Tree-sitter grammar and builds it with the C compiler on your PC: the Visual Studio C++ Build Tools (found automatically, as Rust uses them), or `gcc` or `clang` on PATH. Without one, the install stops and says so. Building takes a few seconds; files of that language that are open change as soon as it finishes. The grammar is native code loaded into LightLine, like a grammar in Helix or Neovim, so install language extensions you trust. After removing one, restart LightLine to free its grammar file if a file of that language was open. From the extension, files of that language get:
  - **Colors** from its highlight rules.
  - **Comments**: `Ctrl+/` comments lines out with its comment marker (`-- ` for Lua, `# ` for TOML).
  - **Brackets and quotes**: the pairs it lists are closed as you type (before a space, the end of the line or one of the characters it lists, and not inside a string or comment when it says so), and are the ones matched and colored.
  - **Indentation**: Enter indents after its block openers (`{`, or `function` and `if ... then` in Lua), and typing `end` or `else` moves that line back out. Its own indent width, such as two spaces for Elixir, is used for what you type and for the indent guides. When the extension has indent rules for its syntax tree (`indents.scm`, as Elixir, Lua and Zig do), Enter also follows code over several lines: after `insert(user,` the next line goes one level in, and after the last argument's `)` it goes back to the call's level, even when the arguments are lined up further right.
  - **Code inside other code**: when the extension marks parts of a file as another language (`injections.scm`), those parts get that language's colors, such as the JavaScript in an HTML `<script>`. This needs a grammar for the embedded language: one built into LightLine (Rust, Python, C, JavaScript, TypeScript, JSON) or another installed extension, such as CSS for a `<style>`. Without one, the part keeps the file's own colors. Only colors change: symbols, indentation and the language server still follow the file's language.
  - **Symbols without a language server**: when the extension has an outline (`outline.scm`), `Ctrl+P` then `@` lists the file's modules, functions and other symbols from its syntax tree, such as `def place(user, items) · in Shop.Orders`, even when the language server isn't installed. A running language server's list is used instead when it has one.
  - **A place in the language picker**: click the language name in the status bar (or **Run: Choose the File's Language**) to color and edit a file with another name, such as `notes.txt` or a script without an extension, as one of these languages. The choice is remembered for that file; **Auto Detect** goes back to what its name says.
  - **Its language server.** Zed extensions download their servers with code LightLine doesn't run. LightLine keeps its own recipes instead (`registry/servers.toml`): the command of about 50 servers by the name the extension gives them, and for some, a tested download. It uses a server's command from your PATH first. The `languageServers` setting names the command for any other server, or for a language whose extension names none. The server then works like the built-in ones: errors as you type, completions, hover, go to definition, rename and the rest, as far as it supports them.

    **Downloading it for you.** When you install one of these languages and its server isn't on your PC, LightLine asks once, for example *Download taplo 0.10.0 now?*:

    | Language | Server | From |
    | --- | --- | --- |
    | TOML | taplo | GitHub release |
    | Lua | lua-language-server | GitHub release (x64 only) |
    | XML | lemminx | GitHub release (x64 only) |
    | Zig | zls | GitHub release |
    | LaTeX | texlab | GitHub release |
    | HTML | vscode-html-language-server | npm, needs Node.js |
    | Dockerfile | docker-langserver | npm, needs Node.js |
    | PHP | intelephense | npm, needs Node.js |
    | SCSS | some-sass-language-server | npm, needs Node.js |
    | Svelte | svelte-language-server | npm, needs Node.js |
    | Prisma | prisma-language-server | npm, needs Node.js |

    A GitHub download is that exact release, checked against the SHA-256 LightLine expects before it's unpacked. An npm server is installed with `npm ci --ignore-scripts` from a lockfile that pins every package and its hash, so you get exactly the versions LightLine was tested with, and no install scripts run. Either way it goes into `%APPDATA%\LightLine\tools\` (npm's download cache too), and nothing else on your PC changes. LightLine doesn't download Node.js: if an npm server needs it and it isn't installed, LightLine says so instead. **Not Now** leaves the language without its server; its row in Extensions then says *no taplo* with a **Set up** link that asks again, and the status bar says the same when a file of that language opens. Nothing is downloaded unless you choose Download.

- **Checkers** are extensions whose only part is a language server that checks files of many languages: the spell checkers **typos**, **codebook**, **harper** and **cspell**. A checker runs beside a file's own language server, or on its own in a file that has none, such as `notes.txt` or a Markdown file. Its problems are underlined and listed in Problems with the language server's; errors and warnings are also written after their line, while information (how typos reports misspellings) is only underlined. `Ctrl+.` on one of its problems offers its fixes, such as correcting `recieve` to `receive`. Like a language's server, LightLine starts a checker only when its command is on your PATH and downloads nothing:

  | Extension | Program | LightLine can download it | Or get it yourself |
  | --- | --- | --- | --- |
  | typos | `typos-lsp` | Yes, 0.1.58 (about 4 MB) | `typos-lsp.exe` from github.com/tekumara/typos-lsp/releases, or `cargo install typos-lsp` |
  | codebook | `codebook-lsp serve` | Yes, 0.4.0 (about 9 MB) | `codebook-lsp.exe` from github.com/blopker/codebook/releases, or `cargo install codebook-lsp` |
  | harper | `harper-ls --stdio` | Yes, 3.2.0 (about 14 MB; x64 only, no ARM64 build is published) | `harper-ls.exe` from github.com/Automattic/harper/releases, or `cargo install harper-ls --locked` |
  | cspell | `cspell-lsp --stdio` | No: it needs Node.js | `npm install -g @vlabo/cspell-lsp` |

  **Downloading it for you.** The first time you open a file a checker checks and its program isn't installed, LightLine asks: *Download typos-lsp 0.1.58 now?* Choose **Download** and it fetches that exact release from the program's official GitHub page, checks the file against the SHA-256 LightLine expects (a different file is refused before it's unpacked), and keeps just the `.exe` in `%APPDATA%\LightLine\tools\`. Nothing else on your PC changes, and nothing is downloaded unless you choose Download. The checker then starts in your open files. The same works for the emmet extension's server, from npm with Node.js. Uninstalling the extension asks whether to delete the program too. **Not Now** shows where to get it instead, and isn't asked again until LightLine restarts.

  **Getting it yourself**, without Cargo: download the zip for your PC (x86_64 or aarch64, `windows-msvc`) from the release page, unzip it, and either put the `.exe` in a folder on your PATH, or tell LightLine where it is in `settings.json`, for example `"languageServers": {"typos": "C:\\tools\\typos-lsp.exe"}`. Then reopen the file. A program on PATH or named there is used before one LightLine downloaded.

  A checker starts the first time a file it checks is shown, never at startup, and each keystroke only sends it the change.

Other kinds of extensions, such as debuggers or slash commands for AI, say they aren't supported yet rather than half-installing.

---

## Installing and uninstalling

Each release has a portable exe (`lightline.exe`, `lightline-arm64.exe`) and an installer (`lightline-setup.exe`, `lightline-setup-arm64.exe`). Both run the same program and use the same settings, history and chats in `%APPDATA%\LightLine`, so you can switch between them.

The installer:

- installs to `%LOCALAPPDATA%\Programs\LightLine` for your account, without admin rights. Its first page also offers to install for all users, in Program Files, which needs admin rights;
- adds LightLine to the Start menu and to **Settings → Apps**;
- offers three options: a desktop icon (off by default), **Open with LightLine** in Explorer's right-click menu for files, folders and folder backgrounds, and adding LightLine to PATH so `lightline` and `lightline <file or folder>` work in a terminal (open a new terminal after installing). On Windows 11 the right-click entry is under **Show more options**;
- updates an existing install when you run a newer installer. If LightLine is running, it asks you to close it first.

A folder given to LightLine (from the right-click menu or `lightline <folder>`) opens as the workspace; a file opens in a tab.

To uninstall, use **Settings → Apps → LightLine → Uninstall**. This removes the program, its shortcuts, the right-click entries and the PATH entry. It keeps your settings, history and chats in `%APPDATA%\LightLine`; delete that folder yourself if you want them gone.

Silent install, for scripts: `lightline-setup.exe /VERYSILENT /TASKS=contextmenu,addtopath`.

### Checking for updates

**Help → Check for Updates...** (or **Help: Check for Updates** in the Command Palette) asks GitHub for the latest release and tells you whether it's newer than yours. LightLine never checks on its own; this is the only time it asks. If this copy was installed with the setup wizard, the answer offers **Download and Install**: LightLine downloads `lightline-setup.exe` (or the ARM64 one) from that release, checks it against the release's `SHA256SUMS.txt`, and opens it so you confirm the update. A file that doesn't match is not used, and nothing opens. Portable and Scoop copies keep the release page or the `scoop update lightline` command.

If a newer version is out, the message says how to update the copy you have:

- installed with the installer: download the new `lightline-setup.exe` and run it. It updates in place and keeps your settings;
- the portable exe: download the new `lightline.exe` and replace the old one (the message shows where it is);
- installed with Scoop: run `scoop update lightline`;
- on Linux and macOS: it names the file to download (the AppImage, the `.tar.gz` or the `.dmg`) and what to do with it.

**Open Release Page** opens the release's page, with its downloads and what's new. LightLine doesn't download or replace anything itself.

## Verifying a download

Each release includes `SHA256SUMS.txt`. In PowerShell, in the folder you downloaded to, run:

```powershell
Get-FileHash .\lightline.exe -Algorithm SHA256
```

The result must match the `lightline.exe` line in `SHA256SUMS.txt` exactly. For the ARM64 build, the installer or a ZIP, run it with that file's name instead. If they differ, delete the download.

LightLine isn't code-signed yet, so the first time you run it, Windows SmartScreen may say **"Windows protected your PC"**. If the checksum matches, click **More info**, check that the app is `lightline.exe`, and click **Run anyway**. Don't turn SmartScreen off, and don't continue if Windows reports malware rather than an unrecognized app.

## Running on Linux with Wine

LightLine has a [native version for Linux](LINUX_MACOS.md), in preview, and that is the one to use. The Windows `lightline.exe` also runs under [Wine](https://www.winehq.org). This isn't officially supported. It was tried with LightLine v0.22.0 and Wine 9.0 on Ubuntu 24.04.

To try it on Ubuntu or Debian:

```bash
sudo dpkg --add-architecture i386
sudo apt update
sudo apt install wine64 wine32:i386
wine lightline.exe
```

LightLine keeps its settings and session in Wine's profile, under `~/.wine/drive_c/users/<you>/AppData/Roaming/LightLine`. Your Linux files are on drive `Z:`, so `/home/you/project` is `Z:\home\you\project`.

**What works:** opening a folder, the file tree, tabs and session restore, editing and code colors, typing accented letters and symbols, and the Command Palette.

**What doesn't:**

- **The terminal.** It starts PowerShell, which isn't there under Wine, so it closes right away.
- **Language servers, Git, formatters and running code.** LightLine looks for Windows programs on Wine's `PATH`, not the Linux ones you have installed. Without them, editing still works, with no completions or problems.

Not tried yet: the file dialogs and macOS (where Wine is available through CrossOver or community builds).
