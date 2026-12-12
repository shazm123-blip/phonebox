"""Run from ios/PhoneBox/build/Parity. Only an authenticated loopback simulator can read this snapshot."""
import http.client
import http.server
import json
import mimetypes
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import urllib.parse

os.umask(0o077)
if Path.cwd().name != "Parity" or Path.cwd().parent.name != "build":
    sys.exit("Use an empty build/Parity working directory")
base = Path(sys.argv[1]).resolve()
if not (base / "index.html").is_file() or Path("endpoint").exists():
    sys.exit("Expected the original www directory and no active capture")
token = secrets.token_hex(24)
cache = {}


def sample(key):
    c = http.client.HTTPConnection("127.0.0.1", 8765, timeout=12)
    c.request("GET", "/api/" + key, headers={"X-PhoneBox-Panel": "1", "X-PhoneBox-Platform": "ios"})
    r = c.getresponse()
    data = r.read()
    c.close()
    return r.status, r.getheader("Content-Type", "application/json"), data


for key in ["config", "state", "work", "quotas", "procs?top=200", "media"]:
    cache[key.split("?")[0]] = sample(key)
state = json.loads(cache["state"][2])
config = json.loads(cache["config"][2])["config"]
art = str((state.get("media") or {}).get("artId") or "")
if art and art != "0":
    cache["art"] = sample("art?id=" + urllib.parse.quote(art, safe=""))
w = config.get("weather", {})
if w.get("lat") is not None and w.get("lon") is not None:
    params = dict(latitude=w["lat"], longitude=w["lon"], timezone="auto",
                  current="temperature_2m,apparent_temperature,weather_code,is_day,relative_humidity_2m",
                  hourly="temperature_2m,weather_code,precipitation_probability,is_day",
                  daily="precipitation_probability_max,weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset")
    if w.get("model"):
        params["models"] = w["model"]
    url = "https://api.open-meteo.com/v1/forecast?" + urllib.parse.urlencode(params)
    data = subprocess.check_output(["curl", "-fsS", "--retry", "2", "--max-time", "25", url])
    cache["weather"] = 200, "application/json", data
for name, (status, _, body) in cache.items():
    print(name, status, len(body), flush=True)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def respond(self, status, kind, data):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path
        if not path.startswith("/" + token + "/"):
            return self.send_error(403)
        key = path.split("/", 2)[2]
        if key.startswith("agent/api/"):
            name = key[10:]
            if name in cache:
                return self.respond(*cache[name])
            return self.send_error(404)
        file = (base / key).resolve()
        if base in file.parents and file.is_file():
            return self.respond(200, mimetypes.guess_type(key)[0] or "application/octet-stream", file.read_bytes())
        self.send_error(404)

    def do_POST(self):
        if not self.path.startswith("/" + token + "/"):
            return self.send_error(403)
        key = self.path.split("/")[-1]
        if not re.fullmatch(r"(old|repeat|new|before|rect|check)[LP]\d{1,2}\.(png|json)", key):
            return self.send_error(404)
        count = int(self.headers["Content-Length"])
        if count > 24 * 1024 * 1024:
            return self.send_error(413)
        data = self.rfile.read(count)
        Path(key).write_bytes(data)
        print(key, len(data), flush=True)
        self.respond(200, "text/plain", b"")


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
Path("endpoint").write_text("http://127.0.0.1:%d/%s/" % (server.server_port, token))
server.serve_forever()
