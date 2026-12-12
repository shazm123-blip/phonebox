"""Recompute the two-round P1/P2 comparison from per-process and per-panel records."""
from pathlib import Path
from statistics import mean
import hashlib
import json
import math
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "audit-20261212"))
import summarize


def check(condition, reason):
    if not condition:
        raise ValueError(reason)


def aggregate(runs, name, count, slow, seconds):
    records = [r for r in runs if r["build"] == name and r["clients"] == count and r["slow"] == slow]
    check(len(records) == 2, "Expected two complete runs")
    queues = []
    clients = []
    for row in records:
        samples = row["samples"]
        check(row["passed"] and len(samples) == 10 * seconds + 1, "Incomplete samples")
        check(max(abs(sample[0]-i/10) for i, sample in enumerate(samples)) < .25, "Sample delay")
        check(row["resources"] == summarize.phase(samples), "Resource summary")
        check(row["rss_peak"] == max(v[2] for v in samples), "RSS")
        check(row["phys_peak"] == max(v[3] for v in samples), "Physical footprint")
        check(len(row["panels"]) == count, "Missing panel")
        if name == "p2":
            check(len(row["queues"]) == count, "Missing queue")
            check(all(0 < q["peak"] <= 32 and q["lagged"] == 0 for q in row["queues"]), "Queue bounds")
            queues.extend(row["queues"])
        for i, client in enumerate(row["panels"]):
            expected = [j+1 for j in range(88 if slow else 12) if i == 0 or j % 9 != 0]
            check(client["commands"] == expected, "Wrong sequence or device")
            check(client["cpu_ms"] > 0 and client["states"] >= 3, "Missing telemetry")
            clients.append(client)
    result = dict(cpu_pct=mean(r["resources"]["cpu_pct"] for r in records),
                  mW=mean(r["resources"]["mW"] for r in records),
                  rss_peak=max(r["rss_peak"] for r in records),
                  phys_peak=max(r["phys_peak"] for r in records),
                  commands=sum(len(c["commands"]) for c in clients),
                  cpu_p95_ms=sorted(c["cpu_ms"] for c in clients)[math.ceil(.95*len(clients))-1])
    if queues:
        built = sum(q["built"] for q in queues)
        shared = sum(q["shared"] for q in queues)
        result.update(queue_peak=max(q["peak"] for q in queues), built=built, shared=shared,
                      merged=sum(q["merged"] for q in queues), reuse_pct=100*shared/(built+shared))
    return result


def main():
    raw = json.loads((HERE / "panels.json").read_text())
    check(len(raw["runs"]) == 16, "Expected 16 runs")
    for name, arg in zip(("p1", "p2"), sys.argv[1:]):
        check(raw["sha256"][name] == hashlib.sha256(Path(arg).read_bytes()).hexdigest(), name)
    result = {label: {k: aggregate(raw["runs"], k, n, slow, raw["seconds"]) for k in ("p1","p2")}
              for label,n,slow in [("1",1,False),("3",3,False),("8",8,False),("8-slow",8,True)]}
    saved = HERE / "summary.json"
    if saved.exists():
        check(result == json.loads(saved.read_text()), "Summary mismatch")
    else:
        saved.write_text(json.dumps(result, indent=2) + "\n")
    print("PASS: process samples, per-device command order, queue depth and resource summaries")


if __name__ == "__main__":
    main()
