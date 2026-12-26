"""Launch just the portable Windows download in an isolated, offline profile."""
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


def verify_startup(binary):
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


if __name__ == "__main__":
    executable = Path(sys.argv[1]).resolve()
    verify_headers(executable)
    verify_startup(executable)
