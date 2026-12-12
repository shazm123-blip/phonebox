"""Exercise real same-volume swaps of synthetic bundles. No installed app is touched."""
from pathlib import Path
import errno
import signal
import tempfile
import unittest
from unittest.mock import patch

import cutover


class Cutover(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.target = root / "PhoneBox.app"
        self.source = root / "New.app"
        self.backup = root / "PhoneBox.app.dotnet-backup"
        for path, value in [(self.target, "old"), (self.source, "new")]:
            (path / cutover.AGENT).parent.mkdir(parents=True)
            (path / cutover.AGENT).write_text(value)
        for name in ("verify", "stop_target"):
            ctx = patch.object(cutover, name)
            setattr(self, name, ctx.start())
            self.addCleanup(ctx.stop)

    def read(self, bundle):
        return (bundle / cutover.AGENT).read_text()

    def test_repeat_and_restore(self):
        for _ in range(2):
            cutover.replace(self.target, self.source, False)
            self.assertEqual(self.read(self.target), "new")
            self.assertEqual(self.read(self.backup), "old")
        cutover.replace(self.target, self.source, True)
        self.assertEqual(self.read(self.target), "old")
        self.assertEqual(self.read(self.backup), "old")

    def test_disk_full_or_copy_failure(self):
        for code in (errno.ENOSPC, errno.EIO):
            with patch.object(cutover, "stage", side_effect=OSError(code, "copy failed")):
                with self.assertRaises(OSError):
                    cutover.replace(self.target, self.source, False)
            self.stop_target.assert_not_called()
            self.assertEqual(self.read(self.target), "old")

    def test_invalid_staging(self):
        self.verify.side_effect = [None, None, ValueError("bad signature")]
        with self.assertRaises(ValueError):
            cutover.replace(self.target, self.source, False)
        self.stop_target.assert_not_called()
        self.assertEqual(self.read(self.target), "old")

    def test_interrupted_rollback(self):
        cutover.replace(self.target, self.source, False)
        with patch.object(cutover, "rename", side_effect=InterruptedError()):
            with self.assertRaises(InterruptedError):
                cutover.replace(self.target, self.source, True)
        self.assertEqual(self.read(self.target), "new")
        self.assertEqual(self.read(self.backup), "old")

    def test_stop_timeout(self):
        self.stop_target.side_effect = TimeoutError()
        with self.assertRaises(TimeoutError):
            cutover.replace(self.target, self.source, False)
        self.assertEqual(self.read(self.target), "old")
        self.assertEqual(self.read(self.backup), "old")


class TargetSelection(unittest.TestCase):
    def test_stop_only_target_recheck_reused_pid(self):
        target = Path("/Applications/PhoneBox.app")
        other = Path("/tmp/PhoneBox.app")
        with patch.object(cutover.subprocess, "check_output", side_effect=["10 20 30", "20"]), \
             patch.object(cutover, "process_path", side_effect=[
                 target/cutover.AGENT, other/cutover.AGENT, target/cutover.AGENT,
                 target/cutover.AGENT, None, other/cutover.AGENT]), \
             patch.object(cutover.os, "kill") as kill:
            cutover.stop_target(target)
            kill.assert_called_once_with(10, signal.SIGTERM)


if __name__ == "__main__":
    unittest.main(verbosity=2)
