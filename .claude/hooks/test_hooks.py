"""Self-check for the hook scripts: python -I .claude/hooks/test_hooks.py"""

import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))


def run(script, payload):
    return subprocess.run(
        [sys.executable, "-I", os.path.join(HERE, script)],
        input=json.dumps(payload), capture_output=True, text=True,
    ).returncode


def bash(cmd):
    return {"tool_input": {"command": cmd}}


for cmd in ["cargo build --release", "cd x && cargo test --lib a", "cargo +nightly clippy", "cargo run"]:
    assert run("no_local_build.py", bash(cmd)) == 2, cmd
for cmd in ["cargo fmt --check", "cargo check", "git status", "gh workflow run build.yml"]:
    assert run("no_local_build.py", bash(cmd)) == 0, cmd
assert run("no_local_build.py", {}) == 0

with tempfile.TemporaryDirectory() as tmp:
    good = os.path.join(tmp, "a.rs")
    with open(good, "w") as f:
        f.write("fn  main( ){let x=1;}\n")
    assert run("rustfmt_file.py", {"tool_input": {"file_path": good}}) == 0
    with open(good) as f:
        assert f.read() == "fn main() {\n    let x = 1;\n}\n"
    bad = os.path.join(tmp, "b.rs")
    with open(bad, "w") as f:
        f.write("fn main( {\n")
    assert run("rustfmt_file.py", {"tool_input": {"file_path": bad}}) == 2
    assert run("rustfmt_file.py", {"tool_input": {"file_path": os.path.join(tmp, "x.md")}}) == 0

print("hooks ok")
