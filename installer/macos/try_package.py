#!/usr/bin/env python3
"""Tries LightLine's .dmg: the app in it is whole, runs on the macOS that its
Info.plist names, starts with a file as Finder opens one, and takes a second
file while it runs.

    python3 -I installer/macos/try_package.py <the .dmg>"""

import json
import os
import platform
import plistlib
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def said(*command):
    done = subprocess.run(command, capture_output=True, text=True, timeout=120)
    if done.returncode:
        raise SystemExit("%s: %s%s" % (" ".join(command), done.stdout, done.stderr))
    return done.stdout


def running(program):
    """The processes of `program`, which is in a folder of our own."""
    found = subprocess.run(["pgrep", "-f", program], capture_output=True, text=True).stdout
    return [int(pid) for pid in found.split()]


def wait_for(what, seconds, is_so):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        if is_so():
            print("ok: %s" % what, flush=True)
            return
        time.sleep(0.2)
    raise SystemExit("not so after %d s: %s" % (seconds, what))


def check_app(app):
    said("codesign", "--verify", "--strict", app)
    with open(os.path.join(app, "Contents", "Info.plist"), "rb") as f:
        info = plistlib.load(f)
    program = os.path.join(app, "Contents", "MacOS", info["CFBundleExecutable"])
    icon = os.path.join(app, "Contents", "Resources", info["CFBundleIconFile"] + ".icns")
    if not os.path.isfile(icon):
        raise SystemExit("no icon")
    arch = said("lipo", "-archs", program).strip()
    needs = re.search(r"\bminos ([\d.]+)|LC_VERSION_MIN_MACOSX\n.*\n +version ([\d.]+)",
                      said("otool", "-l", program))
    needs = needs.group(1) or needs.group(2)
    numbers = lambda text: [int(part) for part in text.split(".")]
    if numbers(needs) > numbers(info["LSMinimumSystemVersion"]):
        raise SystemExit("it needs macOS %s, and Info.plist says %s" % (needs, info["LSMinimumSystemVersion"]))
    # Nothing but what every Mac has.
    foreign = [line.split()[0] for line in said("otool", "-L", program).splitlines()[1:]
               if not line.strip().startswith(("/usr/lib/", "/System/Library/"))]
    if foreign:
        raise SystemExit("it needs %s" % foreign)
    print("ok: %s %s for %s, macOS %s and later" % (info["CFBundleName"], info["CFBundleVersion"], arch, needs),
          flush=True)
    return program, arch


def try_it(app, program, work):
    files = [os.path.join(work, name) for name in ("hello.txt", "second.txt")]
    for path in files:
        with open(path, "w") as f:
            f.write("Hello\n")
    homes = [work]
    if os.environ.get("CI"):
        homes.append(os.path.expanduser("~"))  # should `open` keep HOME to itself
    sessions = [os.path.join(home, "Library", "Application Support", "LightLine", "session.json")
                for home in homes]

    def opened():
        """The files LightLine has open, as it notes for its next start."""
        names = []
        for session in sessions:
            try:
                with open(session, encoding="utf-8") as f:
                    names += [os.path.basename(tab.get("path") or "") for tab in json.load(f)["tabs"]]
            except (OSError, ValueError, KeyError):
                pass
        return names

    try:
        # A profile of its own. `open` goes through the system, as Finder does.
        said("open", "-a", app, "--env", "HOME=" + work, files[0])
        wait_for("it starts and opens the file it's started with", 60, lambda: "hello.txt" in opened())
        started = running(program)
        said("open", "-a", app, files[1])
        wait_for("it opens another while it runs", 30, lambda: "second.txt" in opened())
        if running(program) != started:
            raise SystemExit("a second one was started")
        for pid in started:
            os.kill(pid, signal.SIGTERM)
        wait_for("it ends", 15, lambda: not running(program))
    finally:
        for pid in running(program):
            os.kill(pid, signal.SIGKILL)


def main():
    image = os.path.abspath(sys.argv[1])
    # Without /var's symlink: the system names processes by the real path.
    work = os.path.realpath(tempfile.mkdtemp(prefix="lightline-try-"))
    disk = os.path.join(work, "disk")
    app = os.path.join(work, "LightLine.app")
    try:
        said("hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", disk, image)
        try:
            shutil.copytree(os.path.join(disk, "LightLine.app"), app, symlinks=True)
        finally:
            said("hdiutil", "detach", "-force", disk)
        program, arch = check_app(app)
        if arch != platform.machine() and subprocess.run(["arch", "-" + arch, "/usr/bin/true"]).returncode:
            print("note: not started: this Mac doesn't run programs for %s" % arch, flush=True)
            return
        try_it(app, program, work)
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
