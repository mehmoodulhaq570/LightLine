#!/usr/bin/env python3
"""Packs LightLine for macOS: LightLine.app in a .dmg.

    python3 -I installer/macos/package.py <built lightline> <arm64 or x64> <output folder>
    python3 -I installer/macos/package.py --sign <a .dmg from that> <output folder>

Runs on macOS, whose own tools do all of it. The first signs the app "ad hoc":
that says only that it wasn't changed, which Apple Silicon asks of every
program, and macOS warns who downloads it. The second packs it again, signed
with the certificate that MACOS_SIGN_IDENTITY names. It runs nothing of what it
signs."""

import os
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def run(*command, **more):
    subprocess.run(command, check=True, **more)


def version():
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as f:
        return re.search(r'^version = "([^"]+)"', f.read(), re.M).group(1)


def make_icon(work, target):
    """All the sizes an icon has, from the one picture."""
    icons = os.path.join(work, "LightLine.iconset")
    os.mkdir(icons)
    for size in (16, 32, 128, 256, 512):
        for scale, name in ((1, ""), (2, "@2x")):
            pixels = str(size * scale)
            run("sips", "-z", pixels, pixels, os.path.join(ROOT, "LightLine-icon.png"),
                "--out", os.path.join(icons, "icon_%dx%d%s.png" % (size, size, name)), stdout=subprocess.DEVNULL)
    run("iconutil", "--convert", "icns", "--output", target, icons)


def make_app(built, app, work):
    contents = os.path.join(app, "Contents")
    program = os.path.join(contents, "MacOS", "lightline")
    resources = os.path.join(contents, "Resources")
    os.makedirs(os.path.dirname(program))
    os.makedirs(resources)
    run("strip", "-o", program, built)
    os.chmod(program, 0o755)
    make_icon(work, os.path.join(resources, "LightLine.icns"))
    shutil.copyfile(os.path.join(ROOT, "LICENSE"), os.path.join(resources, "LICENSE"))
    with open(os.path.join(HERE, "Info.plist"), "rb") as f:
        info = plistlib.load(f)
    # A pre-release's "-rc.1" isn't a version to macOS.
    info["CFBundleShortVersionString"] = info["CFBundleVersion"] = version().split("-")[0]
    with open(os.path.join(contents, "Info.plist"), "wb") as f:
        plistlib.dump(info, f)


def sign(app, identity):
    if identity == "-":
        run("codesign", "--force", "--sign", "-", app)
    else:
        run("codesign", "--force", "--timestamp", "--options", "runtime",
            "--entitlements", os.path.join(HERE, "entitlements.plist"), "--sign", identity, app)
    run("codesign", "--verify", "--strict", "--verbose=2", app)


def make_image(folder, image):
    for attempt in range(5):
        # On a busy runner the new disk can still be in use when it's to be
        # let go of.
        done = subprocess.run(["hdiutil", "create", "-volname", "LightLine", "-srcfolder", folder,
                               "-fs", "HFS+", "-format", "ULMO", "-ov", image])
        if done.returncode == 0:
            return
        time.sleep(5 * (attempt + 1))
    raise SystemExit("hdiutil doesn't make %s" % image)


def pack(folder, image):
    # To drag the app onto.
    os.symlink("/Applications", os.path.join(folder, "Applications"))
    make_image(folder, image)
    print("%s: %.1f MB" % (os.path.basename(image), os.path.getsize(image) / 1e6))


def sign_again(unsigned, out):
    identity = os.environ.get("MACOS_SIGN_IDENTITY")
    if not identity:
        raise SystemExit("MACOS_SIGN_IDENTITY names no certificate")
    image = os.path.join(out, os.path.basename(unsigned))
    with tempfile.TemporaryDirectory() as work:
        folder, disk = os.path.join(work, "image"), os.path.join(work, "disk")
        app = os.path.join(folder, "LightLine.app")
        run("hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", disk, unsigned)
        try:
            shutil.copytree(os.path.join(disk, "LightLine.app"), app, symlinks=True)
        finally:
            run("hdiutil", "detach", "-force", disk)
        sign(app, identity)
        pack(folder, image)
    run("codesign", "--timestamp", "--sign", identity, image)


def main():
    out = os.path.abspath(sys.argv[-1])
    os.makedirs(out, exist_ok=True)
    if sys.argv[1] == "--sign":
        sign_again(os.path.abspath(sys.argv[2]), out)
        return
    built, arch = os.path.abspath(sys.argv[1]), sys.argv[2]
    with tempfile.TemporaryDirectory() as work:
        folder = os.path.join(work, "image")
        app = os.path.join(folder, "LightLine.app")
        make_app(built, app, work)
        sign(app, "-")
        pack(folder, os.path.join(out, "lightline-macos-%s.dmg" % arch))


if __name__ == "__main__":
    main()
