"""Pixel check: does a change alter what LightLine draws on Windows?

usage: python -I tools/screenshot_check.py OUT_DIR REPO base=EXE head=EXE

Both exes must be debug builds (they answer SHOT_MESSAGE, WM_APP+95, see
scroll_blit.rs). Each runs on a hidden desktop with the same profile and
workspace, at the same window size; the same views are captured from the
backbuffer after a full redraw and compared pixel by pixel. The base exe
runs twice, so a view that differs between two runs of the same build is
reported as unstable rather than blamed on the change.

Exit status: 0 when every view matches, 1 when the head build draws
something differently (PNGs of both and of the difference are written to
OUT_DIR), 2 when the check itself couldn't run. A base build without the
hook (older than this script) gives 0 with a note.
"""
import ctypes as C, json, os, shutil, struct, sys, tempfile, time, zlib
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
    (u.SendMessageW, C.c_ssize_t, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (u.GetWindowThreadProcessId, W.DWORD, [W.HWND, C.POINTER(W.DWORD)]),
    (u.IsWindowVisible, W.BOOL, [W.HWND]),
    (u.GetClassNameW, C.c_int, [W.HWND, W.LPWSTR, C.c_int]),
    (u.GetUpdateRect, W.BOOL, [W.HWND, C.c_void_p, W.BOOL]),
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

SHOT_MESSAGE = 0x8000 + 95
SCROLL_CHECK_MESSAGE = 0x8000 + 97  # scroll_blit.rs: pixels a wheel scroll left stale
WIDTH, HEIGHT = 1400, 900

DESK = u.CreateDesktopW("llshots", None, None, 0, 0x10000000, None)
assert DESK and u.SetThreadDesktop(DESK), C.get_last_error()

# The views, in order. Each step: keys to send (vk, ctrl, shift) or text,
# then a pause for anything that settles.
VIEWS = [
    ("start", []),
    ("end-of-file", [("key", 0x23, True, False)]),  # Ctrl+End
    ("palette", [("key", 0x24, True, False), ("key", ord("P"), True, True)]),  # Ctrl+Home, Ctrl+Shift+P
    ("find", [("key", 0x1B, False, False), ("key", ord("F"), True, False), ("text", "fn ")]),  # Esc, Ctrl+F
    ("markdown-tab", [("key", 0x1B, False, False), ("key", 0x09, True, False)]),  # Esc, Ctrl+Tab
]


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

    u.EnumDesktopWindows(DESK, ENUM(visit), 0)
    return found


def main_window(pid):
    return next((h for h, name in windows(pid) if name == "LightLineWindow"), None)


def key(hwnd, vk, ctrl, shift):
    state = (C.c_ubyte * 256)()
    if ctrl:
        state[0x11] = state[0xA2] = 0x80
    if shift:
        state[0x10] = state[0xA0] = 0x80
    me, ui = k.GetCurrentThreadId(), u.GetWindowThreadProcessId(hwnd, None)
    u.AttachThreadInput(me, ui, True)
    u.SetKeyboardState(state)
    u.SendMessageW(hwnd, 0x100, vk, 0)  # WM_KEYDOWN
    u.SendMessageW(hwnd, 0x101, vk, 0xC0000000)  # WM_KEYUP
    u.SetKeyboardState((C.c_ubyte * 256)())
    u.AttachThreadInput(me, ui, False)


def workspace(repo, root):
    ws, profile = os.path.join(root, "ws"), os.path.join(root, "appdata")
    os.makedirs(os.path.join(ws, "src"))
    os.makedirs(os.path.join(profile, "LightLine"))
    with open(os.path.join(repo, "src", "workflow.rs"), encoding="utf-8") as f:
        code = f.read()
    rust = os.path.join(ws, "src", "lib.rs")
    with open(rust, "w", encoding="utf-8", newline="\n") as f:
        f.write(code)
    markdown = os.path.join(ws, "README.md")
    with open(os.path.join(repo, "README.md"), encoding="utf-8") as f:
        readme = f.read()
    with open(markdown, "w", encoding="utf-8", newline="\n") as f:
        f.write(readme)
    with open(os.path.join(profile, "LightLine", "session.json"), "w") as f:
        json.dump({"root": ws, "active": 0, "tabs": [{"path": rust}, {"path": markdown}]}, f)
    return ws, profile


def capture(exe, repo, out_prefix):
    """Runs exe and writes out_prefix.<n>.raw per view. Returns the views
    written, or None when the build has no SHOT_MESSAGE hook."""
    root = tempfile.mkdtemp(prefix="llshot-")
    ws, profile = workspace(repo, root)
    env = dict(os.environ, APPDATA=profile, LIGHTLINE_SHOT_PATH=out_prefix,
               LIGHTLINE_SCROLL_CHECK_LOG=out_prefix + ".scrolllog")
    block = "".join("%s=%s\0" % item for item in env.items()) + "\0"
    si, pi = SI(cb=C.sizeof(SI), desktop="llshots"), PI()
    started = time.perf_counter()
    assert k.CreateProcessW(exe, None, None, None, False, 0x400, C.create_unicode_buffer(block),
                            ws, C.byref(si), C.byref(pi)), C.get_last_error()
    try:
        while not main_window(pi.pid):
            assert time.perf_counter() - started < 60, "no window"
            time.sleep(0.01)
        hwnd = main_window(pi.pid)
        u.SetWindowPos(hwnd, None, 0, 0, WIDTH, HEIGHT, 0x0014)  # SWP_NOZORDER | SWP_NOACTIVATE
        time.sleep(3)  # restore, syntax colors and the first paints settle
        assert not any("Dialog" in name for _, name in windows(pi.pid)), "a dialog opened"
        written = []
        for number, (name, steps) in enumerate(VIEWS):
            for step in steps:
                if step[0] == "key":
                    key(hwnd, *step[1:])
                else:
                    for ch in step[1]:
                        u.SendMessageW(hwnd, 0x102, ord(ch), 1)  # WM_CHAR
                time.sleep(0.3)
            # Shot until two in a row match, so a status message that is
            # still coming or going (a language server starting) settles.
            path, previous = "%s.%d.raw" % (out_prefix, number), None
            for _ in range(8):
                time.sleep(1)
                answer = u.SendMessageW(hwnd, SHOT_MESSAGE, number, 0)
                if answer == 0 and number == 0:
                    return None  # an older build: the message isn't handled
                assert answer > 0, "SHOT_MESSAGE failed for %s" % name
                with open(path, "rb") as f:
                    shot = f.read()
                if shot == previous:
                    break
                previous = shot
            written.append(name)
        # Wheel scrolling moves rows inside the backbuffer instead of
        # redrawing them; after a few notches each way nothing may differ
        # from a full redraw.
        key(hwnd, 0x1B, False, False)  # Esc
        key(hwnd, 0x09, True, False)  # Ctrl+Tab, back to the Rust file
        key(hwnd, 0x24, True, False)  # Ctrl+Home
        time.sleep(1)  # the tab switch's crossfade finishes first
        stale = []
        for delta in (-120, -120, -120, 120, -360, 240):
            u.SendMessageW(hwnd, 0x020A, (delta & 0xFFFF) << 16, (450 << 16) | 700)  # WM_MOUSEWHEEL
            time.sleep(0.3)
            stale.append(u.SendMessageW(hwnd, SCROLL_CHECK_MESSAGE, 0, 0))
            if stale[-1] and os.path.exists(out_prefix + ".scrolllog"):
                with open(out_prefix + ".scrolllog") as f:
                    print("%s: notch %d left %d stale px: %s" % (os.path.basename(out_prefix), len(stale),
                                                                stale[-1], f.read()), flush=True)
        with open(out_prefix + ".scroll", "w") as f:
            f.write(" ".join(map(str, stale)))
        return written
    finally:
        k.TerminateProcess(pi.process, 0)
        k.WaitForSingleObject(pi.process, 5000)
        k.CloseHandle(pi.process)
        time.sleep(1)
        shutil.rmtree(root, ignore_errors=True)


def load(path):
    with open(path, "rb") as f:
        data = f.read()
    width, height = struct.unpack("<II", data[:8])
    return width, height, data[8:]


def png(path, width, height, bgrx):
    rows = b"".join(b"\0" + bytes(
        c for i in range(y * width * 4, (y + 1) * width * 4, 4) for c in (bgrx[i + 2], bgrx[i + 1], bgrx[i]))
        for y in range(height))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))


def differing(a, b):
    """Count of pixels whose colour differs, ignoring the unused byte, and the
    bounding box of where they are."""
    count, box = 0, None
    width = a[0]
    if a[2] == b[2]:
        return 0, None
    for i in range(0, min(len(a[2]), len(b[2])), 4):
        if a[2][i:i + 3] != b[2][i:i + 3]:
            count += 1
            x, y = (i // 4) % width, (i // 4) // width
            box = (x, y, x, y) if box is None else (min(box[0], x), min(box[1], y), max(box[2], x), max(box[3], y))
    return count, box


def main():
    out, repo = sys.argv[1], sys.argv[2]
    exes = dict(arg.split("=", 1) for arg in sys.argv[3:])
    os.makedirs(out, exist_ok=True)
    runs = {}
    for name, exe in [("base", exes["base"]), ("head", exes["head"]), ("base-again", exes["base"])]:
        views = capture(exe, repo, os.path.join(out, name))
        if views is None:
            print("%s has no screenshot hook (built before SHOT_MESSAGE existed): nothing to compare." % name)
            return 0
        runs[name] = views
    lines = ["| View | Pixels changed by this PR | Stable between two base runs |", "| --- | ---: | --- |"]
    changed = unstable = 0
    for number, view in enumerate(runs["base"]):
        base = load(os.path.join(out, "base.%d.raw" % number))
        head = load(os.path.join(out, "head.%d.raw" % number))
        again = load(os.path.join(out, "base-again.%d.raw" % number))
        noise, noise_box = differing(base, again)
        if base[:2] != head[:2]:
            count, box = base[0] * base[1], (0, 0, base[0], base[1])
        else:
            count, box = differing(base, head)
        stable = "yes" if noise == 0 else "**no** (%d px in %s)" % (noise, noise_box)
        lines.append("| %s | %s | %s |" % (view, count if count == 0 else "**%d** in %s" % (count, box), stable))
        unstable += noise > 0
        if count and noise == 0:
            changed += 1
        if count or noise:
            png(os.path.join(out, "%s-base.png" % view), base[0], base[1], base[2])
            png(os.path.join(out, "%s-head.png" % view), head[0], head[1], head[2])
        if noise:
            png(os.path.join(out, "%s-base-again.png" % view), again[0], again[1], again[2])
    scroll = {name: open(os.path.join(out, name + ".scroll")).read() for name in runs}
    lines.append("")
    lines.append("Wheel scroll check (stale pixels after each notch; the PR may not leave more than the base): base %s, PR %s"
                 % (scroll["base"], scroll["head"]))
    # Judged against the base: a PR mustn't leave more stale pixels than
    # the code it changes (a count both builds share predates the PR).
    scroll_bad = any(int(h) > int(b) for h, b in zip(scroll["head"].split(), scroll["base"].split()))
    report = "\n".join(lines)
    print(report)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("### Screenshot check (Windows)\n\n" + report + "\n")
    if unstable:
        print("Some views differ between two runs of the same build: the check can't judge them.")
        return 2
    if scroll_bad:
        print("Wheel scrolling left more stale pixels than the base build does.")
    return 1 if changed or scroll_bad else 0


if __name__ == "__main__":
    sys.exit(main())
