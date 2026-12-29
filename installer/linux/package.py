#!/usr/bin/env python3
"""Packs LightLine for Linux: a .tar.gz, and an AppImage, which is one file
that runs on most systems without being installed.

    python3 -I installer/linux/package.py <built lightline> <output folder>

Needs strip, desktop-file-validate and ImageMagick. appimagetool and the part
of it that ends up in the AppImage are downloaded and checked."""

import hashlib
import os
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
NAME = "lightline-linux-x64"

TOOL = ("https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-x86_64.AppImage",
        "46fdd785094c7f6e545b61afcfb0f3d98d8eab243f644b4b17698c01d06083d1")
RUNTIME = ("https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64",
           "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d")


def download(pinned, path):
    url, sha256 = pinned
    with urllib.request.urlopen(url, timeout=120) as answer:
        data = answer.read()
    if hashlib.sha256(data).hexdigest() != sha256:
        raise SystemExit("%s isn't the file it was" % url)
    with open(path, "wb") as f:
        f.write(data)
    os.chmod(path, 0o755)


def run(*command, **more):
    subprocess.run(command, check=True, **more)


def main():
    built, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    os.makedirs(out, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        folder = os.path.join(work, NAME)
        os.mkdir(folder)
        program = os.path.join(folder, "lightline")
        run("strip", "-o", program, built)
        os.chmod(program, 0o755)
        icon = os.path.join(folder, "lightline.png")
        run("convert", os.path.join(ROOT, "LightLine-icon.png"), "-resize", "256x256", "-strip", icon)
        desktop = os.path.join(folder, "lightline.desktop")
        shutil.copyfile(os.path.join(HERE, "lightline.desktop"), desktop)
        run("desktop-file-validate", desktop)
        shutil.copyfile(os.path.join(HERE, "README.txt"), os.path.join(folder, "README.txt"))
        shutil.copyfile(os.path.join(ROOT, "LICENSE"), os.path.join(folder, "LICENSE"))

        def plain(entry):
            entry.uid = entry.gid = 0
            entry.uname = entry.gname = "root"
            entry.mode = 0o755 if entry.isdir() or entry.mode & stat.S_IXUSR else 0o644
            return entry

        archive = os.path.join(out, NAME + ".tar.gz")
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(folder, NAME, filter=plain)

        app = os.path.join(work, "LightLine.AppDir")
        places = {"lightline": "usr/bin/lightline", "LICENSE": "usr/share/licenses/lightline/LICENSE",
                  "lightline.desktop": "usr/share/applications/lightline.desktop",
                  "lightline.png": "usr/share/icons/hicolor/256x256/apps/lightline.png"}
        for name, place in places.items():
            target = os.path.join(app, place)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            shutil.copy(os.path.join(folder, name), target)
        for name in ("lightline.desktop", "lightline.png"):
            shutil.copy(os.path.join(folder, name), app)
        os.symlink("lightline.png", os.path.join(app, ".DirIcon"))
        os.symlink("usr/bin/lightline", os.path.join(app, "AppRun"))
        tool, runtime = os.path.join(work, "appimagetool"), os.path.join(work, "runtime")
        download(TOOL, tool)
        download(RUNTIME, runtime)
        image = os.path.join(out, NAME + ".AppImage")
        # Unpacks itself instead of needing FUSE, which CI doesn't have.
        run(tool, "--appimage-extract-and-run", "--no-appstream", "--runtime-file", runtime, app, image,
            env=dict(os.environ, ARCH="x86_64"))
        os.chmod(image, 0o755)
    for path in (archive, image):
        print("%s: %.1f MB" % (os.path.basename(path), os.path.getsize(path) / 1e6))


if __name__ == "__main__":
    main()
