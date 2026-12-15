# Fills in the winget manifest templates beside this file for one published
# release, for the first submission to microsoft/winget-pkgs (later releases
# are sent by release.yml's winget job). Reads the installers' hashes from the
# release's SHA256SUMS.txt, so the release must exist.
#
#   python installer/winget/make_manifests.py 0.18.0 [out-dir]
#
# Writes manifests/l/LightLine/LightLine/<version>/*.yaml, the layout
# winget-pkgs uses; check them with `winget validate <dir>`.
import datetime, json, os, subprocess, sys

REPO = "mehmoodulhaq570/LightLine"
HERE = os.path.dirname(os.path.abspath(__file__))


def gh(*args):
    return subprocess.run(["gh", *args], check=True, capture_output=True, text=True).stdout


def main():
    version = sys.argv[1].lstrip("v")
    out = sys.argv[2] if len(sys.argv) > 2 else "winget-out"
    release = json.loads(gh("release", "view", f"v{version}", "-R", REPO, "--json", "publishedAt"))
    date = release["publishedAt"][:10]
    sums = gh("release", "download", f"v{version}", "-R", REPO, "-p", "SHA256SUMS.txt", "-O", "-")
    hashes = {}
    for line in sums.splitlines():
        digest, _, name = line.partition(" ")
        hashes[name.strip().lstrip("*")] = digest.upper()
    values = {
        "version": version,
        "date": date,
        "x64_sha256": hashes["lightline-setup.exe"],
        "arm64_sha256": hashes["lightline-setup-arm64.exe"],
    }
    target = os.path.join(out, "manifests", "l", "LightLine", "LightLine", version)
    os.makedirs(target, exist_ok=True)
    for name in sorted(os.listdir(HERE)):
        if name.endswith(".yaml"):
            with open(os.path.join(HERE, name), encoding="utf-8") as f:
                text = f.read().format(**values)
            with open(os.path.join(target, name), "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
    print(target)


if __name__ == "__main__":
    main()
