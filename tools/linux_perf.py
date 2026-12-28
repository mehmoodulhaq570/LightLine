#!/usr/bin/env python3
"""Measures LightLine on a virtual X screen (docs/port/STEP3.md, 3.4): the
time until its window shows something, the CPU time a key and a wheel notch
take, its memory, and how often it wakes while idle.

    python3 -I tools/linux_perf.py <lightline> [<name>=<another lightline>...]

Give a release build. Several builds take turns, so a slow moment of the
machine meets all of them. Needs Xvfb and xdotool. The numbers are the
program's own CPU time, not the X server's: the window's thread is what typing
waits for (tools/perf_check.py measures the same on Windows), the others work
out the colors meanwhile. Prints a table for docs/port/PROGRESS.md."""

import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROUNDS = 5
STARTS = 10
KEYS = 200
NOTCHES = 100
DISPLAY = ":80"

CODE = "use std::collections::HashMap;\n\n" + "".join(
    """/// Function number %d, which adds up what it is given.
fn number_%d(values: &[u32], names: &HashMap<String, u32>) -> Option<u32> {
    let mut total = %d;
    for value in values.iter().filter(|value| **value > 3) {
        total += value * 2; // twice
    }
    names.get("total").map(|extra| total + extra)
}

""" % (n, n, n) for n in range(330))


def x(env, *command):
    return subprocess.run(command, env=env, capture_output=True, text=True, timeout=60).stdout


class Run:
    def __init__(self, exe):
        self.root = tempfile.mkdtemp(prefix="lightline-perf-")
        folder = os.path.join(self.root, "project")
        config = os.path.join(self.root, "config", "lightline")
        os.makedirs(folder)
        os.makedirs(config)
        file = os.path.join(folder, "main.rs")
        with open(file, "w") as f:
            f.write(CODE)
        with open(os.path.join(config, "session.json"), "w") as f:
            json.dump({"root": folder, "active": 0, "tabs": [{"path": file}]}, f)
        # No language server: this measures the editor.
        self.env = {"DISPLAY": DISPLAY, "HOME": self.root, "PATH": "/usr/bin:/bin", "XDG_RUNTIME_DIR": self.root,
                    "XDG_CONFIG_HOME": os.path.join(self.root, "config"), "LANG": "C.UTF-8"}
        self.exe = exe

    def start(self):
        """Milliseconds until the window is on the screen."""
        began = time.monotonic()
        self.program = subprocess.Popen([self.exe], env=self.env, stdout=subprocess.DEVNULL,
                                        stderr=subprocess.DEVNULL)
        # xdotool's own --sync looks only twice a second.
        found = ""
        while not found.strip():
            found = x(self.env, "xdotool", "search", "--onlyvisible", "--name", "LightLine")
        took = (time.monotonic() - began) * 1000
        self.window = found.split()[-1]
        return took

    def cpu_ms(self):
        """CPU time so far: of the window's thread, and of all of them."""
        window = total = 0
        tasks = "/proc/%d/task" % self.program.pid
        for task in os.listdir(tasks):
            try:
                with open("%s/%s/schedstat" % (tasks, task)) as f:
                    spent = int(f.read().split()[0]) / 1e6
            except (FileNotFoundError, ProcessLookupError):
                continue  # it has just ended
            total += spent
            if int(task) == self.program.pid:
                window = spent
        return window, total

    def switches(self):
        total = 0
        tasks = "/proc/%d/task" % self.program.pid
        for task in os.listdir(tasks):
            with open("%s/%s/status" % (tasks, task)) as f:
                total += sum(int(line.split()[1]) for line in f if "ctxt_switches" in line)
        return total

    def memory_mb(self):
        with open("/proc/%d/status" % self.program.pid) as f:
            return next(int(line.split()[1]) / 1024 for line in f if line.startswith("VmRSS"))

    def end(self):
        self.program.kill()
        self.program.wait()

    def remove(self):
        shutil.rmtree(self.root, ignore_errors=True)


def measure(exe):
    run = Run(exe)
    try:
        run.start()
        x(run.env, "xdotool", "windowfocus", "--sync", run.window)
        time.sleep(2)
        got = {"Memory, MB": run.memory_mb()}

        # Into the first function: outside one this isn't Rust, and the
        # parser would spend its time on the mistake.
        x(run.env, "xdotool", "key", "ctrl+Home", *["Down"] * 4, "End", "Return")
        time.sleep(0.5)

        def spent(seconds, work=None):
            before, began = run.cpu_ms(), time.monotonic()
            if work:
                x(run.env, *work)
            time.sleep(seconds)
            took = time.monotonic() - began
            return [after - first for after, first in zip(run.cpu_ms(), before)], took

        # What the caret's blinking costs is taken off below.
        blinking, took = spent(3)
        blink = [cost / took for cost in blinking]

        def cost(what, times, *command):
            used, took = spent(0.3, command)
            for name, value, idle in zip(("", ", all threads"), used, blink):
                got["CPU per %s, ms%s" % (what, name)] = (value - idle * took) / times

        text = ("let value = 1; " * (KEYS // 15 + 1))[:KEYS]
        cost("key", KEYS, "xdotool", "type", "--delay", "20", text)
        x(run.env, "xdotool", "mousemove", "--window", run.window, "600", "400")
        time.sleep(0.5)
        cost("wheel notch", NOTCHES, "xdotool", "click", "--repeat", str(NOTCHES), "--delay", "40", "5")
        x(run.env, "xdotool", "windowunmap", run.window)
        # Past the save five seconds after the last change, and the look five
        # seconds later at whether there is more to save.
        time.sleep(12)
        before = run.switches()
        time.sleep(5)
        got["Wakeups a second, idle"] = (run.switches() - before) / 5
        run.end()
        return got
    finally:
        run.remove()


def start_times(exe):
    run = Run(exe)
    try:
        times = []
        for _ in range(STARTS + 1):
            times.append(run.start())
            time.sleep(0.3)
            run.end()
        return times[1:]  # the first also reads the program from disk
    finally:
        run.remove()


def main():
    builds = {}
    for number, argument in enumerate(sys.argv[1:]):
        name, _, path = argument.rpartition("=")
        builds[name or ("LightLine" if number == 0 else "build %d" % (number + 1))] = os.path.abspath(path)
    server = subprocess.Popen(["Xvfb", DISPLAY, "-screen", "0", "1400x940x24", "-nolisten", "tcp"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(1)
        results = {name: {} for name in builds}
        for name, exe in builds.items():
            results[name]["Start to window, ms"] = start_times(exe)
        for _ in range(ROUNDS):
            for name, exe in builds.items():
                for what, value in measure(exe).items():
                    results[name].setdefault(what, []).append(value)
    finally:
        server.kill()
        server.wait()
    print("| Median (min\u2013max) | %s |" % " | ".join(builds))
    print("| --- |%s" % (" ---: |" * len(builds)))
    for what in next(iter(results.values())):
        cells = []
        for name in builds:
            values = results[name][what]
            cells.append("%.2f (%.2f\u2013%.2f)" % (statistics.median(values), min(values), max(values)))
        print("| %s | %s |" % (what, " | ".join(cells)))


if __name__ == "__main__":
    main()
