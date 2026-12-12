"""macOS local comparison. Positional arguments: baseline, candidate, output directory."""
import ctypes
import hashlib
import http.client
import json
import math
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
AUDIT = ROOT / "docs/audit-20261212"
sys.path[:0] = [str(AUDIT), str(ROOT / "docs/p0-20261212")]
import first_frame
import measure
import recheck

EXPECTED = {"state": ["ts", "host", "cfgVersion"], "work": ["sessions", "workbuddy"],
            "info": ["version", "os"], "settings": ["pages"], "catalog": ["widgets"],
            "quotas": ["providers"], "procs?top=10": ["groups"], "push": ["items","version"]}


def fetch(port, path, shapes=None):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
    start = time.perf_counter()
    try:
        connection.request("GET", "/api/" + path, headers={"Connection": "close"})
        response = connection.getresponse()
        body = response.read()
        elapsed = round((time.perf_counter() - start) * 1000, 4)
        payload = json.loads(body)
        complete = isinstance(payload, dict) and all(k in payload for k in EXPECTED[path])
        if path=="state" and shapes is not None and path in shapes and not isinstance((payload.get("pc") or {}).get("cpu"), (int,float)):
            complete=False
        if shapes is not None:
            shapes[path] = sorted(payload) if isinstance(payload, dict) else type(payload).__name__
        return [path, response.status if complete else "incomplete", len(body), elapsed]
    except Exception as error:
        return [path, type(error).__name__, 0, None]
    finally:
        connection.close()


def cmd(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def distribution(values):
    return {"p50": statistics.median(values),
            **{f"p{p}": sorted(values)[math.ceil(len(values)*p/100)-1] for p in (95, 99)}}


def write(path, value):
    path.write_text(json.dumps(value, indent=1, ensure_ascii=False) + "\n")


def main():
    before, after, out = (Path(p).resolve() for p in sys.argv[1:])
    out.mkdir(exist_ok=True, parents=True)
    binaries = dict(before=before, after=after)
    inputs = cmd("git", "ls-files", "-co", "--exclude-standard", "--", "rust", "android/app/src/main/assets/www",
                 "agent/PhoneBox.Agent").splitlines()
    sources = {p: digest(ROOT/p) for p in inputs
               if (ROOT/p).is_file() and (not p.startswith("rust/") or p.endswith((".rs", ".m", ".toml", ".lock")))}
    write(out/"source-hashes.json", sources)
    data = dict(base=cmd("git", "rev-parse", "HEAD"), source_hash=digest(out/"source-hashes.json"),
                timestamp=time.strftime("%Y-%m-%dT%H:%M:%S%z"), os=platform.platform(),
                cpu=cmd("sysctl","-n","machdep.cpu.brand_string"), python=platform.python_version(),
                rustc=cmd("rustc","-V"), cargo=cmd("cargo","-V"), fields=measure.FIELDS,
                builds={k:dict(sha256=digest(v), bytes=v.stat().st_size, start_ms=[]) for k,v in binaries.items()},
                frames={"before":[],"after":[]}, runs=[])
    measure.fetch = fetch
    for i in range(5):
        for key in list(binaries)[::(-1)**i]:
            with measure.serve(binaries[key]) as (_,_,ms):
                data["builds"][key]["start_ms"].append(ms)
    for i in range(30):
        for key in (["before","after"] if i<5 else ["after"]):
            check = first_frame.check(binaries[key],1)
            data["frames"][key].append(check)
            print(key,i+1,check["cpu_ms"],flush=True)
            write(out/"raw.json",data)
    with tempfile.TemporaryDirectory() as tmp:
        lib=Path(tmp)/"meter.dylib"
        subprocess.run(["clang","-dynamiclib",AUDIT/"meter.c","-o",lib],check=True)
        measure.meter=ctypes.CDLL(str(lib))
        for name in ("before","after","after","before"):
            r=recheck.one(binaries[name],name)
            data["runs"].append(r)
            write(out/"raw.json",data)
            errors=[row for k in ("poll","burst") for row in r[k] if row[1]!=200]
            types=[x[1] for x in r["frames"]]
            print(name, len(types), errors[:2], flush=True)
            if (errors or len(r["poll"])!=120 or len(r["burst"])!=300 or
                    "work" not in types or types.count("state")<25 or any(t.startswith("error:") for t in types)):
                raise RuntimeError("Failed workload. See raw.json")
    result=recheck.combine(data,[])
    for name, entry in result.items():
        entry["start"]=distribution(data["builds"][name]["start_ms"])
        entry["frames_n"]=len(data["frames"][name])
        for metric in ("first_state_ms","cpu_ms"):
            entry[metric]=distribution([x[metric] for x in data["frames"][name]])
        entry["http_complete"]=entry["poll"]["n"]+entry["burst"]["n"]
        entry["error_rate"]=(entry["poll"]["errors"]+entry["burst"]["errors"])/entry["http_complete"]
        entry["first_poll_ms"]=statistics.median(r["poll"][0][3] for r in data["runs"] if r["name"]==name)
    write(out/"summary.json",result)
    if result["after"]["cpu_ms"]["p95"]>1200:
        raise RuntimeError("First valid CPU sample exceeded the 1.2 s budget")


if __name__=="__main__":
    main()
