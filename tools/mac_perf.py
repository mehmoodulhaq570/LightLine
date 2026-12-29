#!/usr/bin/env python3
"""Measures LightLine on macOS: start, typing, the wheel, idle and memory, as
linux_perf.py does on Linux.

    CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true RUSTFLAGS="--cfg port_ui" \\
        cargo build --release --locked
    python3 -I tools/mac_perf.py target/release/lightline

A release build that takes orders (mac_check.py): that hook needs debug
assertions, which cost next to nothing. The CPU time is that of all threads,
since macOS tells another program no more. Prints a table for
docs/port/PROGRESS.md."""

import importlib.util
import os
import statistics
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = importlib.util.spec_from_file_location("mac_check", os.path.join(HERE, "mac_check.py"))
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

ROUNDS = 5
KEYS = 120
NOTCHES = 60


def measure(exe, out):
    run = check.Run(exe, out)
    try:
        began = time.monotonic()
        run.start()
        # start() waits 1.5 s after the first answer, for the check's sake.
        got = {"Start until it answers, ms": (time.monotonic() - began - 1.5) * 1000}
        run.click(600, 300)
        # Into the first function: outside one this isn't Rust, and the
        # parser would spend its time on the mistake.
        run.keys("cmd+up", "down", "down", "down", "down", "cmd+right", "return")
        time.sleep(1)

        def spent(work, seconds=0.5):
            before, began = run.used()[0], time.monotonic()
            work()
            time.sleep(seconds)
            return run.used()[0] - before, time.monotonic() - began

        blinking, took = spent(lambda: None, 4)
        got["CPU a second, the caret blinking, ms"] = blinking / took

        def cost(what, times, work):
            used, seconds = spent(work)
            got["CPU per %s, all threads, ms" % what] = (used - blinking / took * seconds) / times

        text = ("let value = 1; " * (KEYS // 15 + 1))[:KEYS]
        cost("key", KEYS, lambda: run.type(text))

        def wheel():
            for _ in range(NOTCHES):
                run.order("wheel", lines=-1)
                time.sleep(0.04)
        cost("wheel notch", NOTCHES, wheel)
        run.order("hide")
        # Past the save five seconds after the last change, and the look five
        # seconds later at whether there is more to save.
        time.sleep(12)
        before = run.used()
        time.sleep(5)
        after = run.used()
        got["CPU a second, idle, ms"] = (after[0] - before[0]) / 5
        got["Wakeups a second, idle"] = (after[1] - before[1]) / 5
        return got
    finally:
        run.end()


def main():
    exe = os.path.abspath(sys.argv[1])
    results = {}
    with tempfile.TemporaryDirectory() as out:
        for _ in range(ROUNDS):
            for what, value in measure(exe, out).items():
                results.setdefault(what, []).append(value)
    print("| Median (min\u2013max) | LightLine |")
    print("| --- | ---: |")
    for what, values in results.items():
        print("| %s | %.2f (%.2f\u2013%.2f) |" % (what, statistics.median(values), min(values), max(values)))


if __name__ == "__main__":
    main()
