"""Stage a verified bundle before stopping only the installation being replaced."""
import ctypes
import fcntl
import os
from pathlib import Path
import plistlib
import signal
import subprocess
import sys
import tempfile
import time

TARGET = Path("/Applications/PhoneBox.app")
AGENT = Path("Contents/MacOS/PhoneBoxAgent")
IDENTIFIER = "net.oxog.phonebox.agent"


def verify(bundle):
    exe = bundle / AGENT
    if bundle.is_symlink() or not exe.is_file() or exe.is_symlink() or not os.access(exe, os.X_OK):
        raise ValueError(f"Missing or invalid PhoneBox executable under {bundle}")
    if exe.resolve() != bundle.parent.resolve() / bundle.name / AGENT:
        raise ValueError(f"Invalid executable path inside {bundle}")
    with (bundle / "Contents/Info.plist").open("rb") as f:
        info = plistlib.load(f)
    if info.get("CFBundleIdentifier") != IDENTIFIER or info.get("CFBundleExecutable") != AGENT.name:
        raise ValueError(f"Unexpected bundle identity in {bundle}")
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict",
                    "-R=identifier \"" + IDENTIFIER + "\"", bundle], check=True)
    subprocess.run(["/usr/bin/lipo", "-verify_arch", "arm64", exe], check=True)


def process_path(pid):
    path = ctypes.create_string_buffer(4096)
    if ctypes.CDLL("/usr/lib/libproc.dylib").proc_pidpath(pid, path, len(path)) <= 0:
        return None
    return Path(os.fsdecode(path.value)).resolve()


def matching_pids(exe):
    pids = subprocess.check_output(["/bin/ps", "-axo", "pid="], text=True)
    return [int(p) for p in pids.split() if process_path(int(p)) == exe]


def stop_target(bundle):
    exe = (bundle / AGENT).resolve()
    for pid in matching_pids(exe):
        # Check again immediately before signalling. Never escalate to a name-wide kill.
        if process_path(pid) == exe:
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                continue
    limit = time.monotonic() + 10
    while matching_pids(exe):
        if time.monotonic() >= limit:
            raise TimeoutError(f"Please quit {bundle} before retrying")
        time.sleep(0.1)


def rename(source, target, flags):
    # Darwin sys/stdio.h. SWAP leaves the old directory intact at the staging
    # path. EXCL rejects any target that appeared after our initial check.
    renamex = ctypes.CDLL(None, use_errno=True).renamex_np
    renamex.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    if renamex(os.fsencode(source), os.fsencode(target), flags) != 0:
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code), str(target))


def stage(source, dest):
    subprocess.run(["/usr/bin/ditto", source, dest], check=True)
    verify(dest)


def replace(target, source, rollback):
    backup = target.with_name(target.name + ".dotnet-backup")
    candidate = backup if rollback else source
    if target.is_symlink() or backup.is_symlink():
        raise ValueError("Unexpected symlink at the installation or backup path")
    verify(candidate)
    if target.exists():
        verify(target)
    if not rollback and backup.exists():
        verify(backup)
    # All fallible copying is complete before termination. Keep the original
    # backup even on repeated installations and interrupted rollbacks.
    with tempfile.TemporaryDirectory(dir=target.parent, prefix=".phonebox-") as tmp:
        pending = Path(tmp) / "PhoneBox.app"
        stage(candidate, pending)
        if not target.exists():
            rename(pending, target, 0x4)  # RENAME_EXCL
            return
        if not backup.exists():
            saved = Path(tmp) / "Original.app"
            stage(target, saved)
            rename(saved, backup, 0x4)
        stop_target(target)
        rename(pending, target, 0x2)  # RENAME_SWAP


def main():
    operation, source = sys.argv[1:]
    if operation not in ("install-app", "rollback-app"):
        raise ValueError("Unsupported cutover operation")
    # Serialize overlapping attempts without leaving a permanent lock file.
    fd = os.open(TARGET.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        replace(TARGET, Path(source), operation == "rollback-app")
    finally:
        os.close(fd)
    print(f"Verified and installed {TARGET}. Launch PhoneBox when ready.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"PhoneBox cutover failed: {error}")
