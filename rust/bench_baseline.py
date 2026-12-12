#!/usr/bin/env python3
"""
Reproducible macOS performance benchmark for PhoneBox Agent (.NET 10 vs Rust).
Measures on the same hardware, isolated config, and identical workload:
  1. Cold start time (median of 5 runs until GET /api/info -> 200 OK)
  2. Idle 30s steady-state: RSS (ps), Physical MEM, %CPU, Idle Wakeups/s, macOS Power score (top)
  3. Active 30s load: live /api/stream SSE + 4 requests/s polling (/api/state, /api/procs, /api/work, /api/quotas, /api/info)
     + 100-request burst (/api/settings, /api/catalog, /api/push) with p50/p95 HTTP latency
  4. Disk footprint of the published binary / bundle
"""
import argparse
import concurrent.futures
import hashlib
import math
import platform
from pathlib import Path
import json
import os
import re
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def parse_top_mem_mb(s: str) -> float:
    s = s.strip().rstrip("+-")
    m = re.match(r"^([0-9.]+)([BKMGT])$", s)
    if not m:
        return 0.0
    val, unit = float(m.group(1)), m.group(2)
    scale = {"B": 1 / 1048576, "K": 1 / 1024, "M": 1.0, "G": 1024.0, "T": 1048576.0}
    return val * scale[unit]


def sample_process(pid: int, duration_s: int) -> dict:
    """Sample process every 1s via macOS `top` (cpu, mem, idlew, power) and `ps` (rss)."""
    top_cmd = [
        "top", "-l", str(duration_s + 1), "-s", "1",
        "-pid", str(pid), "-stats", "pid,cpu,mem,idlew,power",
    ]
    rss_samples = []
    errors = []
    stop_ps = threading.Event()

    def ps_loop():
        while not stop_ps.is_set():
            try:
                out = subprocess.check_output(
                    ["ps", "-o", "rss=", "-p", str(pid)], text=True, stderr=subprocess.DEVNULL
                ).strip()
                if out:
                    rss_samples.append(int(out) / 1024.0)
            except Exception as exc:
                errors.append(type(exc).__name__)
                break
            stop_ps.wait(1.0)

    t = threading.Thread(target=ps_loop, daemon=True)
    t.start()
    try:
        top_out = subprocess.check_output(top_cmd, text=True, stderr=subprocess.DEVNULL)
    finally:
        stop_ps.set()
        t.join(timeout=2.0)
    if errors or not rss_samples or t.is_alive():
        raise RuntimeError(f"RSS sampling incomplete: {errors}")

    cpus, mems, idlews, powers = [], [], [], []
    pid_str = str(pid)
    first = True
    for line in top_out.splitlines():
        parts = line.split()
        if len(parts) >= 5 and parts[0] == pid_str:
            if first:
                # First sample in top -l has cumulative/zero delta; skip it
                first = False
                continue
            try:
                cpus.append(float(parts[1]))
                mems.append(parse_top_mem_mb(parts[2]))
                idlews.append(int(re.sub(r"[^0-9]", "", parts[3]) or "0"))
                powers.append(float(parts[4]))
            except ValueError as exc:
                raise RuntimeError("Invalid top sample") from exc
    if len(cpus) != duration_s:
        raise RuntimeError(f"Expected {duration_s} samples, got {len(cpus)}")

    def stats(xs):
        if not xs:
            return {"avg": 0.0, "max": 0.0, "p50": 0.0}
        return {
            "avg": round(statistics.mean(xs), 2),
            "max": round(max(xs), 2),
            "p50": round(statistics.median(xs), 2),
        }

    return {
        "samples": len(cpus),
        "cpu_pct": stats(cpus),
        "top_mem_mb": stats(mems),
        "ps_rss_mb": stats(rss_samples),
        "idle_wakeups_per_s": stats(idlews),
        "power_score": stats(powers),
    }


def wait_ready(port: int, timeout_s: float = 15.0) -> float:
    t0 = time.perf_counter()
    url = f"http://127.0.0.1:{port}/api/info"
    deadline = t0 + timeout_s
    while time.perf_counter() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=1.0) as resp:
                if resp.status == 200:
                    resp.read()
                    return (time.perf_counter() - t0) * 1000.0
        except Exception:
            time.sleep(0.01)
    raise TimeoutError(f"Server on port {port} did not become ready within {timeout_s}s")


def start_agent(cmd_template: list[str], config_path: str, port: int) -> subprocess.Popen:
    cmd = [
        c.replace("{port}", str(port)).replace("{config}", config_path)
        for c in cmd_template
    ]
    return subprocess.Popen(
        cmd,
        env=dict(os.environ, HOME=os.path.dirname(config_path), TMPDIR=os.path.dirname(config_path),
                 PHONEBOX_NO_MENU_BAR="1", ANDROID_ADB_SERVER_PORT="1"),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def stop_agent(proc: subprocess.Popen):
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
            proc.wait(timeout=5)
        except Exception:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except Exception:
                pass


def measure_cold_starts(cmd_template: list[str], runs: int = 5) -> dict:
    times = []
    for _ in range(runs):
        td = tempfile.mkdtemp(prefix="pb-cold-")
        try:
            cfg = os.path.join(td, "config.json")
            port = free_port()
            proc = start_agent(cmd_template, cfg, port)
            try:
                ms = wait_ready(port)
                times.append(round(ms, 1))
            finally:
                stop_agent(proc)
        finally:
            shutil.rmtree(td, ignore_errors=True)
        time.sleep(0.2)
    return {
        "runs_ms": times,
        "median_ms": round(statistics.median(times), 1),
        "min_ms": min(times),
        "max_ms": max(times),
    }


def run_active_workload(port: int, duration_s: int) -> dict:
    stop = threading.Event()
    sse_events = [0]
    failures = []
    valid_cpu_ms = []
    start = time.perf_counter()

    def sse_reader():
        req = urllib.request.Request(f"http://127.0.0.1:{port}/api/stream")
        try:
            with urllib.request.urlopen(req, timeout=duration_s + 5) as resp:
                while not stop.is_set():
                    line = resp.readline()
                    if not line:
                        if not stop.is_set():
                            failures.append("SSE closed early")
                        break
                    if line.startswith(b"data:"):
                        obj = json.loads(line[5:])
                        if (not valid_cpu_ms and isinstance(obj, dict)
                                and isinstance((obj.get("pc") or {}).get("cpu"), (int, float))):
                            valid_cpu_ms.append((time.perf_counter()-start)*1000)
                        sse_events[0] += 1
        except Exception as exc:
            failures.append(f"SSE: {type(exc).__name__}")

    poll_latencies = []

    def poll_loop():
        endpoints = ["/api/state", "/api/procs?top=10", "/api/work", "/api/quotas", "/api/info"]
        idx = 0
        while not stop.is_set():
            ep = endpoints[idx % len(endpoints)]
            idx += 1
            t0 = time.perf_counter()
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{port}{ep}", timeout=3.0) as resp:
                    json.load(resp)
                poll_latencies.append((time.perf_counter() - t0) * 1000.0)
            except Exception as exc:
                failures.append(f"{ep}: {type(exc).__name__}")
            stop.wait(0.25)  # 4 req/s across the 5 endpoints

    t_sse = threading.Thread(target=sse_reader, daemon=True)
    t_poll = threading.Thread(target=poll_loop, daemon=True)
    t_sse.start()
    t_poll.start()

    # Wait until the sampling duration finishes (caller samples process concurrently)
    time.sleep(duration_s)
    stop.set()
    t_poll.join(timeout=3.0)
    t_sse.join(timeout=2.0)
    if t_poll.is_alive() or t_sse.is_alive() or failures or not poll_latencies or not valid_cpu_ms:
        raise RuntimeError(f"Incomplete SSE/poll workload: {failures[:5]}, CPU samples {len(valid_cpu_ms)}")

    # Burst 100 fast requests to measure HTTP serving latency
    burst_ms = []
    for i in range(100):
        ep = ("/api/settings", "/api/catalog", "/api/push")[i % 3]
        t0 = time.perf_counter()
        with urllib.request.urlopen(f"http://127.0.0.1:{port}{ep}", timeout=3.0) as resp:
            json.load(resp)
        burst_ms.append((time.perf_counter() - t0) * 1000.0)

    burst_ms.sort()
    return {
        "sse_events_received": sse_events[0],
        "first_cpu_ms": valid_cpu_ms[0],
        "http_errors": len(failures),
        "poll_p95_ms": sorted(poll_latencies)[math.ceil(.95*len(poll_latencies))-1],
        "poll_p99_ms": sorted(poll_latencies)[math.ceil(.99*len(poll_latencies))-1],
        "poll_requests": len(poll_latencies),
        "poll_p50_ms": round(statistics.median(poll_latencies), 2) if poll_latencies else 0.0,
        "burst_100_p50_ms": round(statistics.median(burst_ms), 2),
        "burst_100_p95_ms": round(burst_ms[94], 2),
    }


def dir_size_mb(path: str) -> float:
    if os.path.isfile(path):
        return round(os.path.getsize(path) / (1024 * 1024), 2)
    total = 0
    for dp, _, fns in os.walk(path):
        for fn in fns:
            total += os.path.getsize(os.path.join(dp, fn))
    return round(total / (1024 * 1024), 2)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", required=True)
    ap.add_argument("--artifact", required=True, help="File or dir to measure disk footprint")
    ap.add_argument("--idle-secs", type=int, default=30)
    ap.add_argument("--active-secs", type=int, default=30)
    ap.add_argument("--cold-runs", type=int, default=5)
    ap.add_argument("--out", help="Write JSON output to path")
    ap.add_argument("cmd", nargs=argparse.REMAINDER, help="Command after -- (use {config} and {port})")
    args = ap.parse_args()

    cmd = args.cmd[1:] if args.cmd and args.cmd[0] == "--" else args.cmd
    if not cmd:
        ap.error("Provide command after --")

    binary = Path(shutil.which(cmd[0]) or cmd[0]).resolve(strict=True)
    result = {
        "name": args.name,
        "executable_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "base_commit": subprocess.check_output(["git","rev-parse","HEAD"],cwd=Path(__file__).parent,text=True).strip(),
        "python": platform.python_version(),
        "platform": platform.platform(),
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "artifact_size_mb": dir_size_mb(args.artifact),
    }

    print(f"[{args.name}] Measuring {args.cold_runs} cold starts...", file=sys.stderr)
    result["cold_start"] = measure_cold_starts(cmd, runs=args.cold_runs)

    td = tempfile.mkdtemp(prefix="pb-bench-")
    try:
        cfg = os.path.join(td, "config.json")
        port = free_port()
        proc = start_agent(cmd, cfg, port)
        try:
            wait_ready(port)
            # Warmup settle
            time.sleep(5.0)
            print(f"[{args.name}] Sampling idle ({args.idle_secs}s)...", file=sys.stderr)
            result["idle"] = sample_process(proc.pid, args.idle_secs)

            print(f"[{args.name}] Sampling active workload ({args.active_secs}s)...", file=sys.stderr)
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                job = pool.submit(run_active_workload, port, args.active_secs)
                result["active"] = sample_process(proc.pid, args.active_secs)
                result["workload"] = job.result(timeout=15)

            # Post-load memory check (5s later to see GC retention vs immediate drop)
            time.sleep(5.0)
            out = subprocess.check_output(
                ["ps", "-o", "rss=", "-p", str(proc.pid)], text=True
            ).strip()
            result["post_load_rss_mb"] = round(int(out) / 1024.0, 2) if out else 0.0
        finally:
            stop_agent(proc)
    finally:
        shutil.rmtree(td, ignore_errors=True)

    txt = json.dumps(result, indent=2, ensure_ascii=False)
    if args.out:
        with open(args.out, "w") as f:
            f.write(txt + "\n")
    print(txt)


if __name__ == "__main__":
    main()
