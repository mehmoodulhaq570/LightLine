#!/usr/bin/env python3
"""Runs LightLine on a virtual X screen and checks that it works
(docs/port/STEP3.md, 3.3): it opens a folder, types, scrolls, opens its menus
and dialogs, saves, sleeps when idle, and keeps unsaved work when it's ended.

    python3 -I tools/linux_check.py <lightline> <output folder>

Needs Xvfb, xdotool and ImageMagick, and no window manager. Every step leaves
a picture in the output folder, to be looked at. With LIGHTLINE_PRINT_SHOTS
set they are printed too (base64, for a log)."""

import base64
import json
import os
import shutil
import signal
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
    def __init__(self, exe, out, display, scale):
        self.exe, self.out, self.scale = exe, out, scale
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
        self.env = dict(os.environ, DISPLAY=display, HOME=self.root,
                        XDG_CONFIG_HOME=os.path.join(self.root, "config"),
                        XDG_RUNTIME_DIR=self.root, WINIT_X11_SCALE_FACTOR=str(scale),
                        RUST_BACKTRACE="1")
        self.env.pop("WAYLAND_DISPLAY", None)
        self.program = self.window = None

    def start(self):
        self.log = open(os.path.join(self.out, "log-%s.txt" % self.scale), "a")
        started = time.monotonic()
        self.program = subprocess.Popen([self.exe], env=self.env, stdout=self.log, stderr=self.log)
        while True:
            self.alive()
            found = self.x("xdotool", "search", "--onlyvisible", "--name", "LightLine", check=False)
            if found.strip():
                self.window = found.split()[-1]
                break
            if time.monotonic() - started > 30:
                raise Failed("no window after 30 s")
            time.sleep(0.02)
        print("scale %s: a window after %.0f ms" % (self.scale, (time.monotonic() - started) * 1000))
        self.x("xdotool", "windowfocus", "--sync", self.window)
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

    def shot(self, name):
        self.alive()
        path = os.path.join(self.out, "%s-%s.png" % (name, self.scale))
        self.x("import", "-window", self.window, path)
        colors = int(self.x("identify", "-format", "%k", path))
        print("shot %s-%s: %d colors" % (name, self.scale, colors), flush=True)
        if os.environ.get("LIGHTLINE_PRINT_SHOTS"):
            small = path + ".small.png"
            self.x("convert", path, "-colors", "64", "-define", "png:compression-level=9", small)
            with open(small, "rb") as f:
                print("PNG %s-%s %s" % (name, self.scale, base64.b64encode(f.read()).decode()), flush=True)
            os.remove(small)
        if colors < 8:
            raise Failed("%s: the picture is empty (%d colors)" % (name, colors))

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
        shutil.rmtree(self.root, ignore_errors=True)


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
    run.mouse(140, 150, 3)
    run.shot("explorer-menu")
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

    # A dialog, and no lost work.
    run.mouse(600, 200, 1)
    run.keys("ctrl+Home")
    run.type("x")
    run.keys("ctrl+w")
    run.shot("dialog")
    run.keys("Escape")
    run.shot("dialog-cancelled")

    # Asleep when idle and not focused.
    run.x("xdotool", "windowunmap", run.window)
    time.sleep(3)
    ticks, switches = run.cpu_ticks(), run.switches()
    time.sleep(5)
    used, woken = run.cpu_ticks() - ticks, run.switches() - switches
    print("idle for 5 s: %d ticks of CPU, woken %d times" % (used, woken), flush=True)
    if used > 2 or woken > 15:
        raise Failed("LightLine doesn't sleep when idle")

    # Ended by the system: the work is offered back.
    run.program.send_signal(signal.SIGTERM)
    try:
        code = run.program.wait(10)
    except subprocess.TimeoutExpired:
        raise Failed("LightLine didn't end within 10 s of SIGTERM")
    expect("SIGTERM ends it in order", 0, code)
    run.start()
    run.shot("offered-back")


def main():
    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    os.makedirs(out, exist_ok=True)
    failed = False
    for number, scale in enumerate((1.0, 1.25, 2.0)):
        display = ":%d" % (90 + number)
        screen = "%dx%dx24" % (1400 * scale, 1000 * scale)
        server = subprocess.Popen(["Xvfb", display, "-screen", "0", screen, "-nolisten", "tcp"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        run = Run(exe, out, display, scale)
        try:
            time.sleep(1)
            check(run)
        except (Failed, OSError, subprocess.SubprocessError) as error:
            print("FAILED at scale %s: %s" % (scale, error), flush=True)
            failed = True
            try:
                run.shot("failed")
            except (Failed, OSError, subprocess.SubprocessError, AttributeError, TypeError):
                pass
        finally:
            run.end()
            server.kill()
            server.wait()
    sys.exit(failed)


if __name__ == "__main__":
    main()
