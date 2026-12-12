"""Real loopback and SSE contracts, using only synthetic, temporary home directories."""
import argparse
from contextlib import contextmanager
from datetime import date
import hashlib
import http.client
import json
import math
import os
from pathlib import Path
import platform
import socket
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "docs/audit-20261212"))
import first_frame

FIXTURE = ROOT / "rust/contracts/macos.json"
SPEC = json.loads(FIXTURE.read_text())
WORK = SPEC["work"]


def save(path, value):
    path.parent.mkdir(exist_ok=True, parents=True)
    path.write_text(json.dumps(value))


def fresh_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def run_sql(path, sql, params):
    path.parent.mkdir(exist_ok=True, parents=True)
    db = sqlite3.connect(path)
    try:
        db.executescript(sql)
        for command, args in params:
            db.execute(command, args)
        db.commit()
    finally:
        db.close()


def seed(home):
    wb = home / ".workbuddy"
    sid = WORK["session"]
    now = int(time.time()*1000)
    row = dict(pid=os.getpid(), cwd="/never/expose/demo", sessionId=sid, lastHeartbeat=now)
    save(wb/"sessions/one.json", row)
    save(wb/"sessions/two.json", dict(row, sessionId="../escape"))
    save(wb/"sessions/three.json", dict(row, sessionId="pre", kind="prewarm"))
    save(wb/"projects/demo/other.jsonl", {"type":"message","cwd":"/never/expose/demo","text":"secret body"})
    save(wb/"tasks"/sid/"1.json", {"status":"completed"})
    save(wb/"tasks"/sid/"2.json", {"subject":WORK["step"],"status":"in_progress","updatedAt":now})
    save(wb/"tasks"/sid/"3.json", {"status":"invalid"})
    save(wb/"changes-index"/(sid+".json"), {"changes":[{"createdAt":now,"files":[
        {"filePath":"/never/expose/"+WORK["file"],"additions":5,"deletions":2,"diff":"secret body"}]}]})
    save(wb/"model-usage-transcripts.json",{"byDay":[dict(WORK["usage"],date=date.today().isoformat())],
        "byModel":[dict(WORK["usage"],model="/never/expose/model")]})
    h = home/".hermes"
    save(h/"gateway_state.json",{"gateway_state":"running","pid":os.getpid()})
    run_sql(h/"state.db","""
        CREATE TABLE sessions(id TEXT,model TEXT,cwd TEXT,started_at REAL,last_activity_at REAL,
          ended_at REAL,hidden INTEGER DEFAULT 0,archived INTEGER DEFAULT 0,message_count INTEGER DEFAULT 1,
          parent_session_id TEXT,source TEXT DEFAULT 'cli',title TEXT,profile_name TEXT DEFAULT 'sample',
          input_tokens INTEGER DEFAULT 7,output_tokens INTEGER DEFAULT 6,cache_read_tokens INTEGER,
          reasoning_tokens INTEGER,actual_cost_usd REAL DEFAULT 0.75,estimated_cost_usd REAL);
        CREATE TABLE session_admissions(target_session_id TEXT,status TEXT);
        INSERT INTO session_admissions VALUES('agent','started');
        INSERT INTO sessions(id,title,hidden) VALUES('hidden','secret body',1);
        """,[("INSERT INTO sessions(id,model,cwd,started_at,last_activity_at,title) VALUES(?,?,?,?,?,?)",
              ("agent","sample","/never/expose/demo",now/1000,now/1000,WORK["title"]))])
    run_sql(h/"kanban/boards"/WORK["board"]/"kanban.db","""
        CREATE TABLE tasks(id TEXT,status TEXT,title TEXT,assignee TEXT,priority INTEGER,
        completed_at REAL,started_at REAL,created_at REAL);
        INSERT INTO tasks(id,status,priority) VALUES('lower','done',1);
        """,[("INSERT INTO tasks(id,status,title,priority) VALUES('first','blocked',?,2)",(WORK["task"],))])


class Contracts(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home=Path(tmp.name)
        self.cfg=self.home/"config.json"
        self.port=fresh_port()
        self.env=dict(HOME=tmp.name, PATH="/usr/bin:/bin:/usr/sbin:/sbin", TMPDIR=tmp.name,
                      ANDROID_ADB_SERVER_PORT="1", PHONEBOX_NO_MENU_BAR="1", LANG="en_US.UTF-8")
        self.config={"deviceSerial":"fixture-none","updates":{"auto":False},
                     "lan":{"enabled":False,"token":"dummy","webhookToken":"dummy2"}}
        save(self.cfg,self.config)

    def command(self):
        return [BINARY,"--config",self.cfg,"--port",str(self.port)]

    @contextmanager
    def serving(self):
        with subprocess.Popen(self.command(),cwd=self.home,env=self.env,stdout=subprocess.DEVNULL,
                              stderr=subprocess.PIPE,text=True) as p:
            try:
                deadline=time.monotonic()+10
                while time.monotonic()<deadline:
                    if p.poll() is not None:
                        self.fail(p.stderr.read())
                    try:
                        info=self.get("info")
                        break
                    except ConnectionRefusedError:
                        time.sleep(0.01)
                else:
                    self.fail("Startup timeout")
                yield info
            finally:
                if p.poll() is None:
                    p.terminate()
                    try:
                        p.wait(5)
                    except subprocess.TimeoutExpired:
                        p.kill()
                        self.fail("Shutdown timeout")

    def get(self,api):
        c=http.client.HTTPConnection("127.0.0.1",self.port,timeout=4)
        try:
            c.request("GET","/api/"+api)
            resp=c.getresponse()
            self.assertEqual(resp.status,200,api)
            if api!="stream":
                return json.loads(resp.read())
            kind = None
            saw_state = False
            deadline=time.monotonic()+5
            while time.monotonic()<deadline:
                line=resp.readline()
                if not line:
                    break
                if line.startswith(b"event:"):
                    kind=line[6:].strip()
                if line.startswith(b"data:") and kind == b"state":
                    pc = json.loads(line[5:])["pc"]
                    self.assertGreater(pc["ramTotalGb"], 0)
                    self.assertGreaterEqual(pc["ramUsedGb"], 0)
                    self.assertGreaterEqual(pc["uptimeSec"], 0)
                    if pc.get("cpu") is not None:
                        self.assertIn(type(pc["cpu"]), (int, float))
                        self.assertTrue(0 <= pc["cpu"] <= 100)
                    saw_state = True
                if line.startswith(b"data:") and kind == b"work":
                    self.assertTrue(saw_state, "Expected a state frame before work")
                    return json.loads(line[5:])
            self.fail("Stream missing work event")
        finally:
            c.close()

    def emit(self, path="goto/next"):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=4)
        try:
            conn.request("POST", "/api/" + path, "{}", {"Content-Type": "application/json"})
            with conn.getresponse() as resp:
                self.assertEqual(resp.status, 200)
                return json.loads(resp.read())["seq"]
        finally:
            conn.close()

    @contextmanager
    def stream(self, cursor=None, device="panel0"):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        path = "/api/stream" + ("" if cursor is None else f"?ev={cursor}")
        try:
            conn.request("GET", path, headers={"x-phonebox-device": device})
            with conn.getresponse() as resp:
                self.assertEqual(resp.status, 200)
                def frames():
                    kind = None
                    for line in resp:
                        if line.startswith(b"event:"):
                            kind = line[6:].strip()
                        if line.startswith(b"data:") and kind in (b"state", b"event"):
                            yield kind, json.loads(line[5:])
                iterator = frames()
                kind, state = next(iterator)
                self.assertEqual(kind, b"state")
                yield state, iterator
        finally:
            conn.close()

    def check_commands(self, frames, expected):
        deadline = time.monotonic() + 5
        for seq in expected:
            for kind, frame in frames:
                self.assertLess(time.monotonic(), deadline)
                if kind == b"event":
                    self.assertEqual(frame["seq"], seq)
                    break
                self.assertLess(frame["evSeq"], seq, "cursor acknowledged an unseen command")
            else:
                self.fail("SSE ended before command delivery")

    def test_resume_filters_and_orders_history_before_live_commands(self):
        with self.serving():
            cursor = self.emit()
            private = self.emit("goto/demo?device=panel0")
            public = self.emit()
            state = self.get(f"state?ev={cursor}")
            self.assertNotIn("evGap", state)
            self.assertEqual([e["seq"] for e in state["events"]], [public])
            with self.stream(cursor) as (a, left), self.stream(cursor, "panel1") as (b, right):
                for first in (a, b):
                    self.assertEqual(first["evSeq"], cursor)
                    self.assertNotIn("evGap", first)
                    self.assertEqual(first["events"], [])
                live = self.emit()
                self.check_commands(left, [private, public, live])
                self.check_commands(right, [public, live])
            with self.stream() as (fresh, frames):
                self.assertEqual(fresh["evSeq"], live)
                self.assertNotIn("evGap", fresh)
                self.check_commands(frames, [self.emit()])

    def test_resume_reports_eviction_and_ahead_cursor(self):
        with self.serving():
            seqs = [self.emit() for _ in range(52)]
            state = self.get("state?ev=0")
            self.assertTrue(state["evGap"])
            self.assertEqual([e["seq"] for e in state["events"]], seqs[-50:])
            with self.stream(0) as (first, frames):
                self.assertTrue(first["evGap"])
                self.assertEqual(first["evSeq"], 0)
                self.check_commands(frames, seqs[-50:] + [self.emit()])
            current = self.get("state")["evSeq"]
            with self.stream(current + 100) as (first, frames):
                self.assertTrue(first["evGap"])
                self.assertEqual(first["evSeq"], current)
                self.check_commands(frames, [self.emit()])

    def test_required_contracts(self):
        self.assertEqual(SPEC["schema"],1)
        self.assertEqual(set(SPEC["hooks"]),{"claude","codex","pi","workbuddy","cursor"})
        with self.serving() as info:
            self.assertEqual(info["os"],SPEC["platform"])
            self.assertEqual([info["listeners"][k]["status"] for k in ["local","usb","lan"]],
                             ["ready","ready","off"])
            settings=self.get("settings")
            self.assertNotIn("token",settings["lan"])
            self.assertNotIn("webhookToken",settings["lan"])
            self.assertEqual(settings["deviceSerial"],SPEC["settings"]["deviceSerial"])
            self.assertEqual(settings["mqtt"]["passwordSet"],SPEC["settings"]["mqtt"]["passwordSet"])
            self.assertEqual(settings["pages"][0]["id"],SPEC["settings"]["pages"][0]["id"])
            apps=self.get("apps")
            for k,v in SPEC["apps"].items():
                self.assertEqual(apps[k],v)
            for app in apps["apps"]:
                self.assertRegex(app["id"],r"^[0-9a-f]{16}$")
            for name,keys in SPEC["hooks"].items():
                hook=self.get(name+"/hook")
                self.assertEqual(sorted(hook),sorted(keys),name)
                self.assertFalse(hook["installed"])

    def test_work_and_stream_privacy_transitions(self):
        seed(self.home)
        self.assertEqual(SPEC["features"],["off","active","counts","no_progress","no_sessions"])
        with self.serving():
            for feature in SPEC["features"]:
                with self.subTest(feature=feature):
                    on=feature not in ("off","no_sessions")
                    titles=feature=="active"
                    detail=feature in ("active","counts")
                    self.config.update(workBuddy=dict(sessions=on,showUsage=detail or feature=="no_sessions",
                        showProgress=detail or feature=="no_sessions",progressDetail="full",shareSessionTitles=titles),
                        hermes=dict(office=on,sessions=on,shareTaskTitles=titles,
                                    shareSessionTitles=titles,taskLimit=1))
                    save(self.cfg,self.config)
                    for api in ("work","stream"):
                        self.check_work(self.get(api),on,titles,detail)

    def test_independent_switches(self):
        seed(self.home)
        with self.serving():
            for office in (True, False):
                self.config.update(
                    hermes=dict(office=office, sessions=not office, shareSessionTitles=True,
                                shareTaskTitles=False),
                    workBuddy=dict(sessions=True, showUsage=office, showProgress=not office,
                                   shareSessionTitles=False, progressDetail="full"),
                )
                save(self.cfg, self.config)
                for api in ("work", "stream"):
                    with self.subTest(api=api, office=office):
                        frame = self.get(api)
                        text = json.dumps(frame)
                        self.assertEqual(bool(frame.get("hermes")), office)
                        self.assertEqual(WORK["title"] in text, not office)
                        self.assertNotIn(WORK["task"], text)
                        self.assertNotIn(WORK["file"], text)
                        self.assertNotIn(WORK["step"], text)
                        self.assertEqual(bool(frame["workbuddy"].get("usage")), office)
                        self.assertEqual(bool(frame["progress"]), not office)
                        self.assertEqual(bool(frame["changes"]), not office)

    def check_work(self,frame,on,titles,detail):
        rows={r["id"]:r for r in frame["sessions"]}
        text=json.dumps(frame)
        self.assertNotIn("secret body",text)
        self.assertNotIn("/never/expose",text)
        if not titles:
            for k in ("step","file","task","title"):
                self.assertNotIn(WORK[k],text)
        wb=frame["workbuddy"]
        self.assertEqual(wb["sessions"],on)
        sid="workbuddy:"+WORK["session"]
        if not on:
            self.assertEqual(rows,{})
            self.assertIsNone(frame.get("hermes"))
        else:
            self.assertEqual(set(rows),{sid,"workbuddy:other","hermes:agent"})
            self.assertEqual(rows[sid]["status"],"busy")
            self.assertEqual(rows["hermes:agent"]["status"],"busy")
            self.assertEqual(rows["hermes:agent"]["totalTokens"],13)
            h=frame["hermes"]
            self.assertTrue(h["online"])
            self.assertEqual(h["agents"][0]["tokens"],13)
            self.assertEqual(h["agents"][0]["status"],"busy")
            board=h["boards"][0]
            self.assertEqual(board["counts"],{"blocked":1,"done":1})
            self.assertEqual([t["id"] for t in board["tasks"]],["first"])
            if titles:
                self.assertEqual(board["tasks"][0]["title"],WORK["task"])
                self.assertEqual(rows["hermes:agent"]["title"],WORK["title"])
        if not detail:
            self.assertIsNone(wb.get("usage"))
            self.assertEqual(frame["progress"],{})
            self.assertEqual(frame["changes"],{})
        else:
            self.assertEqual(wb["usage"]["today"]["tokens"],123)
            self.assertEqual(wb["usage"]["models"][0]["name"],"model")
            self.assertEqual(wb["usage"]["month"]["calls"],2)
            steps=frame["progress"][sid]
            self.assertEqual([steps["done"],steps["total"],len(steps["steps"])],[1,2,2])
            changes=frame["changes"][sid]
            self.assertEqual([changes[k] for k in ("files","additions","deletions")],[1,5,2])
            if titles:
                self.assertEqual(steps["current"],WORK["step"])
                self.assertEqual(changes["names"][0]["name"],WORK["file"])
            else:
                self.assertEqual(changes["names"],[])

    def fail_start(self,message):
        p=subprocess.run(self.command(),cwd=self.home,env=self.env,text=True,capture_output=True,timeout=6)
        self.assertNotEqual(p.returncode,0)
        self.assertNotIn(" ready ",p.stdout)
        self.assertIn(message,p.stderr)

    def test_local_busy(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1",self.port))
            s.listen()
            self.fail_start("Cannot bind local HTTP")

    def test_lan_busy(self):
        with socket.socket() as s:
            # Match the wildcard listener exactly. Darwin can allow a specific
            # loopback address and a wildcard listener on the same port.
            s.bind(("0.0.0.0",0))
            s.listen()
            self.config["lan"].update(enabled=True,port=s.getsockname()[1])
            save(self.cfg,self.config)
            with self.serving() as info:
                self.assertEqual(info["listeners"]["lan"]["status"],"in-use")
                self.assertFalse(self.get("lan")["active"])

    def test_usb_certificate_failure(self):
        (self.home/"lan-cert.pfx").mkdir()
        with self.serving() as info:
            self.assertEqual(info["listeners"]["usb"]["status"],"certificate")
            self.assertIn("certificate",info["usbProblem"])

    def test_read_only_token_creation(self):
        save(self.cfg,{"lan":{}})
        before=self.cfg.read_bytes()
        self.home.chmod(0o555)
        try:
            self.fail_start("Cannot persist settings")
            self.assertEqual(before,self.cfg.read_bytes())
        finally:
            self.home.chmod(0o755)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("binary",type=Path)
    parser.add_argument("--samples",type=int,default=0)
    parser.add_argument("--out",type=Path)
    args=parser.parse_args()
    BINARY=args.binary.resolve(strict=True)
    result=unittest.TextTestRunner(verbosity=2).run(unittest.defaultTestLoader.loadTestsFromTestCase(Contracts))
    report=dict(tests=result.testsRun,failed=len(result.failures)+len(result.errors),passed=result.wasSuccessful(),
                sha256=hashlib.sha256(BINARY.read_bytes()).hexdigest(),
                fixture=hashlib.sha256(FIXTURE.read_bytes()).hexdigest(),platform=platform.platform(),
                revision=subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip(),
                rustc=subprocess.check_output(["rustc","-V"],text=True).strip(),python=platform.python_version())
    try:
        if args.samples>0:
            report["passed"]=False
            samples=[]
            report["frames"]=samples
            for _ in range(args.samples):
                samples.append(first_frame.check(BINARY,1))
            values=sorted(s["cpu_ms"] for s in samples)
            report.update(p50=statistics.median(values),p95=values[math.ceil(.95*len(values))-1])
            report["passed"]=result.wasSuccessful() and report["p95"]<=SPEC["first_cpu_p95_ms"]
    finally:
        if args.out:
            save(args.out,report)
    raise SystemExit(0 if report["passed"] else 1)
