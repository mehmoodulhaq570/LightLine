"""Pixel check: does a change alter what LightLine draws on Windows?

usage: python -I tools/screenshot_check.py OUT_DIR REPO base=EXE head=EXE

Both exes must be debug builds: they answer SHOT_MESSAGE (WM_APP+95,
scroll_blit.rs) with their backbuffer after a full redraw, and a dialog
answers it with itself (dialog.rs). The views are in `groups`. Each group is
one LightLine on a hidden desktop of its own, with its own profile and
workspace; groups run side by side, and the builds of one group run one
after the other in the same folder, so every path on screen is the same.

What would differ between two runs is fixed or turned off: animations, the
caret, file and commit dates, Git's configuration and identity, PATH (so no
language server starts), recent folders, the shells' text, the Welcome
page's start time. Nothing is shot after a fixed delay: see `Run.settle`.

- The base exe runs twice. A view that differs between the two is unstable:
  its group runs once more (the report says so), and if it still differs it
  is reported as unstable rather than blamed on the change.
- A view the PR's build draws differently is drawn by it once more: if that
  differs again from the first time, it is unstable too.
- A view may need a debug hook that the base build doesn't have yet
  (screenshot.rs, HOOKS). It is listed as not compared, and the PR's build
  draws it twice to show that it is stable.
- After each wheel notch and mouse drag, the pixels left stale (that differ
  from a full redraw) are counted; the PR may not leave more than the base.

OUT_DIR/views gets the PR's picture of every view, OUT_DIR both builds'
pictures of the views that differ.

Exit status: 0 when every compared view matches, 1 when the head build draws
something differently, 2 when the check couldn't judge (a view is unstable,
or a build didn't answer). A base build without SHOT_MESSAGE gives 0 with a
note.
"""
import collections, concurrent.futures, ctypes as C, hashlib, json, os, shutil, stat, struct, subprocess, sys
import tempfile, threading, time, traceback, zlib
from ctypes import wintypes as W

u = C.WinDLL("user32", use_last_error=True)
k = C.WinDLL("kernel32", use_last_error=True)
u.SetProcessDpiAwarenessContext.argtypes = [C.c_void_p]
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))


class SI(C.Structure):
    _fields_ = [("cb", W.DWORD), ("r", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR),
                ("x", W.DWORD * 7), ("flags", W.DWORD), ("show", W.WORD), ("cb2", W.WORD),
                ("r2", C.c_void_p), ("h", W.HANDLE * 3)]


class PI(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


ENUM = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
for f, res, args in [
    (u.CreateDesktopW, W.HANDLE, [W.LPCWSTR, W.LPCWSTR, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]),
    (u.SetThreadDesktop, W.BOOL, [W.HANDLE]),
    (u.EnumDesktopWindows, W.BOOL, [W.HANDLE, ENUM, W.LPARAM]),
    (u.SendMessageTimeoutW, C.c_ssize_t, [W.HWND, W.UINT, W.WPARAM, W.LPARAM, W.UINT, W.UINT,
                                          C.POINTER(C.c_ssize_t)]),
    (u.PostMessageW, W.BOOL, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (u.GetWindowThreadProcessId, W.DWORD, [W.HWND, C.POINTER(W.DWORD)]),
    (u.IsWindowVisible, W.BOOL, [W.HWND]),
    (u.GetClassNameW, C.c_int, [W.HWND, W.LPWSTR, C.c_int]),
    (u.GetClientRect, W.BOOL, [W.HWND, C.POINTER(W.RECT)]),
    (u.AttachThreadInput, W.BOOL, [W.DWORD, W.DWORD, W.BOOL]),
    (u.SetKeyboardState, W.BOOL, [C.c_void_p]),
    (u.SetWindowPos, W.BOOL, [W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, W.UINT]),
    (k.CreateProcessW, W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD,
                                C.c_void_p, W.LPCWSTR, C.POINTER(SI), C.POINTER(PI)]),
    (k.TerminateProcess, W.BOOL, [W.HANDLE, W.UINT]),
    (k.WaitForSingleObject, W.DWORD, [W.HANDLE, W.DWORD]),
    (k.CloseHandle, W.BOOL, [W.HANDLE]),
    (k.GetCurrentThreadId, W.DWORD, []),
]:
    f.restype, f.argtypes = res, args

SETUP_MESSAGE = 0x8000 + 94  # screenshot.rs, with one of these:
ASK_HOOKS, SHOW_TERMINALS, SETTLE, SHOW_MESSAGE, MARK, ASK_MARKS = range(6)
SHOT_MESSAGE = 0x8000 + 95
SCROLL_CHECK_MESSAGE = 0x8000 + 97  # scroll_blit.rs: pixels that differ from a full redraw
HOVER_TEST_MESSAGE = 0x8000 + 98  # hot.rs: a mouse move that Windows doesn't end at once
MAIN, DIALOG = "LightLineWindow", "LightLineDialog"
# It fits a runner's screen, 1024x768: Windows cuts a larger window to that,
# or, when told not to, may never repaint the part outside it.
WIDTH, HEIGHT = 1000, 700
# How long a status bar message shows, 5 s (App::fresh_status), and a bit.
MESSAGE_LIFE = 5.6
ESC, TAB, ENTER, HOME, END, DOWN, BACKSLASH, COMMA = 0x1B, 0x09, 0x0D, 0x24, 0x23, 0x28, 0xDC, 0xBC


# ---------------------------------------------------------------------------
# The views
# ---------------------------------------------------------------------------
# A view is its name, the steps that lead to it from the view before, the
# hooks it needs (HOOKS in screenshot.rs; 0: any build with SHOT_MESSAGE), the
# window that is shot, and whether it is fleeting: shot at once, before what
# it shows goes. Skipping a view skips its steps, so views that need no hook
# must not rely on ones that do.
#
# Steps: see `Run.do_step`. Positions are pixels in the 1000x700 window at
# 100%: the rail ends at x 48 and the side panel at 335; the title bar at
# y 35, the tabs (180 wide) at 70, the breadcrumbs at 92; the bottom panel
# starts at y 468 and the status bar at 678; split in two, the editor's
# panes meet at x 667.
View = collections.namedtuple("View", "name steps hooks window fleeting", defaults=(0, MAIN, False))
Group = collections.namedtuple("Group", "name fixture views after env", defaults=((), {}))


def key(vk, ctrl=False, shift=False):
    return ("key", vk, ctrl, shift)


def ctrl(letter):
    return key(ord(letter) if isinstance(letter, str) else letter, True)


def ctrl_shift(letter):
    return key(ord(letter), True, True)


def command(name):
    """Runs a Command Palette command by typing its name."""
    return [ctrl_shift("P"), ("text", name), key(ENTER)]


def drag(*points):
    """Presses at the first point and moves through the rest, still holding."""
    return [("down",) + points[0]] + [("move",) + point for point in points[1:]]


def click(x, y):
    return [("down", x, y), ("up", x, y)]


RAIL_AI = (24, 347)  # the rail's sixth button
OUTPUT_TAB = (478, 485)  # the bottom panel's second tab


def groups():
    return [
        Group("editor", code_workspace, [
            View("start", []),
            View("end-of-file", [ctrl(END)]),
            View("palette", [ctrl(HOME), ctrl_shift("P")]),
            View("find", [key(ESC), ctrl("F"), ("text", "fn ")]),
            View("markdown-tab", [key(ESC), ctrl(TAB)]),
            View("status-message", [("setup", SHOW_MESSAGE)], 1, fleeting=True),
        ], after=(
            # Wheel scrolling moves rows inside the backbuffer instead of
            # redrawing them; after a few notches each way nothing may
            # differ from a full redraw. The tab switch's crossfade ends first.
            [key(ESC), ctrl(TAB), ctrl(HOME), ("settle",)]
            + [step for delta in (-120, -120, -120, 120, -360, 240)
               for step in (("wheel", 700, 450, delta), ("stale",))]
        )),
        # Under 1168 px the page is one column and has no "Started in" pill,
        # which only builds with the hook hold still. The wide page is larger
        # than the screen, but nothing on it changes after its first frame,
        # which is drawn whole into a new backbuffer.
        Group("welcome", welcome_profile, [
            View("welcome-narrow", []),
            View("welcome-hover", [("hover", 24, 107)]),
            View("welcome", [("hover", 600, 690), ("size", 1400, 900)], 1),
        ]),
        Group("dialog", code_workspace, [
            View("dialog", [("text", "x"), ctrl("W")], 1, DIALOG),
            View("dialog-second-button", [("dialog-key", TAB)], 1, DIALOG),
            View("dialog-cancelled", [("dialog-key", ESC)], 1),
        ]),
        Group("images", image_workspace, [
            View("image", []),
            View("image-scaled", [ctrl(TAB)]),
            View("markdown-preview", [ctrl(TAB), ctrl_shift("V")]),
        ]),
        Group("panels", code_workspace, [
            View("settings", [ctrl(COMMA)]),
            View("settings-scrolled", [("wheel", 180, 500, -1200)]),
            View("ai-setup", click(*RAIL_AI)),
        ]),
        Group("ai", chat_workspace, [
            View("ai-chats", command("show earlier")),
            View("ai-chat", [key(ENTER)]),
            View("ai-new-chat", command("new chat")),
        ]),
        Group("terminal", code_workspace, [
            View("problems", [ctrl_shift("M")]),
            View("debug-console", [ctrl_shift("Y")]),
            View("output-empty", click(*OUTPUT_TAB)),
            View("terminal", [("setup", SHOW_TERMINALS)], 1),
            View("output-ended", click(*OUTPUT_TAB), 1),
        ]),
        Group("git", git_workspace, [
            View("source-control", [ctrl_shift("G")]),
            # Past the staged change and the deleted file, to shapes.rs.
            View("diff", [key(DOWN), key(DOWN), key(DOWN), key(ENTER)]),
            # Past the new file and the stash, to the newest commit.
            View("commit-files", [key(ESC), key(DOWN), key(DOWN), key(DOWN), key(ENTER)]),
        ]),
        # What a user's mouse sends, posted, so the message loop's own work
        # after each message runs too. The drags are shot while still held.
        Group("mouse", code_workspace, [
            # Once the text has its colors: arriving during the count, they
            # would look like stale pixels.
            View("drag-select", [("settle",)] + drag((450, 180), (520, 220), (700, 330), (760, 420))
                 + [("stale",)]),
            View("drag-divider", [("up", 760, 420), ctrl(BACKSLASH)]
                 + drag((667, 400), (700, 400), (760, 400), (800, 400)) + [("stale",)]),
            View("drag-tab", [("up", 800, 400), ctrl(BACKSLASH)]
                 + drag((420, 50), (440, 50), (560, 50), (640, 50)) + [("stale",)]),
            View("hover-close", [("up", 640, 50), ("hover", 977, 17), ("stale",)]),
            # Over the rail's buttons first, then off them.
            View("drag-side-panel", [("move", 24, 110), ("move", 24, 160), ("move", 700, 500), ("stale",)]
                 + drag((335, 500), (380, 500), (430, 500)) + [("stale",)]),
        ], after=[("up", 430, 500), ("stale",)]),
        Group("scale-150", code_workspace, [
            View("start-150", [], 1),
            View("find-150", [ctrl("F"), ("text", "fn ")], 1),
            View("settings-150", [key(ESC), ctrl(COMMA)], 1),
            View("dialog-150", [("text", "x"), ctrl("W")], 1, DIALOG),
            View("terminal-150", [("dialog-key", ESC), ("setup", SHOW_TERMINALS)], 1),
        ], env={"LIGHTLINE_SHOT_DPI": "144"}),
    ]


# ---------------------------------------------------------------------------
# Profiles and workspaces
# ---------------------------------------------------------------------------
# Each makes what one LightLine starts with under `root` and returns its
# workspace folder: the same names, text and dates every time.

def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(text if isinstance(text, bytes) else text.encode("utf-8"))
    return path


def read(*path):
    with open(os.path.join(*path), encoding="utf-8") as f:
        return f.read()


def profile(root, tabs=(), **settings):
    ws = os.path.join(root, "ws")
    os.makedirs(ws, exist_ok=True)
    data = os.path.join(root, "appdata", "LightLine")
    write(os.path.join(data, "settings.json"), json.dumps(dict({"animations": False}, **settings)))
    if tabs:
        session = {"root": ws, "active": 0, "tabs": [{"path": tab} for tab in tabs]}
        write(os.path.join(data, "session.json"), json.dumps(session))
    return ws


def code_workspace(repo, root, **settings):
    ws = os.path.join(root, "ws")
    code = write(os.path.join(ws, "src", "lib.rs"), read(repo, "src", "workflow.rs"))
    markdown = write(os.path.join(ws, "README.md"), read(repo, "README.md"))
    return profile(root, [code, markdown], **settings)


def welcome_profile(repo, root):
    """No session, and three recent folders last changed at different times.
    Their ages are far from where the text would change."""
    now, folders = time.time(), []
    for name, days in [("weather-station", 0.23), ("recipes", 2.5), ("tiny-shop", 24.5)]:
        folder = os.path.join(root, "projects", name)
        os.makedirs(folder)
        os.utime(folder, (now - days * 86400,) * 2)
        folders.append(folder)
    write(os.path.join(root, "appdata", "LightLine", "recent-workspaces.txt"), "\n".join(folders))
    return profile(root)


SVG = """<svg xmlns="http://www.w3.org/2000/svg" width="220" height="60">
<rect width="220" height="60" rx="12" fill="#4f46d2"/><circle cx="32" cy="30" r="16" fill="#34d399"/>
<text x="62" y="37" font-family="Arial" font-size="20" fill="#ffffff">drawing.svg</text></svg>
"""

PICTURES = """# Pictures

A picture with see-through parts ![icon](icon.png) in a line of text.

![A drawing](drawing.svg)

| Name | Size |
| --- | ---: |
| `icon.png` | 96 x 64 |
| `photo.png` | 1600 x 1100 |

> A quote with **bold**, *italic* and a [link](https://example.com).

1. First
2. Second
   - [x] done
   - [ ] not yet

```rust
fn main() {
    println!("hello");
}
```

![A photo](photo.png)
"""


def image_workspace(repo, root):
    ws = os.path.join(root, "ws")
    # An icon with soft, see-through edges, smaller than the pane.
    rows = [bytes(c for x in range(96) for c in (x * 2, y * 3, 200, max(0, 255 - 6 * abs(x - 48))))
            for y in range(64)]
    icon = write(os.path.join(ws, "icon.png"), encode_png(96, 64, rows, 6))
    # A photo larger than the pane, which is drawn scaled down.
    rows = [bytes(c for x in range(1600) for c in (x * 255 // 1600, y * 255 // 1100, (x ^ y) & 255))
            for y in range(1100)]
    photo = write(os.path.join(ws, "photo.png"), encode_png(1600, 1100, rows, 2))
    write(os.path.join(ws, "drawing.svg"), SVG)
    return profile(root, [icon, photo, write(os.path.join(ws, "pictures.md"), PICTURES)])


ANSWER = """`area` multiplies the sides, so a **negative** side gives a negative area.

- Check the sides first
- Or take `u32`

```rust
pub fn area(width: u32, height: u32) -> u32 {
    width * height
}
```

That's the whole change."""


def chat_workspace(repo, root):
    """A model is chosen (nothing asks it anything) and two chats are kept."""
    ws = code_workspace(repo, root, aiModel="llama3.2:3b")
    title, updated = "Why can the area be negative?", 1704884400000  # 10 January 2024
    chats = [{"id": str(updated), "title": title, "updated": updated, "claude": False},
             {"id": "1704280000000", "title": "Name this function", "updated": 1704280000000, "claude": False}]
    chat = {"format": 1, "title": title, "updated": updated, "entries": [
        {"role": "user", "text": title, "prompt": title, "chips": [
            {"path": os.path.join(ws, "src", "lib.rs"), "label": "lib.rs", "warn": False}]},
        {"role": "assistant", "text": ANSWER, "model": "llama3.2:3b", "tookMs": 14000, "steps": [
            {"summary": "Searched for \"area\"", "kind": "search", "error": False, "at": 0},
            {"summary": "Read src/lib.rs", "kind": "read", "error": False, "at": 0}]},
        {"role": "user", "text": "And if it's zero?", "prompt": "And if it's zero?"},
        {"role": "assistant", "text": "", "model": "llama3.2:3b", "error": "The model stopped answering."}]}
    for spelling in (ws, "\\\\?\\" + ws):  # canonicalize() gives the second
        folder = os.path.join(root, "appdata", "LightLine", "chats", chat_folder(spelling))
        write(os.path.join(folder, "index.json"), json.dumps({"format": 1, "chats": chats}))
        write(os.path.join(folder, "%d.json" % updated), json.dumps(chat))
    return ws


def chat_folder(workspace):
    """chat_store::workspace_dir: FNV-1a of the lowercase path."""
    value = 0xCBF29CE484222325
    for byte in workspace.replace("/", "\\").lower().rstrip("\\").encode("utf-8"):
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return "%016x" % value


SHAPES = """//! Shapes and their sizes.

/// A rectangle.
pub struct Rectangle {
    pub width: i32,
    pub height: i32,
}

impl Rectangle {
    pub fn area(&self) -> i32 {
        self.width * self.height
    }

    pub fn is_square(&self) -> bool {
        self.width == self.height
    }

    pub fn grown(&self, by: i32) -> Self {
        Self {
            width: self.width + by,
            height: self.height + by,
        }
    }
}
"""
IS_SQUARE = """    pub fn is_square(&self) -> bool {
        self.width == self.height
    }

"""


def git_workspace(repo, root):
    """Three commits, the last one not pushed, a tag, a stash, and staged,
    changed, deleted and new files. Dates and names are fixed, so the commit
    ids are too."""
    ws = profile(root)
    env = dict(environment(root), GIT_AUTHOR_NAME="Sam Doe", GIT_AUTHOR_EMAIL="sam@example.com",
               GIT_COMMITTER_NAME="Sam Doe", GIT_COMMITTER_EMAIL="sam@example.com")
    program = shutil.which("git")
    if not program:
        raise RuntimeError("Git isn't installed")

    def git(*args, date="2024-01-10T12:00:00+00:00"):
        subprocess.run([program, *args], cwd=ws, check=True, stdout=subprocess.DEVNULL,
                       env=dict(env, GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date))

    def path(*parts):
        return os.path.join(ws, *parts)

    git("init", "--quiet", "--initial-branch=main")
    shapes = write(path("src", "shapes.rs"), SHAPES.replace(IS_SQUARE, ""))
    write(path("notes.txt"), "Shapes to add: circle, triangle\n")
    write(path("config.toml"), "[shapes]\nround = false\n")
    git("add", ".")
    git("commit", "--quiet", "-m", "Add the rectangle")
    write(shapes, SHAPES)
    git("commit", "--quiet", "-am", "Say whether a rectangle is a square", date="2024-02-02T12:00:00+00:00")
    git("tag", "v0.1.0")
    # Pushed up to here, to a server nothing contacts.
    git("update-ref", "refs/remotes/origin/main", "HEAD")
    for name, value in [("remote.origin.url", "https://example.invalid/shapes.git"),
                        ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
                        ("branch.main.remote", "origin"), ("branch.main.merge", "refs/heads/main")]:
        git("config", name, value)
    write(path("README.md"), "# Shapes\n\nRectangles, for now.\n")
    git("add", ".")
    git("commit", "--quiet", "-m", "Add a readme", date="2024-03-05T12:00:00+00:00")
    write(path("README.md"), "# Shapes\n")
    git("stash", "push", "--quiet", "-m", "A shorter readme", date="2024-03-06T12:00:00+00:00")
    write(path("config.toml"), "[shapes]\nround = true\nradius = 4\n")
    git("add", "config.toml")
    os.remove(path("notes.txt"))
    write(shapes, SHAPES.replace("self.width * self.height", "self.width.saturating_mul(self.height)")
          .replace("//! Shapes and their sizes.\n\n", "")
          .replace("            height: self.height + by,\n",
                   "            // Both sides grow alike.\n            height: self.height + by,\n"))
    write(path("todo.txt"), "circle\ntriangle\n")
    return profile(root, [shapes])


def environment(root):
    """The environment LightLine (and Git in `git_workspace`) runs with:
    nothing of the runner's own that could show."""
    env = {name: value for name, value in os.environ.items()
           if not name.upper().startswith(("GIT_", "LIGHTLINE_")) and not name.upper().endswith("_API_KEY")
           and name.upper() != "PATH"}
    config = write(os.path.join(root, "gitconfig"), "[safe]\n\tdirectory = *\n[gc]\n\tauto = 0\n")
    system = os.environ.get("SystemRoot", r"C:\Windows")
    git = os.path.dirname(shutil.which("git") or "")
    env.update(APPDATA=os.path.join(root, "appdata"), GIT_CONFIG_GLOBAL=config, GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0",
               # Git, and nothing else a runner has: rustup's rust-analyzer
               # answered, a moment after the start, that it isn't installed.
               PATH=os.pathsep.join(part for part in (git, os.path.join(system, "System32"), system) if part))
    return env


# ---------------------------------------------------------------------------
# Driving LightLine
# ---------------------------------------------------------------------------

here = threading.local()  # .desktop, .desktop_name: this thread's hidden desktop
desktop_numbers = iter(range(1000))


def own_desktop():
    """Gives this thread a hidden desktop, so the windows of one group can't
    take the focus from another's."""
    here.desktop_name = "llshots%d" % next(desktop_numbers)
    here.desktop = u.CreateDesktopW(here.desktop_name, None, None, 0, 0x10000000, None)
    if not here.desktop or not u.SetThreadDesktop(here.desktop):
        print("No hidden desktop %s: error %d" % (here.desktop_name, C.get_last_error()), flush=True)
        raise OSError("no hidden desktop")


def windows(pid):
    found = []

    def visit(hwnd, _):
        owner = W.DWORD()
        u.GetWindowThreadProcessId(hwnd, C.byref(owner))
        if owner.value == pid and u.IsWindowVisible(hwnd):
            name = C.create_unicode_buffer(64)
            u.GetClassNameW(hwnd, name, 64)
            found.append((hwnd, name.value))
        return True

    u.EnumDesktopWindows(here.desktop, ENUM(visit), 0)
    return found


def send(hwnd, message, wparam=0, lparam=0):
    answer = C.c_ssize_t()
    if not u.SendMessageTimeoutW(hwnd, message, wparam, lparam, 0, 60000, C.byref(answer)):
        raise RuntimeError("no answer to message %#x: LightLine hangs or has closed" % message)
    return answer.value


def at(x, y):
    return (y << 16) | x


def press(hwnd, vk, ctrl, shift):
    state = (C.c_ubyte * 256)()
    if ctrl:
        state[0x11] = state[0xA2] = 0x80
    if shift:
        state[0x10] = state[0xA0] = 0x80
    me, ui = k.GetCurrentThreadId(), u.GetWindowThreadProcessId(hwnd, None)
    u.AttachThreadInput(me, ui, True)
    u.SetKeyboardState(state)
    send(hwnd, 0x100, vk)  # WM_KEYDOWN
    if vk != ESC:  # which may have closed the window (a dialog's)
        send(hwnd, 0x101, vk, 0xC0000000)  # WM_KEYUP
    u.SetKeyboardState((C.c_ubyte * 256)())
    u.AttachThreadInput(me, ui, False)


class Run:
    """One running LightLine."""

    def __init__(self, exe, ws, env, out_prefix):
        self.prefix, self.stale, self.held, self.marks = out_prefix, [], False, 0
        block = "".join("%s=%s\0" % item for item in env.items()) + "\0"
        si, self.pi = SI(cb=C.sizeof(SI), desktop=here.desktop_name), PI()
        if not k.CreateProcessW(exe, None, None, None, False, 0x400, C.create_unicode_buffer(block),
                                ws, C.byref(si), C.byref(self.pi)):
            raise OSError("%s doesn't start: error %d" % (exe, C.get_last_error()))
        try:
            self.main = self.window(MAIN, 60)
            # Until its first session is open the window drops messages. Two
            # answers in a row: one can be handled just before that starts.
            self.has_shots, answers, until = True, 0, time.monotonic() + 30
            while answers < 2:
                answers = answers + 1 if send(self.main, SHOT_MESSAGE, 99) > 0 else 0
                if time.monotonic() > until:
                    self.has_shots = False
                    break
                time.sleep(0.3)
            # A build that doesn't know a message answers 0.
            self.hooks = send(self.main, SETUP_MESSAGE, ASK_HOOKS)
        except BaseException:
            self.close()
            raise

    def window(self, name, seconds):
        """The visible window of class `name`, waiting for it to open."""
        until = time.monotonic() + seconds
        while True:
            for hwnd, found in windows(self.pi.pid):
                if found == name:
                    return hwnd
            if time.monotonic() > until:
                raise RuntimeError("no %s window" % name)
            time.sleep(0.02)

    def resize(self, width, height):
        # SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING. Without the
        # last, Windows asks how large the window may be, which is as large
        # as the screen (WM_GETMINMAXINFO).
        u.SetWindowPos(self.main, None, 0, 0, width, height, 0x0414)
        rect = W.RECT()
        u.GetClientRect(self.main, C.byref(rect))
        if (rect.right, rect.bottom) != (width, height):
            raise RuntimeError("the window is %dx%d, not %dx%d" % (rect.right, rect.bottom, width, height))

    def post(self, message, wparam, x, y):
        """Posts a mouse message and waits until it was handled: a sent
        message, such as the next key, would overtake it."""
        u.PostMessageW(self.main, message, wparam, at(x, y))
        if not self.hooks:
            time.sleep(0.4)  # nothing to ask
            return
        u.PostMessageW(self.main, SETUP_MESSAGE, MARK, 0)
        self.marks += 1
        until = time.monotonic() + 30
        while send(self.main, SETUP_MESSAGE, ASK_MARKS) < self.marks:
            if time.monotonic() > until:
                raise RuntimeError("a posted mouse message wasn't handled")
            time.sleep(0.02)

    def wait_for_answer(self):
        """After a dialog closes, until the main window has its answer: it
        handles nothing else before that."""
        until = time.monotonic() + 30
        while not send(self.main, SETUP_MESSAGE, ASK_HOOKS):
            if time.monotonic() > until:
                raise RuntimeError("the dialog's answer never came")
            time.sleep(0.02)

    def do_step(self, step):
        kind, args = step[0], step[1:]
        if kind == "key":  # vk, ctrl, shift
            press(self.main, *args)
        elif kind == "dialog-key":  # vk
            press(self.window(DIALOG, 10), args[0], False, False)
            if args[0] == ESC:
                self.wait_for_answer()
        elif kind == "text":
            for ch in args[0]:
                send(self.main, 0x102, ord(ch), 1)  # WM_CHAR
        elif kind == "down":  # x, y: presses the left button
            self.held = True
            self.post(0x201, 1, *args)
        elif kind == "move":
            self.post(0x200, int(self.held), *args)
        elif kind == "up":
            self.held = False
            self.post(0x202, 0, *args)
        elif kind == "hover":
            send(self.main, HOVER_TEST_MESSAGE, 0, at(*args))
        elif kind == "wheel":  # x, y, delta
            send(self.main, 0x20A, (args[2] & 0xFFFF) << 16, at(*args[:2]))
        elif kind == "size":
            self.resize(*args)
        elif kind == "setup":
            if send(self.main, SETUP_MESSAGE, args[0]) != 1:
                raise RuntimeError("SETUP_MESSAGE %d failed" % args[0])
        elif kind == "settle":
            self.settle(98)
        elif kind == "stale":  # counts the pixels that differ from a full redraw
            self.stale.append(send(self.main, SCROLL_CHECK_MESSAGE))
            log = self.prefix + ".scrolllog"
            if self.stale[-1] and os.path.exists(log):
                print("%s: check %d found %d stale px: %s"
                      % (os.path.basename(self.prefix), len(self.stale), self.stale[-1], read(log)), flush=True)
        else:
            raise ValueError(kind)

    def shot(self, number, window=MAIN):
        if send(self.window(window, 10), SHOT_MESSAGE, number) <= 0:
            raise RuntimeError("SHOT_MESSAGE failed")
        with open("%s.%d.raw" % (self.prefix, number), "rb") as f:
            return f.read()

    def settle(self, number, window=MAIN):
        """Shoots until the picture is final: until LightLine says nothing is
        still coming (SETTLE, which also drops the status bar's message) and
        a second's shots are the same, which covers its short timers. A build
        without that hook can't be asked, so its shots must be the same for
        longer than a status message shows: one that is up would go
        meanwhile. (Two equal shots a second apart weren't enough: a message
        could be in both and gone a second later.) Gives up after a minute;
        the comparison between runs then tells."""
        ask = self.hooks and window == MAIN
        needed = 1.0 if self.hooks else MESSAGE_LIFE
        started = since = time.monotonic()
        previous = None
        while True:
            busy = ask and send(self.main, SETUP_MESSAGE, SETTLE)
            taken = time.monotonic()
            shot = self.shot(number, window)
            if busy or shot != previous:
                since, previous = taken, shot
            elif taken - since >= needed:
                return
            if taken - started > 60:
                print("%s: shot %d never settled" % (os.path.basename(self.prefix), number), flush=True)
                return
            time.sleep(0.3 if self.hooks else 0.8)

    def shoot(self, view, number):
        if view.fleeting:
            self.settle(number)
        for step in view.steps:
            self.do_step(step)
        if view.window == MAIN and DIALOG in [name for _, name in windows(self.pi.pid)]:
            raise RuntimeError("%s: a dialog opened" % view.name)
        if view.fleeting:
            self.shot(number)
        else:
            self.settle(number, view.window)

    def close(self):
        k.TerminateProcess(self.pi.process, 0)
        k.WaitForSingleObject(self.pi.process, 10000)
        k.CloseHandle(self.pi.process)
        k.CloseHandle(self.pi.thread)


def remove(folder):
    """Deletes `folder`: Git's files are read-only, and a program that was
    just ended can hold one a moment longer."""
    for _ in range(50):
        for parent, _, names in os.walk(folder):
            for name in names:
                try:
                    os.chmod(os.path.join(parent, name), stat.S_IWRITE | stat.S_IREAD)
                except OSError:
                    pass
        shutil.rmtree(folder, ignore_errors=True)
        if not os.path.exists(folder):
            return
        time.sleep(0.2)
    raise RuntimeError("could not delete %s" % folder)


def hooks_of(exe, root):
    """How many of the views' hooks the build has; None without SHOT_MESSAGE."""
    ws, prefix = profile(root), os.path.join(root, "probe")
    run = Run(exe, ws, dict(environment(root), LIGHTLINE_SHOT_PATH=prefix), prefix)
    try:
        return run.hooks if run.has_shots else None
    finally:
        run.close()
        remove(root)


def capture(group, exe, repo, root, out_prefix, hooks):
    """Runs `exe` through the group's views that need at most `hooks`, and
    returns ({view: its shot's path}, [stale pixels at each check])."""
    ws = group.fixture(repo, root)
    env = dict(environment(root), LIGHTLINE_SHOT_PATH=out_prefix,
               LIGHTLINE_SCROLL_CHECK_LOG=out_prefix + ".scrolllog", **group.env)
    try:
        run = Run(exe, ws, env, out_prefix)
        try:
            run.resize(WIDTH, HEIGHT)
            send(run.main, 0x007)  # WM_SETFOCUS: focused, whatever the desktop made of it
            shots = {}
            for number, view in enumerate(group.views):
                if view.hooks <= hooks:
                    run.shoot(view, number)
                    shots[view.name] = "%s.%d.raw" % (out_prefix, number)
            for step in group.after:
                run.do_step(step)
            return shots, run.stale
        finally:
            run.close()
    except (OSError, RuntimeError) as error:
        raise RuntimeError("%s: %s" % (os.path.basename(out_prefix), error)) from error
    finally:
        remove(root)


# ---------------------------------------------------------------------------
# Comparing
# ---------------------------------------------------------------------------

def load(path):
    """Width, height and the RGB bytes of a shot."""
    with open(path, "rb") as f:
        data = f.read()
    width, height = struct.unpack("<II", data[:8])
    rgb = bytearray(width * height * 3)
    for channel in range(3):
        rgb[channel::3] = data[8 + 2 - channel::4]
    return width, height, bytes(rgb)


def encode_png(width, height, rows, kind):
    def chunk(name, body):
        return struct.pack(">I", len(body)) + name + body + struct.pack(">I", zlib.crc32(name + body))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, kind, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(b"\0" + row for row in rows), 6)) + chunk(b"IEND", b""))


def save_png(path, shot):
    width, height, rgb = shot
    write(path, encode_png(width, height, (rgb[i:i + width * 3] for i in range(0, len(rgb), width * 3)), 2))


def differing(a, b):
    """Count of pixels whose color differs, and the box around them."""
    if a[:2] != b[:2]:
        return a[0] * a[1], (0, 0, a[0], a[1])
    if a[2] == b[2]:
        return 0, None
    width, count, box = a[0], 0, None
    for y in range(a[1]):
        start = y * width * 3
        row, other = a[2][start:start + width * 3], b[2][start:start + width * 3]
        if row == other:
            continue
        xs = [x for x in range(width) if row[x * 3:x * 3 + 3] != other[x * 3:x * 3 + 3]]
        count += len(xs)
        box = ((xs[0], y, xs[-1], y) if box is None
               else (min(box[0], xs[0]), box[1], max(box[2], xs[-1]), y))
    return count, box


# `changed` and `noise` are (pixels, box); `compared` is False for a view one
# of the builds has no hook for.
Result = collections.namedtuple("Result", "view changed noise compared")
SAME = (0, None)


def check_group(group, exes, hooks, repo, root, out):
    """Runs one group. Returns its results, its stale counts as (base, head),
    and a note, if any."""
    common = min(hooks.values())

    def run(build, name, limit):
        return capture(group, exes[build], repo, os.path.join(root, group.name),
                       os.path.join(out, "%s-%s" % (group.name, name)), limit)

    def compare(before, after):
        return {view: differing(load(before[view]), load(after[view])) for view in before}

    def picture(view, build, shot):
        save_png(os.path.join(out, "%s-%s.png" % (view, build)), shot)

    results, stale, note = [], None, None
    if any(view.hooks <= common for view in group.views):
        for attempt in (1, 2):
            base, base_stale = run("base", "base", common)
            head, head_stale = run("head", "head", common)
            again, again_stale = run("base", "base-again", common)
            noise, changed = compare(base, again), compare(base, head)
            if any(changed[view][0] and not noise[view][0] for view in base):
                # Is it the change, or a view that is only sometimes the same?
                for view, found in compare(head, run("head", "head-again", common)[0]).items():
                    if found[0] and not noise[view][0]:
                        noise[view] = found
            unsteady = [view for view in base if noise[view][0]]
            if not unsteady:
                break
            if attempt == 1:
                note = "%s ran again: %s" % (group.name, ", ".join(
                    "%s differed between two runs of one build (%d px in %s)" % ((view,) + noise[view])
                    for view in unsteady))
                print(note, flush=True)
        # The PR may not leave more stale pixels than the code it changes (a
        # count both builds share predates the PR).
        stale = [max(pair) for pair in zip(base_stale, again_stale)], head_stale
        for view in base:
            results.append(Result(view, changed[view], noise[view], True))
            shot = load(head[view])
            save_png(os.path.join(out, "views", view + ".png"), shot)
            if changed[view][0] or noise[view][0]:
                picture(view, "base", load(base[view]))
                picture(view, "head", shot)
                picture(view, "base-again", load(again[view]))
    # Views only the PR's build can show: drawn twice, to see they're steady.
    new = [view.name for view in group.views if common < view.hooks <= hooks["head"]]
    if new:
        first, second = (run("head", name, hooks["head"])[0] for name in ("new", "new-again"))
        for view in new:
            one, two = load(first[view]), load(second[view])
            results.append(Result(view, SAME, differing(one, two), False))
            save_png(os.path.join(out, "views", view + ".png"), one)
            if results[-1].noise[0]:
                picture(view, "head", one)
                picture(view, "head-again", two)
    # Views only the base can show: the PR took a hook away.
    results += [Result(view.name, SAME, SAME, False) for view in group.views if view.hooks > hooks["head"]]
    return results, stale, note


def lookalikes(folder):
    """Groups of views whose pictures are the same. Each view is there to show
    something of its own, so this means a key or a click did nothing: in both
    builds alike, where comparing them can't tell."""
    seen = collections.defaultdict(list)
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        with open(os.path.join(folder, name), "rb") as f:
            seen[hashlib.sha256(f.read()).digest()].append(name.removesuffix(".png"))
    return [names for names in seen.values() if len(names) > 1]


def table(results, hooks):
    lines = ["| View | Pixels changed by this PR | Stable between two runs of one build |", "| --- | ---: | --- |"]
    lacking = "the base build" if hooks["base"] < hooks["head"] else "the PR's build"
    for result in results:
        if not result.compared:
            changed = "not compared: %s has no hook for it" % lacking
        else:
            changed = "**%d** in %s" % result.changed if result.changed[0] else "0"
        stable = "**no** (%d px in %s)" % result.noise if result.noise[0] else "yes"
        if not result.compared and lacking != "the base build":
            stable = "not run"
        lines.append("| %s | %s | %s |" % (result.view, changed, stable))
    return lines


def main():
    out, repo = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    exes = {name: os.path.abspath(exe) for name, exe in (arg.split("=", 1) for arg in sys.argv[3:])}
    os.makedirs(out, exist_ok=True)
    started = time.monotonic()
    # As canonicalize() spells it: paths on screen and the chats' folder.
    root = os.path.realpath(tempfile.mkdtemp(prefix="llshot-"))
    plan = groups()
    try:
        with concurrent.futures.ThreadPoolExecutor(len(plan), initializer=own_desktop) as pool:
            probes = {name: pool.submit(hooks_of, exe, os.path.join(root, "probe-" + name))
                      for name, exe in exes.items()}
            hooks = {name: probe.result() for name, probe in probes.items()}
            for name in hooks:
                if hooks[name] is None:
                    print("%s has no screenshot hook (built before SHOT_MESSAGE existed): nothing to compare." % name)
                    return 0
            jobs = [pool.submit(check_group, group, exes, hooks, repo, root, out) for group in plan]
            done = [job.result() for job in jobs]
    finally:
        shutil.rmtree(root, ignore_errors=True)

    results = [result for found, _, _ in done for result in found]
    lines = table(results, hooks) + [""]
    stale_bad = False
    for group, (_, stale, _) in zip(plan, done):
        if stale and stale[1]:
            lines.append("Stale pixels in %s after each %s (the PR may not leave more than the base): base %s, PR %s\n"
                         % (group.name, "wheel notch" if group.name == "editor" else "step",
                            " ".join(map(str, stale[0])), " ".join(map(str, stale[1]))))
            stale_bad |= any(head > base for base, head in zip(*stale))
    lines += [note + "\n" for _, _, note in done if note]
    report = "\n".join(lines)
    print(report)
    print("%d views in %d s" % (len(results), time.monotonic() - started))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("### Screenshot check (Windows)\n\n" + report + "\n")
    same = lookalikes(os.path.join(out, "views"))
    for names in same:
        print("These views look the same, so a step in the script did nothing: " + ", ".join(names))
    unstable = any(result.noise[0] for result in results)
    if unstable:
        print("Some views differ between two runs of the same build: the check can't judge them.")
    if stale_bad:
        print("Scrolling or dragging left more stale pixels than the base build does.")
    if stale_bad or any(result.changed[0] and not result.noise[0] for result in results):
        return 1
    return 2 if unstable or same else 0


if __name__ == "__main__":
    try:
        status = main()
    except Exception:
        traceback.print_exc()
        print("The check couldn't run.")
        status = 2
    sys.exit(status)
