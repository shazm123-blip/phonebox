"""Measure concurrent local SSE panels, including a temporarily stalled reader."""
import argparse
import concurrent.futures
import contextlib
import ctypes
import hashlib
import http.client
import json
import os
from pathlib import Path
import platform
import socket
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
AUDIT = ROOT / "docs/audit-20261212"
sys.path.insert(0, str(AUDIT))
import measure
import summarize


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


def request(port, path, body=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        conn.request("POST" if body is not None else "GET", "/api/" + path,
                     json.dumps(body) if body is not None else None,
                     {"Content-Type": "application/json", "x-phonebox-device": "panel0"})
        reply = conn.getresponse()
        data = reply.read()
        require(reply.status == 200, f"{path}: HTTP {reply.status}")
        return json.loads(data)
    finally:
        conn.close()


@contextlib.contextmanager
def agent(binary, record):
    with tempfile.TemporaryDirectory() as home:
        cfg = Path(home) / "config.json"
        cfg.write_text(json.dumps({"deviceSerial": "panel-test-none", "updates": {"auto": False},
                                   "pages": [{"id": "home", "widgets": []}],
                                   "lan": {"enabled": False, "token": "sample", "webhookToken": "sample2"}}))
        env = dict(HOME=home, TMPDIR=home, PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="en_US.UTF-8",
                   PHONEBOX_NO_MENU_BAR="1", ANDROID_ADB_SERVER_PORT="1", PHONEBOX_STREAM_STATS="1")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        with tempfile.TemporaryFile() as log:
            proc = subprocess.Popen([binary, "--config", cfg, "--port", str(port)],
                                    env=env, cwd=home, stdout=subprocess.DEVNULL, stderr=log)
            try:
                end = time.monotonic() + 12
                while True:
                    try:
                        request(port, "info")
                        break
                    except ConnectionRefusedError:
                        require(proc.poll() is None and time.monotonic() < end, "Agent startup failed")
                        time.sleep(.01)
                yield port, proc.pid
            finally:
                proc.terminate()
                try:
                    proc.wait(8)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    raise
                log.seek(0)
                record["queues"] = [dict((k, int(v)) for k, v in
                    (pair.split("=") for pair in line.split()[1:]))
                    for line in log.read().decode(errors="replace").splitlines()
                    if line.startswith("stream_stats ")]
                require(proc.returncode == 0, "Agent failed to stop cleanly")


def panel(port, number, slow, start, duration, ready):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=duration + 6)
    state_count = 0
    cpu_at = None
    commands = []
    received = []
    seen_work = False
    try:
        conn.connect()
        if slow:
            conn.sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
        opened = time.monotonic()
        conn.request("GET", "/api/stream", headers={
            "x-phonebox-platform": "ios" if number % 2 == 0 else "android",
            "x-phonebox-device": f"panel{number}", "Accept": "text/event-stream"})
        resp = conn.getresponse()
        require(resp.status == 200, f"stream {resp.status}")
        kind = None
        while time.monotonic() < start + duration:
            line = resp.readline()
            require(line, "SSE ended early")
            if line.startswith(b"event:"):
                kind = line[6:].strip()
            if not line.startswith(b"data:"):
                continue
            value = json.loads(line[5:])
            if kind == b"state":
                state_count += 1
                cpu = (value.get("pc") or {}).get("cpu")
                if cpu_at is None and type(cpu) in (int, float):
                    cpu_at = round((time.monotonic()-opened)*1000, 3)
            elif kind == b"work":
                seen_work = "sessions" in value
            elif kind == b"event":
                commands.append(value["seq"])
                received.append(time.monotonic())
            if cpu_at is not None and seen_work and not ready.is_set():
                ready.set()
                if slow:
                    time.sleep(3)
        require(ready.is_set() and state_count >= 3, f"panel {number} missing CPU, work or state")
        return dict(states=state_count, cpu_ms=cpu_at, commands=commands, received=received)
    finally:
        conn.close()


def send_commands(port, ready, stalled):
    for event in ready:
        require(event.wait(4), "Client not ready")
    commands = []
    # Large synthetic notifications fill the stalled connection's TCP window.
    for i in range(88 if stalled else 12):
        sent = time.monotonic()
        targeted = i % 9 == 0
        if targeted:
            frame = request(port, "goto/demo?device=panel0", {})
        elif stalled:
            frame = request(port, "notify", {"text": str(i) + "x"*49152})
        else:
            frame = request(port, "goto/next", {})
        commands.append((frame["seq"], targeted, sent))
    return commands


def run(binary, count, stalled, duration, record):
    with agent(binary, record) as (port, pid):
        time.sleep(2)
        ready = [threading.Event() for _ in range(count)]
        with concurrent.futures.ThreadPoolExecutor(max_workers=count+1) as pool:
            start = time.monotonic()
            jobs = [pool.submit(panel, port, i, stalled and i == 0, start, duration, ready[i])
                    for i in range(count)]
            emitted = pool.submit(send_commands, port, ready, stalled)
            samples = []
            values = (ctypes.c_double * 7)()
            for i in range(duration*10+1):
                time.sleep(max(0, start + i/10 - time.monotonic()))
                require(measure.meter.read_sample(pid, values) == 0, "proc_pid_rusage failed")
                samples.append([time.monotonic()-start, *values])
            record["samples"] = samples
            record["resources"] = summarize.phase(samples)
            record["rss_peak"] = max(row[2] for row in samples)
            record["phys_peak"] = max(row[3] for row in samples)
            record["panels"] = [job.result() for job in jobs]
            expected = emitted.result()
            for i, client in enumerate(record["panels"]):
                routed = [(seq, sent) for seq, private, sent in expected if i == 0 or not private]
                client["latency_ms"] = [round((t - sent) * 1000, 3)
                                        for t, (_, sent) in zip(client.pop("received"), routed)]
                require(client["commands"] == [seq for seq, _ in routed],
                        f"Panel {i} lost, reordered or received an unintended command")
            require(max(abs(s[0]-i/10) for i,s in enumerate(samples)) < .25, "Sampling interrupted")
            if record["build"] == "p3" and duration >= 70:
                require(time.monotonic() - expected[-1][2] > 61, "Insufficient time for replay expiry")
                state = request(port, "state?ev=0")
                require(state.get("evGap") and state["events"] == [] and state["evSeq"] == expected[-1][0],
                        "Expired commands replayed or missing gap signal")
                record["expiry_checked"] = True
            # Leave time for TCP close to reach the stream producer before shutdown.
            time.sleep(.25)
    if record["build"] != "p1":
        queues = record["queues"]
        require(len(queues) == count, "Incomplete queue telemetry")
        require(all(0 < q["peak"] <= 32 and q["lagged"] == 0 for q in queues), "Queue or broadcast limit")
        if count == 8:
            require(sum(q["shared"] for q in queues) > 0, "No shared frames")
    record["passed"] = True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=1, choices=range(1, 11))
    parser.add_argument("--seconds", type=int, default=10, choices=range(8, 121))
    parser.add_argument("--generation", type=int, default=3, choices=[2, 3])
    parser.add_argument("--slow-only", action="store_true", help="Run only the 8-panel stalled case")
    args = parser.parse_args()
    builds = {f"p{args.generation}": args.candidate.resolve(strict=True)}
    if args.baseline:
        builds = {f"p{args.generation - 1}": args.baseline.resolve(strict=True), **builds}
    result = dict(revision=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                  sha256={k: hashlib.sha256(b.read_bytes()).hexdigest() for k,b in builds.items()},
                  os=platform.platform(), python=platform.python_version(), fields=measure.FIELDS,
                  seconds=args.seconds, rounds=args.rounds, runs=[])
    with tempfile.TemporaryDirectory() as tmp:
        lib = Path(tmp)/"meter.dylib"
        subprocess.run(["clang", "-dynamiclib", AUDIT/"meter.c", "-o", lib], check=True)
        measure.meter = ctypes.CDLL(str(lib))
        scenarios = [(8, True)] if args.slow_only else [(1, False), (3, False), (8, False), (8, True)]
        for j in range(args.rounds):
            for count, stalled in scenarios:
                for name in list(builds)[::(-1)**j]:
                    r = dict(build=name, clients=count, slow=stalled, passed=False)
                    result["runs"].append(r)
                    try:
                        run(builds[name], count, stalled, args.seconds, r)
                    finally:
                        args.out.write_text(json.dumps(result, ensure_ascii=False) + "\n")
                    print(name, count, stalled, round(r["rss_peak"], 2),
                          [q["peak"] for q in r["queues"]], flush=True)


if __name__ == "__main__":
    main()
