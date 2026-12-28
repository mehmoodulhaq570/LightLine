#!/usr/bin/env python3
"""Compares the SHA-256 of every GitHub download LightLine pins with the one
GitHub itself shows for that file, which nobody can change afterwards.

    GITHUB_TOKEN=... python3 -I tools/check_pins.py

Reads registry/servers.toml and src/debug_tools.rs. Fails on a difference; a
file from before GitHub kept digests (June 2025) is only listed. GitHub's
files alone: debugpy comes from PyPI, which shows its hash on the file's page,
and what npm installs is pinned in registry/npm by npm's own hashes."""

import json
import os
import re
import sys
import urllib.parse
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
URL = re.compile(r"https://github\.com/([^/\"\s]+)/([^/\"\s]+)/releases/download/([^/\"\s]+)/([^\"\s]+)")
HASH = re.compile(r"\"([0-9a-f]{64})\"")


def pins(path):
    """Each release file's address with the first hash after it."""
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        text = f.read()
    addresses = list(URL.finditer(text))
    for at, address in enumerate(addresses):
        end = addresses[at + 1].start() if at + 1 < len(addresses) else len(text)
        found = HASH.search(text, address.end(), end)
        if not found:
            raise SystemExit("%s: no SHA-256 after %s" % (path, address.group()))
        yield address.groups(), found.group(1)


def assets(owner, repository, tag, known={}):
    key = owner, repository, tag
    if key not in known:
        request = urllib.request.Request(
            "https://api.github.com/repos/%s/%s/releases/tags/%s" % (owner, repository, urllib.parse.quote(tag, safe="")),
            headers={"Accept": "application/vnd.github+json"})
        if os.environ.get("GITHUB_TOKEN"):
            request.add_header("Authorization", "Bearer " + os.environ["GITHUB_TOKEN"])
        with urllib.request.urlopen(request, timeout=30) as answer:
            known[key] = {asset["name"]: asset.get("digest") for asset in json.load(answer)["assets"]}
    return known[key]


def main():
    wrong = checked = without = 0
    for path in ("registry/servers.toml", "src/debug_tools.rs"):
        for (owner, repository, tag, name), pinned in pins(path):
            name, tag = urllib.parse.unquote(name), urllib.parse.unquote(tag)
            label = "%s/%s %s %s" % (owner, repository, tag, name)
            files = assets(owner, repository, tag)
            if name not in files:
                print("GONE: %s" % label)
                wrong += 1
            elif not files[name]:
                print("no digest from GitHub: %s" % label)
                without += 1
            elif files[name] != "sha256:" + pinned:
                print("DIFFERENT: %s: pinned %s, GitHub says %s" % (label, pinned, files[name]))
                wrong += 1
            else:
                checked += 1
    print("%d match, %d without a digest, %d wrong" % (checked, without, wrong))
    if wrong or not checked:
        sys.exit(1)


if __name__ == "__main__":
    main()
