#!/usr/bin/env python3
"""Starts LightLine from its .tar.gz and its AppImage on a virtual screen and
waits for the window of each.

    python3 -I installer/linux/try_packages.py <folder with both>

Needs Xvfb and xdotool."""

import os
import subprocess
import sys
import tarfile
import tempfile
import time

NAME = "lightline-linux-x64"


def try_it(command, display, work):
    home = os.path.join(work, "home-" + os.path.basename(command[0]))
    os.mkdir(home)
    # A file to open, and a profile of its own.
    opened = os.path.join(home, "hello.txt")
    with open(opened, "w") as f:
        f.write("Hello\n")
    env = dict(os.environ, DISPLAY=display, HOME=home, XDG_CONFIG_HOME=os.path.join(home, "config"))
    env.pop("WAYLAND_DISPLAY", None)
    program = subprocess.Popen(command + [opened], env=env)
    try:
        until = time.monotonic() + 60
        while time.monotonic() < until:
            if program.poll() is not None:
                raise SystemExit("%s ended at once: %s" % (command[0], program.returncode))
            found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "hello.txt"],
                                   env=env, capture_output=True, text=True).stdout.split()
            if found:
                print("ok: %s shows its window" % os.path.basename(command[0]), flush=True)
                return
            time.sleep(0.2)
        raise SystemExit("%s shows no window" % command[0])
    finally:
        program.terminate()
        try:
            program.wait(10)
        except subprocess.TimeoutExpired:
            program.kill()
            program.wait()


def main():
    folder = os.path.abspath(sys.argv[1])
    with tempfile.TemporaryDirectory() as work:
        with tarfile.open(os.path.join(folder, NAME + ".tar.gz")) as tar:
            tar.extractall(work)
        reading, writing = os.pipe()
        screen = subprocess.Popen(["Xvfb", "-displayfd", str(writing), "-screen", "0", "1400x1000x24"],
                                  pass_fds=[writing], stderr=subprocess.DEVNULL)
        os.close(writing)
        try:
            with os.fdopen(reading) as numbers:
                display = ":" + numbers.readline().strip()
            try_it([os.path.join(work, NAME, "lightline")], display, work)
            try_it([os.path.join(folder, NAME + ".AppImage"), "--appimage-extract-and-run"], display, work)
        finally:
            screen.terminate()
            screen.wait()


if __name__ == "__main__":
    main()
