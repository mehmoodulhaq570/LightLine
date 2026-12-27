"""PostToolUse hook: rustfmt only the .rs file that was just edited (CI gates on cargo fmt --check)."""

import json
import subprocess
import sys

try:
    path = json.load(sys.stdin).get("tool_input", {}).get("file_path", "")
except (ValueError, AttributeError):
    sys.exit(0)

if path.endswith(".rs"):
    done = subprocess.run(
        ["rustfmt", "--edition", "2024", path], capture_output=True, text=True
    )
    if done.returncode != 0:
        # Exit 2 shows the error to Claude so it fixes the syntax it broke.
        print(done.stderr.strip() or "rustfmt failed", file=sys.stderr)
        sys.exit(2)
