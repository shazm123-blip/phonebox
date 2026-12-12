"""Black-box macOS agent regression tests. All settings and downloads are disposable."""
import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import socket
import stat
import subprocess
import tempfile
import time
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
REPO = "shazm123-blip/phonebox"


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return str(sock.getsockname()[1])


def mode(path):
    return stat.S_IMODE(path.stat().st_mode)


class Installer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = dict(HOME=tmp.name, TMPDIR=tmp.name, PATH="/usr/bin:/bin:/usr/sbin:/sbin",
                        PHONEBOX_NO_MENU_BAR="1", ANDROID_ADB_SERVER_PORT="1", LANG="en_US.UTF-8")
        self.base = self.home / "Library/Application Support/PhoneBox"
        self.cfg = self.home / "settings" / "config.json"
        self.cfg.parent.mkdir()
        self.bak = self.cfg.with_suffix(".json.bak")
        self.report = self.home / "ports"
        self.usb = self.home / "serials"

    def invoke(self, *args, ok=True, default=False):
        cmd = [BIN, "--print-install-dir"]
        if not default:
            cmd.extend(["--config", self.cfg])
        res = subprocess.run([*cmd, *args], cwd=self.home, env=self.env,
                             capture_output=True, text=True, timeout=10)
        self.assertEqual(res.returncode, 0 if ok else 1, (args, res.stderr))
        if ok:
            self.assertEqual(res.stdout.strip(), str(self.base / "app"))
        else:
            self.assertTrue(res.stderr.strip(), args)

    def test_empty_home(self):
        self.invoke("--write-port", self.report, "--write-ignored-usb", self.usb, default=True)
        self.assertEqual(self.usb.read_bytes(), b"")
        self.assertEqual(self.report.read_text().splitlines()[:2], ["saved=8765", "port=8765"])
        self.assertFalse((self.base / "config.json").exists())
        port = free_port()
        self.invoke("--save-port", port, default=True)
        cfg = self.base / "config.json"
        self.assertEqual(json.loads(cfg.read_text())["port"], int(port))
        self.assertEqual(mode(cfg), 0o600)

    def test_legacy_config_and_mixed_case(self):
        old = '\ufeff{//legacy\n"Port":17890,"IgnoredDeviceSerials":[" a ","a","b","c d",null],\n' \
              '"lan":{"token":"keep","webhookToken":"also-keep"},"custom":123,}'
        self.cfg.write_text(old)
        self.cfg.chmod(0o644)
        port = free_port()
        self.invoke("--write-port", self.report, "--wanted-port", port, "--write-ignored-usb", self.usb)
        self.assertEqual(self.report.read_text(), f"saved=17890\nport={port}\n")
        self.assertEqual(self.usb.read_text(), "a\nb\n")
        self.assertEqual(mode(self.usb), 0o600)
        self.invoke("--write-ignored-usb", self.usb, ok=False)
        self.assertEqual(self.usb.read_text(), "a\nb\n")
        self.assertEqual(mode(self.cfg), 0o644)
        self.invoke("--save-port", port)
        saved = json.loads(self.cfg.read_text())
        self.assertEqual(saved["port"], int(port))
        self.assertNotIn("Port", saved)
        self.assertEqual(saved["custom"], 123)
        self.assertEqual(saved["lan"]["token"], "keep")
        self.assertEqual(saved["lan"]["webhookToken"], "also-keep")
        self.assertEqual(self.bak.read_text(), old)
        self.assertEqual([mode(self.cfg), mode(self.bak)], [0o600, 0o600])

    def test_invalid_args_and_protected_paths(self):
        self.cfg.write_text('{"port":17890}')
        self.bak.write_text("original")
        for arg in ["abc", "+1024", " 8080", "1023", "6000", "65536", ""]:
            self.invoke("--save-port", arg, ok=False)
        self.invoke("--write-port", self.report, "--wanted-port", "abc", ok=False)
        self.invoke("--save-port", ok=False)
        self.invoke("--write-port", ok=False)
        self.invoke("--write-port", self.cfg, ok=False)
        os.link(self.bak, self.report)
        self.invoke("--write-port", self.report, ok=False)
        self.assertEqual(self.cfg.read_text(), '{"port":17890}')
        self.assertEqual(self.bak.read_text(), "original")

    def test_malformed_settings_are_not_replaced(self):
        for contents in ["{", "null", "[]"]:
            self.cfg.write_text(contents)
            self.invoke("--save-port", free_port(), ok=False)
            self.assertEqual(self.cfg.read_text(), contents)
            self.assertFalse(self.bak.exists())

    def test_occupied_and_wifi_ports(self):
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            sock.listen()
            busy = str(sock.getsockname()[1])
            self.cfg.write_text('{"lan":{"port":70000}}')
            for port, problem in [(busy, "in-use"), ("65535", "wifi")]:
                if busy == "65535" and problem == "in-use":
                    continue
                self.invoke("--write-port", self.report, "--wanted-port", port)
                info = dict(line.split("=", 1) for line in self.report.read_text().splitlines())
                self.assertEqual(info["problem"], problem)
                self.assertNotIn(info["free"], [port, "65535"])
                self.invoke("--save-port", port, ok=False)
            self.assertEqual(self.cfg.read_text(), '{"lan":{"port":70000}}')

    def start_once(self, fail=False):
        port = free_port()
        with subprocess.Popen([BIN, "--config", self.cfg, "--port", port],
                              cwd=self.home, env=self.env, stdout=subprocess.DEVNULL,
                              stderr=subprocess.PIPE, text=True) as proc:
            try:
                if fail:
                    error = proc.communicate(timeout=5)[1]
                    self.assertEqual(proc.returncode, 1)
                    self.assertIn("Cannot protect", error)
                    return
                limit = time.monotonic() + 10
                while time.monotonic() < limit:
                    if proc.poll() is not None:
                        self.fail(proc.stderr.read())
                    conn = http.client.HTTPConnection("127.0.0.1", int(port), timeout=2)
                    try:
                        conn.request("GET", "/api/settings")
                        response = conn.getresponse()
                        self.assertEqual(response.status, 200)
                        return json.loads(response.read())
                    except ConnectionRefusedError:
                        time.sleep(0.02)
                    finally:
                        conn.close()
                self.fail("Timed out waiting for agent")
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        self.fail("Agent did not shut down")

    def old_settings(self, repo="ersinkoc/phonebox", credentials=True):
        # Keep optional integrations out of this migration fixture. The default
        # work page can start gh, which can outlive the agent and race cleanup.
        cfg = {"lan": {"enabled": False}, "updates": {"auto": False, "repo": repo},
               "pages": [{"id": "home", "widgets": []}], "custom": {"keep": True}}
        if credentials:
            cfg["lan"].update(token="dummy1", webhookToken="dummy2")
        self.cfg.write_text(json.dumps(cfg))
        self.bak.write_text('{"backup":"different"}')
        for file in (self.cfg, self.bak):
            file.chmod(0o644)
        return [p.read_bytes() for p in (self.cfg, self.bak)]

    def check_modes(self):
        self.assertEqual([mode(self.cfg), mode(self.bak)], [0o600, 0o600])

    def test_existing_tokens_and_repository_migration(self):
        before = self.old_settings()
        settings = self.start_once()
        self.assertEqual(settings["updates"]["repo"], REPO)
        self.assertFalse(settings["updates"]["auto"])
        self.assertEqual([self.cfg.read_bytes(), self.bak.read_bytes()], before)
        self.check_modes()

    def test_read_only_directory_with_custom_repository(self):
        before = self.old_settings(repo="example/alternate")
        self.cfg.parent.chmod(0o555)
        try:
            self.assertEqual(self.start_once()["updates"]["repo"], "example/alternate")
            self.assertEqual([self.cfg.read_bytes(), self.bak.read_bytes()], before)
            self.check_modes()
        finally:
            self.cfg.parent.chmod(0o755)

    def test_generate_missing_tokens_once(self):
        old, backup = self.old_settings(credentials=False)
        self.start_once()
        self.check_modes()
        first = self.cfg.read_bytes()
        updated = json.loads(first)
        self.assertTrue(updated["lan"].pop("token"))
        self.assertTrue(updated["lan"].pop("webhookToken"))
        self.assertEqual(updated, json.loads(old))
        self.start_once()
        self.assertEqual(self.cfg.read_bytes(), first)
        self.assertEqual(self.bak.read_bytes(), backup)

    def test_symlink_is_reported_before_startup(self):
        self.report.write_text("unchanged")
        self.report.chmod(0o644)
        for link in (self.cfg, self.bak):
            link.symlink_to(self.report)
            self.start_once(fail=True)
            self.assertEqual(mode(self.report), 0o644)
            self.assertEqual(self.report.read_text(), "unchanged")
            link.unlink()

    def test_packaged_installer_offline(self):
        if DIST is None:
            self.skipTest("Pass --dist for full archive and setup.sh tests")
        version = subprocess.check_output([ROOT / "rust/release-version.sh"], text=True).strip()
        archive = f"PhoneBoxAgentRust-{version}-osx-arm64.zip"
        image = f"PhoneBoxRust-{version}-osx-arm64.dmg"
        sums = DIST / f"SHA256SUMS-{version}.txt"
        lines = sums.read_text().splitlines()
        for name in (archive, image):
            digest = hashlib.sha256((DIST / name).read_bytes()).hexdigest()
            self.assertEqual([line for line in lines if line.endswith("  " + name)],
                             [f"{digest}  {name}"])
        with zipfile.ZipFile(DIST / archive) as z:
            self.assertEqual(z.read("PhoneBoxAgent"), BIN.read_bytes())
        # Serve the real package locally and reject any other repository or URL.
        curl = self.home / "curl"
        curl.write_text("""#!/bin/bash
set -eu
while [ "$1" != "-o" ]; do shift; done
case "$3" in
  "$BASE/$ARCHIVE") cp "$DIST/$ARCHIVE" "$2" ;;
  "$BASE/$SUMS")
    cp "$DIST/$SUMS" "$2"
    if [ -n "${DUPLICATE:-}" ]; then cat "$DIST/$SUMS" >> "$2"; fi ;;
  *) exit 9 ;;
esac
""")
        curl.chmod(0o700)
        self.env.update(PATH=f"{self.home}:" + self.env["PATH"], DIST=str(DIST),
                        BASE=f"https://github.com/{REPO}/releases/download/v{version}",
                        ARCHIVE=archive, SUMS=sums.name)
        port = free_port()
        def dry_run(**extra):
            return subprocess.run(["/bin/bash", ROOT / "setup.sh", "--rust", "--dry-run", "--yes",
                                   "--no-extras", "--no-phone", "--version", version, "--port", port],
                                  cwd=self.home, env={**self.env, **extra},
                                  capture_output=True, text=True, timeout=30)

        result = dry_run()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(f"Would save port {port}", result.stdout)
        self.assertIn(str(self.base / "app"), result.stdout)
        self.assertFalse((self.base / "app").exists())
        duplicate = dry_run(DUPLICATE="1")
        self.assertNotEqual(duplicate.returncode, 0)
        self.assertIn("exactly once", duplicate.stderr)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--dist", type=Path)
    args = parser.parse_args()
    BIN = args.binary.resolve(strict=True)
    DIST = args.dist.resolve(strict=True) if args.dist else None
    unittest.main(argv=[__file__], verbosity=2)
