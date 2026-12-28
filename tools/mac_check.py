#!/usr/bin/env python3
"""Runs LightLine on macOS and checks that it works, as linux_check.py does on
Linux (docs/port/STEP6.md): it opens a folder, types, saves, scrolls, opens its
menus and dialogs, has a terminal, sleeps when idle, and keeps unsaved work
when it's ended.

    python3 -I tools/mac_check.py <debug build of lightline> <output folder>

A runner lets no script type or look at the screen, so a debug build takes
orders from a pipe (src/windows_app/platform/portable/check.rs, which says what
that doesn't prove). Every step leaves a picture in the output folder. With
LIGHTLINE_PRINT_SHOTS set they are printed too (base64, for a log)."""

import base64
import ctypes
import errno
import glob
import json
import os
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import zlib

CODE = """// A small file with a bit of everything.
use std::collections::HashMap;

/// Counts how often each word comes up.
fn count(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}
""" + "".join("\nfn line_%d() -> usize {\n    %d // \u00e4\u00f6\u00fc \u65e5\u672c\u8a9e \u05e9\u05dc\u05d5\u05dd\n}\n" % (n, n)
              for n in range(60))

# The keys of a US keyboard: macOS' code, and what they type without and with
# Shift.
KEYS = {}
for row, codes in (("asdfghzxcv", (0, 1, 2, 3, 5, 4, 6, 7, 8, 9)), ("bqweryt", (11, 12, 13, 14, 15, 16, 17)),
                   ("ouiplj", (31, 32, 34, 35, 37, 38)), ("knm", (40, 45, 46))):
    for letter, code in zip(row, codes):
        KEYS[letter] = (code, letter, letter.upper())
for plain, shifted, code in (("1", "!", 18), ("2", "@", 19), ("3", "#", 20), ("4", "$", 21), ("6", "^", 22),
                             ("5", "%", 23), ("=", "+", 24), ("9", "(", 25), ("7", "&", 26), ("-", "_", 27),
                             ("8", "*", 28), ("0", ")", 29), ("]", "}", 30), ("[", "{", 33), ("'", '"', 39),
                             (";", ":", 41), ("\\", "|", 42), (",", "<", 43), ("/", "?", 44), (".", ">", 47),
                             ("`", "~", 50), (" ", " ", 49)):
    KEYS[plain] = (code, plain, shifted)
TYPED = {text: (code, plain, held) for code, plain, shifted in KEYS.values()
         for text, held in ((shifted, ["shift"]), (plain, []))}
NAMED = {"return": (36, "\r"), "tab": (48, "\t"), "backspace": (51, "\x7f"), "escape": (53, "\x1b"),
         "left": (123, "\uf702"), "delete": (117, "\uf728"), "right": (124, "\uf703"), "down": (125, "\uf701"), "up": (126, "\uf700")}


class Failed(Exception):
    pass


class Run:
    def __init__(self, exe, out):
        self.exe, self.out = exe, out
        self.root = os.path.realpath(tempfile.mkdtemp(prefix="lightline-check-"))
        self.folder = os.path.join(self.root, "project")
        self.file = os.path.join(self.folder, "main.rs")
        os.makedirs(self.folder)
        with open(self.file, "w", encoding="utf-8") as f:
            f.write(CODE)
        with open(os.path.join(self.folder, "README.md"), "w") as f:
            f.write("# Project\n\nSome *text*.\n")
        own = os.path.join(self.root, "Library", "Application Support", "LightLine")
        os.makedirs(own)
        with open(os.path.join(own, "session.json"), "w") as f:
            json.dump({"root": self.folder, "active": 0, "tabs": [{"path": self.file}]}, f)
        # Without one zsh asks a new user questions.
        open(os.path.join(self.root, ".zshrc"), "w").close()
        self.pipe = os.path.join(self.root, "orders")
        os.mkfifo(self.pipe)
        self.env = dict(os.environ, HOME=self.root, SHELL="/bin/zsh", RUST_BACKTRACE="1",
                        LIGHTLINE_CHECK_PIPE=self.pipe)
        for editor in ("EDITOR", "VISUAL"):  # zsh takes its keys from them
            self.env.pop(editor, None)
        self.program = self.orders = None
        self.answers = 0
        self.pictures = {}
        self.log = open(os.path.join(self.out, "log.txt"), "a")

    def start(self):
        started = time.monotonic()
        self.program = subprocess.Popen([self.exe], env=self.env, stdout=self.log, stderr=self.log)
        while True:
            self.alive()
            try:
                self.orders = os.open(self.pipe, os.O_WRONLY | os.O_NONBLOCK)
                break
            except OSError as error:
                if error.errno != errno.ENXIO or time.monotonic() - started > 30:
                    raise Failed("LightLine doesn't take orders: %s" % error)
            time.sleep(0.02)
        os.set_blocking(self.orders, True)
        state = self.state()
        print("a window after %.0f ms: %s" % ((time.monotonic() - started) * 1000, json.dumps(state)), flush=True)
        time.sleep(1.5)

    def alive(self):
        if self.program.poll() is not None:
            self.log.flush()
            with open(self.log.name) as f:
                raise Failed("LightLine ended by itself (%s):\n%s" % (self.program.returncode, f.read()[-4000:]))

    def order(self, do, **more):
        self.alive()
        try:
            os.write(self.orders, (json.dumps(dict(more, do=do)) + "\n").encode())
        except BrokenPipeError:
            self.alive()
            raise Failed("LightLine takes no more orders")

    def ask(self, do):
        """An order that is answered with a file."""
        self.answers += 1
        path = os.path.join(self.root, "answer-%d" % self.answers)
        self.order(do, path=path)
        until = time.monotonic() + 20
        while not os.path.exists(path):
            self.alive()
            if time.monotonic() > until:
                raise Failed("no answer to %s" % do)
            time.sleep(0.02)
        with open(path, "rb") as f:
            answer = f.read()
        os.remove(path)
        return answer

    def state(self):
        return json.loads(self.ask("state"))

    def key(self, code, held, text, plain):
        self.order("key", code=code, held=held, text=text, plain=plain)
        time.sleep(0.03)

    def keys(self, *names):
        """"cmd+shift+p", "option+left"."""
        for name in names:
            *held, key = name.split("+")
            if key in NAMED:
                code, text = NAMED[key]
                arrow = ["fn"] if text >= "\uf700" else []
                self.key(code, held + arrow, text, text)
            else:
                code, plain, shifted = KEYS[key]
                plain = shifted if "shift" in held else plain
                self.key(code, held, chr(ord(key) & 31) if "control" in held and key.isalpha() else plain, plain)
        time.sleep(0.4)

    def type(self, text):
        for letter in text:
            code, plain, held = TYPED[letter]
            self.key(code, held, letter, letter)
        time.sleep(0.4)

    def mouse(self, x, y, *kinds, held=()):
        self.order("mouse", x=x, y=y, kinds=["move", *kinds], held=list(held))
        time.sleep(0.4)

    def click(self, x, y):
        self.mouse(x, y, "down", "up")

    def stop(self):
        """Ends LightLine as the system does."""
        self.program.send_signal(signal.SIGTERM)
        try:
            return self.program.wait(10)
        except subprocess.TimeoutExpired:
            raise Failed("LightLine didn't end within 10 s of the signal")
        finally:
            os.close(self.orders)
            self.orders = None

    def shot(self, name):
        data = self.ask("shot")
        width, height = struct.unpack_from("<II", data)
        pixels = memoryview(data)[8:].cast("I")
        self.pictures[name] = pixels
        colors = save(os.path.join(self.out, name + ".png"), width, height, pixels)
        print("shot %s: %dx%d, %d colors" % (name, width, height, colors), flush=True)
        printed(name, os.path.join(self.out, name + ".png"))
        if colors < 8:
            raise Failed("%s: the picture is empty (%d colors)" % (name, colors))

    def differing(self, before, after):
        a, b = self.pictures[before], self.pictures[after]
        if len(a) != len(b):
            return max(len(a), len(b))
        return sum(x != y for x, y in zip(a, b))

    def changed(self, before, after):
        """Fails unless enough of the picture changed to be more than the
        caret: a step that did nothing would otherwise go unnoticed."""
        differing = self.differing(before, after)
        if differing < 2000:
            wrong("%s looks like %s: %d pixels differ" % (after, before, differing))
        else:
            print("ok: %s differs from %s" % (after, before), flush=True)

    def first_line(self):
        with open(self.file, encoding="utf-8") as f:
            return f.readline().rstrip("\n")

    def read_soon(self, name, seconds=5):
        """What a command in the terminal wrote into a file of the project."""
        path = os.path.join(self.folder, name)
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            try:
                with open(path) as f:
                    text = f.read().strip()
                if text:
                    return text
            except OSError:
                pass
            time.sleep(0.1)
        return None

    def used(self):
        """Milliseconds of CPU and wakeups since it started."""
        class Usage(ctypes.Structure):
            _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [
                (name, ctypes.c_uint64) for name in
                ("user", "system", "idle_wakeups", "interrupt_wakeups", "pageins", "wired", "resident",
                 "footprint", "started", "ended")]

        class Timebase(ctypes.Structure):
            _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]

        usage, base = Usage(), Timebase()
        system = ctypes.CDLL("/usr/lib/libSystem.dylib")
        system.mach_timebase_info(ctypes.byref(base))
        if system.proc_pid_rusage(self.program.pid, 0, ctypes.byref(usage)) != 0:
            raise Failed("macOS doesn't say what LightLine uses")
        return ((usage.user + usage.system) * base.numer / base.denom / 1e6,
                usage.idle_wakeups + usage.interrupt_wakeups)

    def end(self):
        if self.program and self.program.poll() is None:
            self.program.kill()
            self.program.wait()
        if self.orders is not None:
            os.close(self.orders)
        shutil.rmtree(self.root, ignore_errors=True)


def save(path, width, height, pixels):
    """Writes a PNG with the 256 commonest colors, which is small enough for a
    log. Answers how many colors there were."""
    counts = {}
    for pixel in pixels:
        counts[pixel] = counts.get(pixel, 0) + 1
    palette = sorted(counts, key=counts.get, reverse=True)[:256]
    parts = [((color >> 16) & 255, (color >> 8) & 255, color & 255) for color in palette]
    index = {color: n for n, color in enumerate(palette)}
    for color in counts:
        if color not in index:
            r, g, b = (color >> 16) & 255, (color >> 8) & 255, color & 255
            index[color] = min(range(len(parts)), key=lambda n: (parts[n][0] - r) ** 2 + (parts[n][1] - g) ** 2
                               + (parts[n][2] - b) ** 2)
    rows = b"".join(b"\0" + bytes(index[pixel] for pixel in pixels[y * width:(y + 1) * width])
                    for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 3, 0, 0, 0))
                + chunk(b"PLTE", b"".join(bytes(part) for part in parts))
                + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))
    return len(counts)


def printed(name, path):
    if os.environ.get("LIGHTLINE_PRINT_SHOTS"):
        with open(path, "rb") as f:
            print("PNG %s %s" % (name, base64.b64encode(f.read()).decode()), flush=True)


def screen(out, name):
    """The screen itself, with macOS' own menu bar and window buttons, if the
    runner lets us. Not needed to pass."""
    path = os.path.join(out, name + ".png")
    try:
        subprocess.run(["screencapture", "-x", path], timeout=20, check=True)
        subprocess.run(["sips", "-Z", "1000", path], timeout=20, check=True, stdout=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError) as error:
        print("note: no picture of the screen: %s" % error, flush=True)
        return
    printed(name, path)


WRONG = []


def wrong(what):
    """A check that failed. The others are still made: a Mac is hard to get."""
    WRONG.append(what)
    print("FAILED: %s" % what, flush=True)


def expect(what, wanted, got):
    if wanted != got:
        wrong("%s: expected %r, got %r" % (what, wanted, got))
    else:
        print("ok: %s" % what, flush=True)


def note(what, wanted, got):
    """What depends on the runner's desktop: said, not checked."""
    print("%s: %s%s" % ("ok" if wanted == got else "note", what,
                        "" if wanted == got else ": expected %r, got %r" % (wanted, got)), flush=True)


def check(run):
    run.start()
    run.shot("start")
    menus = {menu["title"]: menu["items"] for menu in run.state()["menus"]}
    expect("the menu bar has LightLine's menus", ["LightLine", "Window"], list(menus))
    expect("one of them quits", "Quit LightLine", menus["LightLine"][-1])
    screen(run.out, "screen")

    # Typing and saving.
    run.click(600, 200)
    run.keys("cmd+up")
    run.type("// typed, with Shift: (A-Z)")
    run.keys("return")
    run.shot("typed")
    run.changed("start", "typed")
    run.keys("cmd+s")
    expect("what was typed is saved", "// typed, with Shift: (A-Z)", run.first_line())

    # The keys a Mac moves and deletes with, and Option as a text key: Option+L
    # is @ on a German keyboard.
    run.keys("cmd+up")
    run.type("one two")
    run.keys("return", "up", "cmd+right", "option+left")
    run.type("x")
    run.keys("cmd+left")
    run.type("<")
    run.keys("cmd+right")
    run.key(KEYS["l"][0], ["option"], "@", "l")
    run.keys("cmd+s")
    expect("Command and Option move the caret, Option types", "<one xtwo@", run.first_line())
    run.keys("cmd+backspace")
    run.type("new")
    run.keys("cmd+s")
    expect("Command+Backspace deletes to the start of the line", "new", run.first_line())
    # A dead key: Option+E, then E. The runner's input method may not play.
    run.key(KEYS["e"][0], ["option"], "", "e")
    run.key(KEYS["e"][0], [], "e", "e")
    time.sleep(0.4)
    run.keys("cmd+s")
    note("a dead key and a letter make one character", "new\u00e9", run.first_line())

    # The same with two carets in indented lines, and back.
    before = run.first_line()
    run.keys("cmd+up")
    run.type("  aa")
    run.keys("return")
    run.type("cc")
    run.keys("cmd+option+up", "cmd+backspace", "cmd+s")
    with open(run.file, encoding="utf-8") as f:
        expect("Command+Backspace does so at every caret", "\n" + before, f.read(len(before) + 1))
    run.keys("escape", "cmd+up", "delete", "cmd+s")
    expect("the line is as it was", before, run.first_line())

    # Scrolling, the boxes, LightLine's menus.
    run.mouse(600, 300)
    run.shot("before-scrolling")
    for _ in range(6):
        run.order("wheel", lines=-1)
    time.sleep(0.5)
    run.shot("scrolled")
    run.changed("before-scrolling", "scrolled")
    run.keys("cmd+up", "shift+down", "shift+down", "cmd+f")
    # Option+Backspace empties the box: the picture shows "word".
    run.type("counts")
    run.keys("option+backspace")
    run.type("word")
    run.shot("find")
    run.changed("before-scrolling", "find")
    run.keys("escape", "cmd+shift+p")
    run.type("theme")
    run.shot("palette")
    run.changed("find", "palette")
    run.keys("escape")
    run.shot("editor")
    # The brand in the title bar, where macOS' own title bar would be.
    run.click(110, 17)
    run.shot("welcome")
    run.changed("editor", "welcome")
    run.keys("escape")
    run.order("right click", x=140, y=107)
    time.sleep(0.4)
    run.shot("explorer-menu")
    run.changed("editor", "explorer-menu")
    run.keys("escape")
    run.mouse(140, 107, "down", "up", held=["control"])
    run.shot("explorer-menu-again")
    run.changed("editor", "explorer-menu-again")
    run.keys("escape")
    run.keys("cmd+,")
    run.shot("settings")
    run.changed("editor", "settings")

    # The terminal: a shell that answers, and gets Control.
    run.keys("control+`")
    time.sleep(2)
    run.type("echo $((6*7)) $TERM > proof; ls -la")
    run.keys("return")
    expect("the terminal runs what is typed", "42 xterm-256color", run.read_soon("proof"))
    run.shot("terminal")
    run.changed("settings", "terminal")
    run.type("sleep 60; echo late > late")
    run.keys("return")
    time.sleep(0.5)
    run.keys("cmd+c")
    run.keys("control+c")
    # Without a space after it: to zsh the ">" is a word.
    run.type("echo cd >after")
    run.keys("option+left", "option+left")
    run.type("ab")
    run.keys("return")
    expect("Control+C ends a command, Option moves by words", "abcd", run.read_soon("after"))
    run.keys("control+`")

    # Dialogs, and no lost work.
    run.click(600, 200)
    run.keys("cmd+up")
    run.type("x")
    run.shot("unsaved")
    run.keys("cmd+w")
    run.shot("dialog")
    run.changed("unsaved", "dialog")
    run.keys("escape")
    run.shot("dialog-cancelled")
    run.changed("dialog-cancelled", "dialog")
    run.keys("cmd+q")
    run.shot("quit")
    run.changed("dialog-cancelled", "quit")
    run.keys("escape")
    time.sleep(0.5)
    run.alive()
    print("ok: Command+Q asks first", flush=True)

    # Asleep when idle and not in front.
    run.order("hide")
    # Past the save five seconds after the last change, and the look five
    # seconds later at whether there is more to save.
    time.sleep(12)
    cpu, wakeups = run.used()
    time.sleep(5)
    cpu, wakeups = (now - before for now, before in zip(run.used(), (cpu, wakeups)))
    print("idle for 5 s: %.1f ms of CPU, woken %d times" % (cpu, wakeups), flush=True)
    if cpu > 50 or wakeups > 25:
        wrong("LightLine doesn't sleep when idle")
    run.order("show")
    time.sleep(1)

    # What the runner's desktop may not play along with.
    before = run.state()["size"]
    run.mouse(850, 2, "down", "up", "down", "up")
    time.sleep(1.5)
    note("a double click on the title bar makes the window larger", True, run.state()["size"] > before)
    run.keys("control+cmd+f")
    time.sleep(3)
    note("Control+Command+F fills the screen", True, run.state()["full screen"])
    run.shot("full-screen")
    screen(run.out, "screen-full")

    # Ended by the system: the work is offered back.
    expect("SIGTERM ends it in order", 0, run.stop())
    run.start()
    run.shot("offered-back")
    expect("SIGTERM ends it at the question", 0, run.stop())
    run.start()
    run.keys("return")
    run.shot("recovered")
    run.changed("offered-back", "recovered")
    run.click(600, 200)
    run.keys("cmd+s")
    line = run.first_line()
    expect("unsaved work comes back", True, line.startswith("xnew"))
    expect("SIGTERM ends it at last", 0, run.stop())


def main():
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    os.makedirs(out, exist_ok=True)
    run = Run(exe, out)
    failed = False
    try:
        check(run)
    except (Failed, OSError, ValueError, subprocess.SubprocessError) as error:
        print("FAILED: %s" % error, flush=True)
        failed = True
        try:
            run.shot("failed")
        except (Failed, OSError, ValueError, TypeError):
            pass
        screen(out, "screen-failed")
    finally:
        run.end()
        for path in glob.glob(os.path.join(out, "*.part")):
            os.remove(path)
        with open(run.log.name) as f:
            print("--- LightLine said:\n%s" % f.read()[-4000:], flush=True)
    for what in WRONG:
        print("FAILED: %s" % what)
    sys.exit(failed or bool(WRONG))


if __name__ == "__main__":
    main()
