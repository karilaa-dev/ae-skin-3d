"""Launch the portable Windows download and exercise its update helper in isolation."""
import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def verify_headers(binary):
    headers = subprocess.check_output(["llvm-readobj", "--file-headers", "--coff-imports", binary], text=True)
    assert "IMAGE_FILE_MACHINE_AMD64" in headers and "IMAGE_SUBSYSTEM_WINDOWS_GUI" in headers
    assert "sdl3" not in headers.lower(), "Portable downloads must not import SDL DLLs"
    assert "WinVerifyTrust" in headers and "CertGetEnhancedKeyUsage" in headers


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def verify_update(installed, env, candidate, rejection=None):
    root = installed.parent
    job = root / f".mcskin3d-update-{os.getpid()}-{time.time_ns()}"
    job.mkdir()
    helper = job / "helper.exe"
    shutil.copyfile(installed, helper)
    shutil.copyfile(candidate, job / "download")
    digest = sha256(job / "download")
    asset = "ae-skin-3d-windows-x86_64.exe"
    args = [helper, "--mcskin-apply-update", installed.name, digest, asset]
    # On success the helper launches the new editor. On rejection it reopens
    # the original. Contain both paths so only this test's processes are stopped.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = ctypes.c_void_p
    group = ctypes.c_void_p(kernel.CreateJobObjectW(None, None))
    if not group:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        with subprocess.Popen(args, cwd=root, env=env, stderr=subprocess.PIPE) as updater:
            try:
                if not kernel.AssignProcessToJobObject(group, ctypes.c_void_p(int(updater._handle))):
                    raise ctypes.WinError(ctypes.get_last_error())
                (job / "commit").touch(exist_ok=False)
                _, stderr = updater.communicate(timeout=240)
                archive = root / "old" / installed.name
                if rejection:
                    assert updater.returncode == 1, stderr
                    assert rejection in stderr, stderr
                    assert (job / "helper-ready").exists()
                    assert sha256(installed) == sha256(helper)
                    assert not archive.parent.exists() and not (root / asset).exists()
                    return
                assert updater.returncode == 0, stderr
                assert archive.is_file() and not installed.exists()
                assert sha256(root / asset) == sha256(archive) == digest
                deadline = time.monotonic() + 30
                while job.exists():
                    if time.monotonic() > deadline:
                        raise TimeoutError("The updated editor did not clean up the helper")
                    time.sleep(0.1)
            finally:
                if updater.poll() is None:
                    updater.kill()
    finally:
        kernel.TerminateJobObject(group, 0)
        kernel.CloseHandle(group)


def verify_startup(binary, signed=False):
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch).resolve()
        installed = root / "My Editor.exe"
        shutil.copyfile(binary, installed)
        config = root / "Roaming/MCSkin3D/MCSkin3D/config"
        config.mkdir(parents=True)
        skins = root / "My Skins"
        skins.mkdir()
        (config / "settings.json").write_text(json.dumps({
            "skin_directories": [str(skins)], "auto_update": False,
        }))
        # Use the real post-update handshake. The editor writes 'started' only
        # after loading the bundled assets, drawing and showing its first frame.
        job = root / f".mcskin3d-update-{os.getpid()}-{time.time_ns()}"
        job.mkdir()
        shutil.copyfile(installed, job / "helper.exe")
        env = dict(os.environ, USERPROFILE=str(root), APPDATA=str(root / "Roaming"),
                   LOCALAPPDATA=str(root / "Local"), TEMP=str(root), TMP=str(root),
                   MCSKIN3D_UPDATE_JOB=str(job), SDL_RENDER_DRIVER="software")
        env.pop("AE_SKIN_ASSETS", None)
        system = Path(os.environ["SystemRoot"])
        env["PATH"] = os.pathsep.join((str(system / "System32"), str(system)))
        with subprocess.Popen([installed], cwd=root, env=env) as editor:
            try:
                deadline = time.monotonic() + 45
                while not (job / "started").exists():
                    if (job / "startup-error").exists():
                        raise RuntimeError((job / "startup-error").read_text(encoding="utf-8"))
                    if editor.poll() is not None:
                        raise RuntimeError(f"The editor exited with status {editor.returncode} before startup")
                    if time.monotonic() > deadline:
                        raise TimeoutError("The portable editor never acknowledged its first frame")
                    time.sleep(0.1)
                assert editor.poll() is None
                assert not list(skins.iterdir())
                (job / "cleanup").touch(exist_ok=False)
                while job.exists():
                    if time.monotonic() > deadline or editor.poll() is not None:
                        raise RuntimeError("The running editor did not clean up the update helper")
                    time.sleep(0.1)
            finally:
                if editor.poll() is None:
                    editor.terminate()
                    editor.wait(timeout=15)
        del env["MCSKIN3D_UPDATE_JOB"]
        if signed:
            verify_update(installed, env, installed)
        else:
            verify_update(installed, env, installed, b"no valid Authenticode signature")
            # The Windows runner's official CPython executable has a valid
            # Authenticode signature from a different publisher.
            verify_update(installed, env, Path(sys.executable), b"Unexpected Windows update publisher")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--signed", action="store_true", help="require a successful signed update")
    args = parser.parse_args()
    executable = args.executable.resolve()
    verify_headers(executable)
    verify_startup(executable, args.signed)
