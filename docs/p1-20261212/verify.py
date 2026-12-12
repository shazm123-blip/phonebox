"""Cross-check the saved P1 measurements and optional local executables."""
from pathlib import Path
import json
import sys
import runpy

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
bench = runpy.run_path(str(ROOT / "rust/bench-compare.py"))
valid = runpy.run_path(str(HERE / "steady.py"))["valid"]


def read(name):
    return json.loads((HERE / (name + ".json")).read_text())


def check(ok, message):
    if not ok:
        raise ValueError(message)


def main():
    raw, summary = read("raw"), read("summary")
    checks, contracts, steady = read("checks"), read("contracts"), read("steady")
    check(len(sys.argv) in (1, 3), "Optional arguments are the P0 and P1 executables")
    check(raw["source_hash"] == bench["digest"](HERE / "source-hashes.json"), "Source index mismatch")
    check(contracts["revision"] == raw["base"], "Revision mismatch")
    check(contracts["sha256"] == raw["builds"]["after"]["sha256"], "Wrong tested executable")
    check(contracts["passed"] and len(contracts["frames"]) == 30, "Required contract tests")
    check(contracts["p95"] == bench["distribution"]([r["cpu_ms"] for r in contracts["frames"]])["p95"]
          <= 1200, "First valid CPU budget")
    check(all(result["exit"] == 0 for result in checks.values()), "Failed checks")
    for kind in ("fmt", "clippy", "test"):
        check(len([key for key in checks if key.endswith("." + kind)]) == 12, kind)
    check(checks["contracts"]["tests"] == contracts["tests"], "Contract count mismatch")
    check([r["name"] for r in raw["runs"]] == ["before","after","after","before"], "Main order")
    check([r["name"] for r in steady["runs"]] == ["after","before","before","after"], "Extended order")
    check(all(valid(r) for r in steady["runs"]), "Incomplete extended workload")
    interrupted = read("steady-interrupted")
    check(not valid(interrupted["runs"][-1]), "Missing failure record")
    check(steady["runs"][:steady["reused"]] == interrupted["runs"][:steady["reused"]], "Wrong resume point")
    combined = bench["recheck"].combine(raw, [])
    for i, key in enumerate(("before", "after")):
        sha = raw["builds"][key]["sha256"]
        check(sha == steady["sha256"][key], "Different binaries for extended test")
        if len(sys.argv) == 3:
            check(sha == bench["digest"](Path(sys.argv[i+1])), "Local executable changed")
        for metric, value in combined[key].items():
            check(summary[key][metric] == value, "Recalculation mismatch for " + metric)
        check(summary[key]["error_rate"] == 0 and summary[key]["http_complete"] == 840, "Main HTTP")
        for metric in ("cpu_ms", "first_state_ms"):
            check(summary[key][metric] == bench["distribution"]([r[metric] for r in raw["frames"][key]]),
                  "First frame mismatch")
        stats = bench["recheck"].summarize
        runs = [r for r in steady["runs"] if r["name"] == key]
        for field, offset in (("steady", 5), ("full", 0)):
            avg = stats.avg([stats.phase(r["samples"][offset:]) for r in runs])
            check(avg == steady["summary"][key][field], "Sustained power mismatch")
        check(stats.latency([v for r in runs for v in r["poll"]]) == steady["summary"][key]["poll"],
              "Sustained latency mismatch")
    print("PASS: P1 tests, source index, build identities and benchmark summaries")


if __name__ == "__main__":
    main()
