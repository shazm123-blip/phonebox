"""Check sustained energy and latency using the same two binaries as raw.json."""
import ctypes
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
bench = runpy.run_path(str(ROOT / "rust/bench-compare.py"))
measure = bench["measure"]
measure.fetch = bench["fetch"]
stats = bench["recheck"].summarize


def valid(run):
    frames = [f[1] for f in run["frames"]]
    return (len(run["poll"]) == 240 and all(r[1] == 200 for r in run["poll"])
            and len(run["samples"]) == 61
            and all(abs(x[0]-i) <= .25 for i, x in enumerate(run["samples"]))
            and frames.count("state") >= 55 and "work" in frames
            and not any(t.startswith("error:") for t in frames))


def main(before, after, out, resume=None):
    metadata = json.loads((out / "raw.json").read_text())
    builds = {"before": before, "after": after}
    hashes = {k: bench["digest"](v) for k, v in builds.items()}
    for key, sha in hashes.items():
        if sha != metadata["builds"][key]["sha256"]:
            raise ValueError("Build differs from raw.json")
    runs = []
    order = ["after", "before", "before", "after"]
    if resume:
        prior = json.loads(resume.read_text())
        if prior["sha256"] != hashes:
            raise ValueError("Resume requires identical binaries")
        for prior_run in prior["runs"]:
            if not valid(prior_run):
                break
            if prior_run["name"] != order[len(runs)]:
                raise ValueError("Unexpected run order")
            runs.append(prior_run)
    result = dict(sha256=hashes, fields=measure.FIELDS, runs=runs)
    if resume:
        result.update(resumed_from=resume.name, reused=len(runs))
    with tempfile.TemporaryDirectory() as tmp:
        lib = Path(tmp) / "meter.dylib"
        subprocess.run(["clang", "-dynamiclib", bench["AUDIT"] / "meter.c", "-o", lib], check=True)
        measure.meter = ctypes.CDLL(str(lib))
        for key in order[len(runs):]:
            run = dict(name=key, poll=[], frames=[], keys={})
            with measure.serve(builds[key]) as (port, pid, _):
                time.sleep(5)
                samples = run["samples"] = measure.phase(pid, port, 60, run)
            runs.append(run)
            run["full"] = stats.phase(samples)
            run["steady"] = stats.phase(samples[5:])
            bench["write"](out / "steady.json", result)
            if not valid(run):
                raise RuntimeError("Interrupted workload")
            print(key, run["full"]["mW"], run["steady"]["mW"], flush=True)
    result["summary"] = {
        key: {**{phase: stats.avg([r[phase] for r in runs if r["name"] == key])
                 for phase in ["full", "steady"]},
              "poll": stats.latency([v for r in runs if r["name"] == key for v in r["poll"]])}
        for key in builds
    }
    bench["write"](out / "steady.json", result)


if __name__ == "__main__":
    main(*(Path(p).resolve() for p in sys.argv[1:]))
