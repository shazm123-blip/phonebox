"""Verify archived P3 results against raw samples and optional local binaries."""
from pathlib import Path
from statistics import mean, median
import hashlib
import json
import math
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "audit-20261212"))
import summarize


def read(name):
    return json.loads((HERE / (name + ".json")).read_text())


def check(value, message):
    if not value:
        raise ValueError(message)


def p95(values):
    return sorted(values)[math.ceil(.95 * len(values)) - 1]


def aggregate(data, build, clients, slow):
    runs = [r for r in data["runs"] if (r["build"], r["clients"], r["slow"]) == (build, clients, slow)]
    check(len(runs) == data["rounds"], "Incomplete case")
    active, paused, first, queues = [], [], [], []
    for run in runs:
        samples = run["samples"]
        check(run["passed"] and len(samples) == data["seconds"] * 10 + 1, "Missing samples")
        check(max(abs(row[0] - i / 10) for i, row in enumerate(samples)) < .25, "Interrupted sampling")
        check(summarize.phase(samples) == run["resources"], "Incorrect rates")
        check(run["rss_peak"] == max(row[2] for row in samples), "RSS peak")
        check(run["phys_peak"] == max(row[3] for row in samples), "Footprint peak")
        check(len(run["panels"]) == len(run["queues"]) == clients, "Panel count")
        queues.extend(run["queues"])
        for i, panel in enumerate(run["panels"]):
            expected = [n+1 for n in range(88 if slow else 12) if not i or n % 9]
            check(panel["commands"] == expected, "Missing, misrouted or unordered command")
            check(panel["cpu_ms"] > 0 and panel["states"] >= 3, "State samples")
            first.append(panel["cpu_ms"])
            latencies = panel["latency_ms"]
            check(len(latencies) == len(expected) and min(latencies) >= 0, "Latency count or sign")
            (paused if slow and i == 0 else active).extend(latencies)
    check(all(0 < q["peak"] <= 32 and not q["lagged"] for q in queues), "Queue bounds")
    result = dict(cpu_pct=mean(r["resources"]["cpu_pct"] for r in runs),
                  mW=mean(r["resources"]["mW"] for r in runs),
                  rss_peak=max(r["rss_peak"] for r in runs),
                  phys_peak=max(r["phys_peak"] for r in runs),
                  queue_peak=max(q["peak"] for q in queues),
                  commands=len(active) + len(paused), cpu_p95_ms=p95(first),
                  active_p95_ms=p95(active))
    if paused:
        result["paused_p95_ms"] = p95(paused)
    return result


def main():
    raw, soak, contracts, checks = map(read, ("panels", "soak", "contracts", "checks"))
    check(raw["rounds"] == 2 and raw["seconds"] == 10 and len(raw["runs"]) == 16, "Paired run count")
    check(soak["seconds"] == 90 and len(soak["runs"]) == 1 and soak["runs"][0]["expiry_checked"],
          "Expected 90-second expiry check")
    check(contracts["sha256"] == raw["sha256"]["p3"] == soak["sha256"]["p3"], "P3 program mismatch")
    baseline = HERE.parent / "p2-20261212" / "contracts.json"
    check(raw["sha256"]["p2"] == json.loads(baseline.read_text())["sha256"], "P2 program mismatch")
    check(len(sys.argv) in (1, 3), "Usage: verify.py [P2_BINARY P3_BINARY]")
    for build, path in zip(("p2", "p3"), sys.argv[1:]):
        check(hashlib.sha256(Path(path).read_bytes()).hexdigest() == raw["sha256"][build], build)
    check(len(checks) == 42 and all(c["exit"] == 0 for c in checks.values()), "Build or tests")
    first = [r["cpu_ms"] for r in contracts["frames"]]
    check(contracts["passed"] and len(first) == 30 and p95(first) == contracts["p95"] <= 1200, "CPU budget")
    result = {label: {build: aggregate(raw, build, count, slow) for build in ("p2", "p3")}
              for label, count, slow in [("1",1,False),("3",3,False),("8",8,False),("8-slow",8,True)]}
    long = result["soak"] = aggregate(soak, "p3", 8, True)
    samples = soak["runs"][0]["samples"]
    long["rss_10_20"] = median(row[2] for row in samples[100:200])
    long["rss_80_90"] = median(row[2] for row in samples[800:900])
    long["min_states"] = min(p["states"] for p in soak["runs"][0]["panels"])
    saved = HERE / "summary.json"
    if saved.exists():
        check(result == read("summary"), "Archived results disagree")
    else:
        saved.write_text(json.dumps(result, indent=2) + "\n")
    print("PASS: local builds, process samples, queues, delivery, latency and replay expiry")


if __name__ == "__main__":
    main()
