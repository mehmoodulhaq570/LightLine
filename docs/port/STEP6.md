# Step 6 in detail: macOS

Follows [PLAN.md](PLAN.md), Step 6, and the choices in [STEP3.md](STEP3.md). Written without a Mac: everything here is right by reading and by compiling, and what CI has shown is in [PROGRESS.md](PROGRESS.md).

## Keys

One table says what a press is to LightLine: `platform/portable/mac_keys.rs`, with tests. `mac_text` in `src/keybindings.rs` writes shortcuts by the same rules. The handlers and `keybindings.json` keep their own words: what they call Ctrl is Command.

| Keys | What they do |
| --- | --- |
| Command + key | What Ctrl + key does elsewhere |
| Control + key | Goes to the shell in the terminal (Control+C, Control+D). Nothing in the editor |
| Control + `` ` ``, Tab, Space | As elsewhere: the terminal, the next tab, completions. With Command they are the system's |
| Option + a key that types | The character. Dead keys work through the input method |
| Control + Option + letter or sign | What Alt + it is elsewhere: word wrap (⌃⌥Z), Format Document (⌃⌥⇧F), the find box's toggles, opening a menu |
| Option + a key that types nothing | Alt, as elsewhere (⌥↩ is Replace All) |
| Command + arrows | Ends of the line and of the file |
| Option + arrows, Backspace, Delete | By words |
| Command + Backspace | To the start of the line, at every caret; in the find box all of it. In LightLine's other one-line boxes, what Ctrl + Backspace does there |
| Option + Command + F | Replace: Command+H hides LightLine |
| Control + click | The right button |

- **Why not Option for LightLine's Alt shortcuts,** as VS Code has it: ⌥Z is `ż` and ⇧⌥O is `Ó` on a Polish keyboard, and `@`, `{` and `|` are Option keys on German and French ones.
- **`keybindings.json` names the keys that are pressed:** `cmd+left` is Command+Left, and Option+Left, which does what Ctrl+Left does elsewhere, isn't it. What the menu bar and macOS take (⌘Q, ⌘H, ⌘M, Command+comma, Command+backtick) can't be bound.
- **In the terminal** Command is LightLine's: ⌘C copies and ⌘V pastes, and those that move or edit in the document do nothing. Command and Option with the arrows and Backspace send what bash, zsh and fish move and delete with, as Terminal does (`shell_text`).
- **Option alone does nothing.** Elsewhere it underlines the menus' letters; here it would do so at every `@`.
- **A held key repeats** (`ApplePressAndHoldEnabled` is off for LightLine), instead of offering accents, which winit couldn't take.
- **The Alt key's place in `Modifiers`:** `ctrl` is the key of LightLine's shortcuts and `control` the Control key. On Windows and Linux they are the same key.

## Window

- **The title bar** gets its shape from `Win::title_bar`: room for the system's three buttons at the left, and whether LightLine draws its own. In full screen there is no such room.
- **Clicks there are LightLine's.** macOS moves a window by the part of its title bar that lies over a view that isn't opaque. `mouseDownCanMoveWindow` is added to winit's view and says no; LightLine's own code moves the window. A double click does what is chosen in System Settings.
- **The menu bar** is made after the first paint: LightLine (About, Settings, Hide, Quit) and Window. File, Edit and the others stay in LightLine's title bar. Quit asks "Save changes?". Quit from the Dock and a logout don't ask: the work is kept and offered back.
- **An Edit menu is there only while a file dialog is.** Its text fields take ⌘C and ⌘V from a menu and nowhere else. For LightLine's window those keys come as keys, in order with what is typed.
- **Files opened in Finder** come to `application:openFiles:`. winit registers an application delegate without it and refuses another one, so the method is added to its class.
- **objc2, not muda:** it is in the tree already, through winit, rfd and arboard. A menu is about 150 lines; muda would bring crates of its own and do no part of the rest above.

## Bundle and signing

- `installer/macos/package.py` makes `LightLine.app` in a `.dmg`, one for Apple Silicon and one for Intel. One for both would be twice the size.
- **macOS 11 and later:** Rust's standard library needs that on Apple Silicon. `try_package.py` compares it with the program.
- LightLine is offered under Open With for text, source code and folders, and takes nothing over from the program that opens them now.
- **Signed "ad hoc":** macOS warns who downloads it, and it has to be allowed in System Settings, Privacy & Security.
- **Signing with a certificate** is a job of its own in `build.yml` (`macos-signed`), for `main` only and off until the repository variable `MACOS_SIGNING_ENABLED` is `true`. It signs what the other job packed, so nothing that builds runs where the secrets are; they belong in the environment `macos-signing`. What to set up is written there. The hardened runtime that Apple asks for would refuse the grammars LightLine builds for language extensions, so `entitlements.plist` allows them.
- **LightLine answers for its terminal:** when a program in it wants the microphone, the camera, contacts, calendars, the local network or another application, macOS asks in LightLine's name, with the texts in `Info.plist`. Without a text it refuses.
- The bundle's identifier is `io.github.mehmoodulhaq570.lightline`. It can be changed until the first release, and not after.

## What CI checks, and what it can't

A runner lets no script type or look at the screen. A debug build takes orders from a pipe instead (`platform/portable/check.rs`): keys and clicks are made as AppKit's own events and go through the menu bar, the input method and winit as real ones do. Pictures are the frames LightLine hands to the system. `tools/mac_check.py` drives it; `installer/macos/try_package.py` starts the bundles through the system.

Not proven by that, so for a real Mac:

- That macOS makes those events from a real keyboard: other layouts, dead keys, input methods, holding a key.
- What is on the screen: the three buttons over the title bar and whether they sit well in it, the menu bar, sharpness on a Retina screen (the runner's scale is 1), moving between screens.
- Moving the window by its title bar. The double click and full screen are tried, and only noted.
- File dialogs, and ⌘C and ⌘V in them. Notifications and permissions (Desktop, Documents, the Keychain).
- Speed on a big Retina window. The frames are IOSurfaces of LightLine's own (`platform/portable/mac_screen.rs`), and only what changed is copied into them: `softbuffer` made a new picture of the whole window for every blink of the caret.
- That Apple accepts the signature: there is no account yet.

## Known gaps

- The system's three buttons are placed for a title bar of 28 points; LightLine's has 35, and its zoom doesn't move them.
- ⌘G is Go to Line, as Ctrl+G is elsewhere. Most Mac programs find the next match with it.
- Text that comes without being composed is lost: the emoji picker (Control+Command+Space) and dictation. winit hands on only what follows marked text.
- F11 (Step Into) and Control+Space (completions) are macOS' own by default: Show Desktop, and the next input source when there are two. They reach LightLine once they are turned off in System Settings, or bind others in `keybindings.json`.
- ⌘Q does nothing while a system file dialog is up. Close that first.
- Shortcuts in the User Guide are the Windows ones (Step 7).
