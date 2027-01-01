# Fills in the Chocolatey package beside this file for one published release.
# Reads the setup's hash from the release's SHA256SUMS.txt.
#
#   python installer/chocolatey/make_package.py 0.23.0 [out-dir]
#
# Then, in the out-dir: `choco pack`, and `choco push` to send it for review.
import os, subprocess, sys

REPO = "mehmoodulhaq570/LightLine"
HERE = os.path.dirname(os.path.abspath(__file__))
FILES = ["lightline.nuspec", "tools/chocolateyinstall.ps1"]


def main():
    version = sys.argv[1].lstrip("v")
    out = sys.argv[2] if len(sys.argv) > 2 else "choco-out"
    sums = subprocess.run(
        ["gh", "release", "download", f"v{version}", "-R", REPO, "-p", "SHA256SUMS.txt", "-O", "-"],
        check=True, capture_output=True, text=True,
    ).stdout
    hashes = {name.lstrip("*"): digest for digest, name in map(str.split, sums.splitlines())}
    os.makedirs(os.path.join(out, "tools"), exist_ok=True)
    for name in FILES:
        with open(os.path.join(HERE, name), encoding="utf-8") as f:
            text = f.read()
        text = text.replace("__VERSION__", version).replace("__SHA256__", hashes["lightline-setup.exe"])
        with open(os.path.join(out, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    print(out)


if __name__ == "__main__":
    main()
