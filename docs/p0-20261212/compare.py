"""Repeat the audit workload against two local Rust binaries (before, after)."""
from pathlib import Path
import json
import os
import subprocess
import sys

HERE = Path(__file__).resolve().parent
AUDIT = HERE.parent / "audit-20261212"
NAMES = {"net": "before", "rust": "after"}


def write(name, obj):
    (HERE / name).write_text(json.dumps(obj, indent=1, ensure_ascii=False) + "\n")


def run(tool, *paths, **options):
    return subprocess.run([sys.executable, "-B", AUDIT / tool, *paths], check=True, **options)


def main():
    if len(sys.argv) != 3:
        raise SystemExit("Usage: python3 compare.py BEFORE_BIN AFTER_BIN")
    files = [Path(p).resolve(strict=True) for p in sys.argv[1:]]
    # Reuse the original sampler unchanged. Its two position labels were net and rust.
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        run("measure.py", *files, tmp / "raw.json")
        run("first_frame.py", *files, tmp / "frames.json")
        output = run("check_cli.py", *files, capture_output=True, text=True).stdout
        write("cli.json", {NAMES[key]: json.loads(row)
                           for key, row in (line.split(" ", 1) for line in output.splitlines())})
        sys.path.insert(0, str(AUDIT))
        import summarize
        summarize.here = tmp
        # summarize() also reads a separate historical observation. Exclude it from this A/B.
        os.symlink(AUDIT / "live.json", tmp / "live.json")
        summary = summarize.summarize()
        frames = summarize.read("frames.json")
        raw = summarize.read("raw.json")
        for sample in raw["runs"]:
            sample["name"] = NAMES[sample["name"]]
        raw["builds"] = {v: raw["builds"][k] for k, v in NAMES.items()}
        write("raw.json", raw)
        write("frames.json", {v: frames[k] for k, v in NAMES.items()})
        write("summary.json", {v: summary[k] for k, v in NAMES.items()})


if __name__ == "__main__":
    main()
