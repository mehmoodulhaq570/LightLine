"""PreToolUse hook: stop local cargo builds; the dev PC is short on RAM and disk, CI builds.

`cargo fmt` and `cargo check` stay allowed (the release step needs `cargo check` for Cargo.lock).
"""

import json
import re
import sys

BLOCKED = re.compile(r"\bcargo(\s+\+\S+)?\s+(build|run|test|clippy|bench|doc|install)\b")

try:
    command = json.load(sys.stdin).get("tool_input", {}).get("command", "")
except (ValueError, AttributeError):
    sys.exit(0)

if BLOCKED.search(command):
    print(
        "Local cargo builds are off on this PC. Push a branch and let CI build "
        "(gh workflow run build.yml --ref <branch> for an exe). Only cargo fmt / cargo check run here.",
        file=sys.stderr,
    )
    sys.exit(2)
