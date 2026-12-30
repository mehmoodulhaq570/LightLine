#!/usr/bin/env python3
"""Runs LightLine on virtual X11 and Wayland screens and checks that it works
(docs/port/STEP3.md, 3.3): it opens a folder, types, scrolls, opens its menus
and dialogs, saves, sleeps when idle, and keeps unsaved work when it's ended.

    python3 -I tools/linux_check.py <lightline> <output folder>

Needs Xvfb and xdotool, sway, grim and wtype, and ImageMagick. Every step
leaves a picture in the output folder, to be looked at. With
LIGHTLINE_PRINT_SHOTS set they are printed too (base64, for a log)."""

import base64
import glob
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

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

fn main() {
    let text = "one two two three three three";
    for (word, times) in count(text) {
        println!("{word}: {times}");
    }
}
""" + "".join("\nfn line_%d() -> usize {\n    %d // \u00e4\u00f6\u00fc \u65e5\u672c\u8a9e \u05e9\u05dc\u05d5\u05dd\n}\n" % (n, n)
              for n in range(60))


class Failed(Exception):
    pass


class Run:
    """LightLine on a virtual X11 screen."""
    SYSTEM = "x11"

    def __init__(self, exe, out, scale):
        self.exe, self.out, self.scale = exe, out, scale
        self.name = "%s-%s" % (self.SYSTEM, scale)
        self.root = tempfile.mkdtemp(prefix="lightline-check-")
        self.folder = os.path.join(self.root, "project")
        self.file = os.path.join(self.folder, "main.rs")
        os.makedirs(self.folder)
        with open(self.file, "w", encoding="utf-8") as f:
            f.write(CODE)
        with open(os.path.join(self.folder, "README.md"), "w") as f:
            f.write("# Project\n\nSome *text*.\n")
        config = os.path.join(self.root, "config", "lightline")
        os.makedirs(config)
        with open(os.path.join(config, "session.json"), "w") as f:
            json.dump({"root": self.folder, "active": 0, "tabs": [{"path": self.file}]}, f)
        os.chmod(self.root, 0o700)
        self.env = dict(os.environ, HOME=self.root, XDG_CONFIG_HOME=os.path.join(self.root, "config"),
                        XDG_RUNTIME_DIR=self.root, RUST_BACKTRACE="1")
        self.env.pop("WAYLAND_DISPLAY", None)
        self.env.pop("DISPLAY", None)
        self.program = self.window = self.server = None
        self.pictures = {}
        self.log = open(os.path.join(self.out, "log-%s.txt" % self.name), "a")

    def start_screen(self):
        display = ":%d" % (90 + round(self.scale * 4))
        self.env.update(DISPLAY=display, WINIT_X11_SCALE_FACTOR=str(self.scale))
        screen = "%dx%dx24" % (1400 * self.scale, 1000 * self.scale)
        self.server = subprocess.Popen(["Xvfb", display, "-screen", "0", screen, "-nolisten", "tcp"],
                                       stdout=self.log, stderr=self.log)
        time.sleep(1)

    def find_window(self):
        found = self.x("xdotool", "search", "--onlyvisible", "--name", "LightLine", check=False)
        if not found.strip():
            return False
        self.window = found.split()[-1]
        self.x("xdotool", "windowfocus", "--sync", self.window)
        return True

    def start(self):
        started = time.monotonic()
        self.program = subprocess.Popen([self.exe], env=self.env, stdout=self.log, stderr=self.log)
        while not self.find_window():
            self.alive()
            if time.monotonic() - started > 30:
                raise Failed("no window after 30 s")
            time.sleep(0.02)
        print("%s: a window after %.0f ms" % (self.name, (time.monotonic() - started) * 1000))
        time.sleep(1.5)

    def alive(self):
        if self.program.poll() is not None:
            self.log.flush()
            with open(self.log.name) as f:
                raise Failed("LightLine ended by itself (%s):\n%s" % (self.program.returncode, f.read()[-4000:]))

    def x(self, *command, check=True):
        done = subprocess.run(command, env=self.env, capture_output=True, text=True, timeout=30)
        if check and done.returncode:
            raise Failed("%s: %s" % (" ".join(command), done.stderr.strip()))
        return done.stdout

    def keys(self, *names):
        for name in names:
            self.x("xdotool", "key", "--delay", "30", name)
        time.sleep(0.4)

    def type(self, text):
        self.x("xdotool", "type", "--delay", "25", text)
        time.sleep(0.4)

    def mouse(self, x, y, button=None, times=1):
        self.x("xdotool", "mousemove", "--window", self.window,
               str(round(x * self.scale)), str(round(y * self.scale)))
        if button:
            self.x("xdotool", "click", "--repeat", str(times), "--delay", "60", str(button))
        time.sleep(0.4)

    def hide(self):
        self.x("xdotool", "windowunmap", self.window)

    def show_again(self):
        self.x("xdotool", "windowmap", self.window)
        time.sleep(1)

    def number_pad_4(self):
        """The key as it is, with NumLock on: asked for the character,
        xdotool would press another."""
        self.x("xdotool", "key", "Num_Lock")
        self.x("xdotool", "key", "83")
        self.x("xdotool", "key", "Num_Lock")
        time.sleep(0.4)

    def session(self):
        """What is kept for the next start."""
        found = glob.glob(os.path.join(self.root, "**", "session.json"), recursive=True)
        if len(found) != 1:
            raise Failed("no session is kept: %s" % found)
        with open(found[0], encoding="utf-8") as f:
            return f.read()

    def stop(self, sent=signal.SIGTERM):
        """Ends LightLine as the system does."""
        self.program.send_signal(sent)
        try:
            return self.program.wait(10)
        except subprocess.TimeoutExpired:
            raise Failed("LightLine didn't end within 10 s of the signal")

    def picture(self, path):
        self.x("import", "-window", self.window, path)

    def shot(self, name):
        self.alive()
        path = os.path.join(self.out, "%s-%s.png" % (name, self.name))
        self.picture(path)
        with open(path + ".rgb", "wb") as f:
            subprocess.run(["convert", path, "rgb:-"], stdout=f, check=True)
        self.pictures[name] = path + ".rgb"
        colors = int(self.x("identify", "-format", "%k", path))
        print("shot %s-%s: %d colors" % (name, self.name, colors), flush=True)
        if os.environ.get("LIGHTLINE_PRINT_SHOTS"):
            small = path + ".small.png"
            self.x("convert", path, "-colors", "64", "-define", "png:compression-level=9", small)
            with open(small, "rb") as f:
                print("PNG %s-%s %s" % (name, self.name, base64.b64encode(f.read()).decode()), flush=True)
            os.remove(small)
        if colors < 8:
            raise Failed("%s: the picture is empty (%d colors)" % (name, colors))

    def changed(self, before, after):
        """Fails unless enough of the picture changed to be more than the
        caret: a step that did nothing would otherwise go unnoticed."""
        with open(self.pictures[before], "rb") as a, open(self.pictures[after], "rb") as b:
            a, b = a.read(), b.read()
        differing = sum(a[i:i + 3] != b[i:i + 3] for i in range(0, min(len(a), len(b)), 3))
        if differing < 2000 * self.scale:
            raise Failed("%s looks like %s: %d pixels differ" % (after, before, differing))
        print("ok: %s differs from %s" % (after, before), flush=True)

    def cpu_ticks(self):
        with open("/proc/%d/stat" % self.program.pid) as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])

    def switches(self):
        """How often the window's own thread went to sleep."""
        with open("/proc/%d/task/%d/status" % (self.program.pid, self.program.pid)) as f:
            for line in f:
                if line.startswith("voluntary_ctxt_switches"):
                    return int(line.split()[1])
        return 0

    def end(self):
        if self.program and self.program.poll() is None:
            self.program.kill()
            self.program.wait()
        if self.server:
            self.server.kill()
            self.server.wait()
        shutil.rmtree(self.root, ignore_errors=True)


class WaylandClient:
    """A program of its own on the Wayland desktop, for what no tool offers.
    Binds the interfaces in `wanted` as objects 4, 5 and so on."""

    def __init__(self, path, *wanted):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(path)
        self.socket.settimeout(5)
        self.data = b""
        self.send(1, 1, struct.pack("=I", 2))  # wl_display.get_registry
        self.send(1, 0, struct.pack("=I", 3))  # wl_display.sync
        found = {}
        for target, event, body in self.events():
            if (target, event) == (2, 0):  # wl_registry.global
                name, length = struct.unpack_from("=II", body)
                found[body[8:8 + length - 1].decode()] = name
            elif target == 3:  # that was all of them
                break
        for number, interface in enumerate(wanted, 4):
            if interface not in found:
                raise Failed("this desktop has no %s" % interface)
            self.send(2, 0, struct.pack("=I", found[interface]) + self.string(interface)
                      + struct.pack("=II", 1, number))

    def events(self):
        while True:
            while len(self.data) >= 8 and len(self.data) >= struct.unpack_from("=IHH", self.data)[2]:
                target, event, size = struct.unpack_from("=IHH", self.data)
                body, self.data = self.data[8:size], self.data[size:]
                yield target, event, body
            self.data += self.socket.recv(65536)

    @staticmethod
    def string(text):
        text = text.encode() + b"\0"
        return struct.pack("=I", len(text)) + text + b"\0" * (-len(text) % 4)

    def send(self, target, request, body=b""):
        self.socket.sendall(struct.pack("=IHH", target, request, 8 + len(body)) + body)


class WaylandInput(WaylandClient):
    """An input method, as for Japanese (input-method-unstable-v2)."""

    def __init__(self, path):
        super().__init__(path, "wl_seat", "zwp_input_method_manager_v2")
        self.send(5, 0, struct.pack("=II", 4, 6))  # get_input_method
        self.done = 0

    def state(self, *requests):
        """Sends `requests` as one change, once the desktop is waited for."""
        self.socket.settimeout(0.5)
        try:
            for target, event, _ in self.events():
                if (target, event) == (6, 5):  # done
                    self.done += 1
                elif (target, event) == (6, 6):  # unavailable
                    raise Failed("this desktop has another input method")
        except socket.timeout:
            pass
        if not self.done:
            raise Failed("LightLine takes no input method")
        for request, body in requests:
            self.send(6, request, body)
        self.send(6, 3, struct.pack("=I", self.done))  # commit
        time.sleep(0.4)

    def compose(self, text):
        end = len(text.encode())
        self.state((1, self.string(text) + struct.pack("=ii", end, end)))

    def type(self, text):
        self.state((0, self.string(text)))


class WaylandMouse(WaylandClient):
    """A mouse plugged into sway: no tool offers one that stays
    (wlr-virtual-pointer-unstable-v1)."""

    def __init__(self, path, width, height):
        super().__init__(path, "zwlr_virtual_pointer_manager_v1")
        self.size = width, height
        self.send(4, 0, struct.pack("=II", 0, 5))  # create_virtual_pointer

    def now(self):
        return int(time.monotonic() * 1000) & 0xFFFFFFFF

    def move(self, x, y):
        self.send(5, 1, struct.pack("=IIIII", self.now(), x, y, *self.size))
        self.send(5, 4)

    def click(self, button):
        for down in (1, 0):
            self.send(5, 2, struct.pack("=III", self.now(), button, down))
            self.send(5, 4)
            time.sleep(0.05)

    def wheel(self, notches):
        self.send(5, 5, struct.pack("=I", 0))  # a wheel, not a touchpad
        self.send(5, 7, struct.pack("=IIii", self.now(), 0, 15 * 256 * notches, notches))
        self.send(5, 4)
        time.sleep(0.05)


class WaylandRun(Run):
    """LightLine in sway, a Wayland desktop, without a monitor."""
    SYSTEM = "wayland"

    def start_screen(self):
        config = os.path.join(self.root, "sway")
        with open(config, "w") as f:
            f.write("output HEADLESS-1 resolution %dx%d scale %s\n"
                    "default_border none\ndefault_floating_border none\n"
                    "focus_follows_mouse no\n" % (1400 * self.scale, 1000 * self.scale, self.scale))
        self.env.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_RENDERER="pixman",
                        XDG_SESSION_TYPE="wayland")
        self.server = subprocess.Popen(["sway", "-c", config], env=self.env, stdout=self.log, stderr=self.log)
        for _ in range(100):
            sockets = glob.glob(os.path.join(self.root, "sway-ipc.*.sock"))
            displays = [name for name in glob.glob(os.path.join(self.root, "wayland-*")) if not name.endswith(".lock")]
            if sockets and displays:
                self.env.update(SWAYSOCK=sockets[0], WAYLAND_DISPLAY=os.path.basename(displays[0]))
                time.sleep(0.5)
                # wtype plugs in a keyboard for each command, and the first
                # key can be over before programs hear of it. One that stays,
                # and a pause before each, are more like a real one.
                self.keyboard = subprocess.Popen(["wtype", "-s", "3600000", "-k", "Shift_L"], env=self.env)
                self.pointer = WaylandMouse(displays[0], 1400, 1000)
                self.input = WaylandInput(displays[0])
                return
            time.sleep(0.1)
        raise Failed("sway doesn't start")

    def find_window(self):
        return '"app_id": "lightline"' in self.x("swaymsg", "-t", "get_tree", "-r")

    def keys(self, *names):
        for name in names:
            *held, key = name.split("+")
            press = [part for one in held for part in ("-M", one)]
            release = [part for one in reversed(held) for part in ("-m", one)]
            self.x("wtype", "-s", "150", *press, "-k", key, *release)
            time.sleep(0.05)
        time.sleep(0.4)

    def type(self, text):
        self.x("wtype", "-s", "150", "-d", "25", text)
        time.sleep(0.4)

    def mouse(self, x, y, button=None, times=1):
        self.pointer.move(x, y)
        time.sleep(0.05)
        for _ in range(times if button else 0):
            if button == 5:
                self.pointer.wheel(1)
            else:
                self.pointer.click({1: 0x110, 3: 0x111}[button])
        time.sleep(0.4)

    def end(self):
        if getattr(self, "keyboard", None):
            self.keyboard.kill()
            self.keyboard.wait()
        super().end()

    def hide(self):
        self.x("swaymsg", "workspace", "2")

    def show_again(self):
        self.x("swaymsg", "workspace", "1")
        time.sleep(1)

    number_pad_4 = None

    def picture(self, path):
        self.x("grim", path)


def expect(what, wanted, got):
    if wanted != got:
        raise Failed("%s: expected %r, got %r" % (what, wanted, got))
    print("ok: %s" % what, flush=True)


def check(run):
    run.start()
    run.shot("start")

    # Typing and saving.
    run.mouse(600, 200, 1)
    run.keys("ctrl+Home")
    run.type("// typed, with Shift: (A-Z)")
    run.keys("Return")
    run.shot("typed")
    run.keys("ctrl+s")
    time.sleep(0.5)
    with open(run.file, encoding="utf-8") as f:
        first = f.readline().rstrip("\n")
    expect("what was typed is saved", "// typed, with Shift: (A-Z)", first)

    # Scrolling, a selection, the menus and boxes.
    run.mouse(600, 300, 5, times=6)
    run.shot("scrolled")
    run.changed("typed", "scrolled")
    run.keys("ctrl+Home", "shift+Down", "shift+Down", "shift+End")
    run.shot("selected")
    run.keys("ctrl+f")
    run.type("word")
    run.shot("find")
    run.keys("Escape", "ctrl+shift+p")
    run.type("theme")
    run.shot("palette")
    run.keys("Return")
    run.shot("menu")
    run.keys("Escape")
    run.shot("menu-closed")
    run.changed("menu-closed", "menu")
    run.mouse(140, 150, 3)
    run.shot("explorer-menu")
    run.changed("menu-closed", "explorer-menu")
    run.keys("Escape")

    # The other panels.
    run.keys("ctrl+comma")
    run.shot("settings")
    run.keys("ctrl+shift+f")
    run.type("HashMap")
    run.keys("Return")
    time.sleep(1)
    run.shot("search")
    run.keys("ctrl+shift+x")
    run.shot("extensions")
    run.keys("ctrl+shift+e", "ctrl+backslash")
    run.shot("split")
    run.keys("ctrl+backslash")

    # The terminal: a shell that answers, and ends when it is told to.
    run.keys("ctrl+grave")
    time.sleep(2)
    proof = os.path.join(run.root, "proof")
    run.type("echo $((6*7)) $TERM > '%s'; ls -la" % proof)
    run.keys("Return")
    time.sleep(1)
    run.shot("terminal")
    try:
        with open(proof) as f:
            answer = f.read().strip()
    except OSError:
        answer = None
    expect("the terminal runs what is typed", "42 xterm-256color", answer)

    # Escape is for a program that fills the screen, as vim does.
    proof = os.path.join(run.root, "escaped")
    run.type("printf '\\033[?1049h'; read -rsn1 -t 9 k; printf '\\033[?1049l'; printf %%d \"'$k\" > '%s'" % proof)
    run.keys("Return")
    time.sleep(1)
    run.keys("Escape")
    time.sleep(1)
    try:
        with open(proof) as f:
            answer = f.read()
    except OSError:
        answer = None
    expect("a full-screen program gets Escape", "27", answer)
    run.keys("ctrl+grave")

    # A dialog, and no lost work.
    run.mouse(600, 200, 1)
    run.keys("ctrl+Home")
    run.type("x")
    run.keys("ctrl+w")
    run.shot("dialog")
    run.keys("Escape")
    run.shot("dialog-cancelled")
    run.changed("dialog-cancelled", "dialog")

    # Asleep when idle and not focused.
    run.hide()
    # Past the save five seconds after the last change, and the look five
    # seconds later at whether there is more to save.
    time.sleep(12)
    ticks, switches = run.cpu_ticks(), run.switches()
    time.sleep(5)
    used, woken = run.cpu_ticks() - ticks, run.switches() - switches
    print("idle for 5 s: %d ticks of CPU, woken %d times" % (used, woken), flush=True)
    if used > 1 or woken > 0:
        raise Failed("LightLine doesn't sleep when idle")

    # Whatever was over the window is gone again: X11 keeps nothing of it.
    run.show_again()
    run.shot("shown-again")

    # Ended by the system: the work is offered back. Also when it ends once
    # more while the question is up.
    expect("SIGTERM ends it in order", 0, run.stop())
    run.start()
    run.shot("offered-back")
    expect("SIGTERM ends it at the question", 0, run.stop())
    run.start()
    run.keys("Return")
    run.shot("recovered")
    run.changed("offered-back", "recovered")
    run.mouse(600, 200, 1)
    run.keys("ctrl+Home")
    wanted = "x// typed, with Shift: (A-Z)"
    if run.number_pad_4:
        run.type("n")
        run.number_pad_4()
        run.type("m")
        wanted = "n4m" + wanted
    run.keys("ctrl+s")
    time.sleep(0.5)
    with open(run.file, encoding="utf-8") as f:
        expect("unsaved work comes back", wanted, f.readline().rstrip("\n"))

    if run.SYSTEM == "wayland":
        # Japanese, as an input method types it: shown while it's composed.
        run.keys("ctrl+Home")
        run.shot("before-composing")
        run.input.compose("\u306b\u307b\u3093\u3054\u306e\u3076\u3093\u3057\u3087\u3046")
        run.shot("composing")
        run.changed("before-composing", "composing")
        typed = "\u65e5\u672c\u8a9e"
        run.input.type(typed)
        wanted = typed + wanted
        run.keys("ctrl+s")
        time.sleep(0.5)
        with open(run.file, encoding="utf-8") as f:
            expect("an input method types", wanted, f.readline().rstrip("\n"))

        # The desktop goes away. On X11 that ends a program at once.
        run.keys("ctrl+Home")
        run.type("kept")
        run.server.terminate()
        try:
            run.program.wait(10)
        except subprocess.TimeoutExpired:
            raise Failed("LightLine doesn't end with the desktop")
        expect("work is kept when the desktop goes", True, "kept" + wanted in run.session())


def main():
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    os.makedirs(out, exist_ok=True)
    failed = False
    runs = [(Run, 1.0), (Run, 1.25), (Run, 2.0), (WaylandRun, 1.0), (WaylandRun, 1.5)]
    for kind, scale in runs:
        run = kind(exe, out, scale)
        try:
            run.start_screen()
            check(run)
        except (Failed, OSError, subprocess.SubprocessError) as error:
            print("FAILED: %s: %s" % (run.name, error), flush=True)
            failed = True
            try:
                run.shot("failed")
            except (Failed, OSError, subprocess.SubprocessError, AttributeError, TypeError):
                pass
        finally:
            run.end()
            for path in glob.glob(os.path.join(out, "*.rgb")):
                os.remove(path)
    sys.exit(failed)


if __name__ == "__main__":
    main()
