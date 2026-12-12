"""Require explicit impact notes on Rust pull requests, without printing the PR body."""
import json
from pathlib import Path
import re
import sys

FIELDS = ("Outbound connections", "Permissions and access", "Existing settings and migration")


def missing_fields(body):
    text = re.sub(r"<!--.*?-->", "", body or "", flags=re.DOTALL)
    missing = []
    for field in FIELDS:
        values = re.findall(r"^[ \t]*-[ \t]+" + re.escape(field) + r":[ \t]*([^\r\n]*)",
                            text, re.MULTILINE | re.IGNORECASE)
        if not any(v.strip(" *_.-\t").lower() not in ("", "todo", "tbd") for v in values):
            missing.append(field)
    return missing


if __name__ == "__main__":
    event = json.loads(Path(sys.argv[1]).read_text())
    missing = missing_fields(event["pull_request"]["body"])
    if missing:
        sys.exit("Complete the Rust impact notes or write None for unchanged areas. Missing " +
                 ", ".join(missing))
