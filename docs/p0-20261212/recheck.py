"""Repeat one pair in reverse order. Recompute pooled tail latencies from every request."""
import ctypes
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
AUDIT = HERE.parent / "audit-20261212"
sys.path.insert(0, str(AUDIT))
import measure
import summarize


def save(name, value):
    (HERE / name).write_text(json.dumps(value, indent=1) + "\n")


def one(file, name):
    t = time.monotonic()
    r = dict(name=name, poll=[], frames=[], keys={})
    with measure.serve(file) as (port, pid, _):
        time.sleep(5)
        r["idle"] = measure.phase(pid, port, 20)
        r["active"] = measure.phase(pid, port, 30, r)
        r["burst"] = [measure.fetch(port, measure.BURST[i % 3], r["keys"]) for i in range(300)]
        time.sleep(5)
        r["post"] = measure.phase(pid, port, 0)[0]
    r["wall_seconds"] = time.monotonic() - t
    if not 60 <= r["wall_seconds"] <= 70 or any(
        abs(row[0] - i) > 0.25 for key in ("idle", "active") for i, row in enumerate(r[key])
    ):
        raise RuntimeError("Sampling interrupted")
    return r


def combine(raw, extra):
    summary = {}
    for name in ("before", "after"):
        runs = [r for r in raw["runs"] + extra if r["name"] == name]
        entry = summary[name] = {}
        for key in ("idle", "active"):
            entry[key + "_runs"] = [summarize.phase(r[key]) for r in runs]
            entry[key] = summarize.avg(entry[key + "_runs"])
        for key in ("poll", "burst"):
            requests = [value for r in runs for value in r[key]]
            entry[key] = summarize.latency(requests)
            for path in sorted({r[0] for r in requests}):
                entry[path] = summarize.latency([r for r in requests if r[0] == path])
    return summary


if __name__ == "__main__":
    raw = json.loads((HERE / "raw.json").read_text())
    if len(sys.argv) == 3:
        with tempfile.TemporaryDirectory() as d:
            lib = Path(d) / "meter.dylib"
            subprocess.run(["clang", "-dynamiclib", AUDIT / "meter.c", "-o", lib], check=True)
            measure.meter = ctypes.CDLL(str(lib))
            extra = []
            for name, path in [("after", sys.argv[2]), ("before", sys.argv[1])]:
                file = Path(path).resolve(strict=True)
                if hashlib.sha256(file.read_bytes()).hexdigest() != raw["builds"][name]["sha256"]:
                    raise RuntimeError("Binary differs from initial run")
                extra.append(one(file, name))
                print(name, extra[-1]["wall_seconds"], flush=True)
            save("reverse.json", extra)
    else:
        extra = json.loads((HERE / "reverse.json").read_text())
    save("combined.json", combine(raw, extra))
