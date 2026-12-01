"""Verify the shipped ZIPs with macOS tools and start the packaged editor."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def launch_editor(binary, directory):
    # The updater receives this acknowledgement after the editable window opens.
    with tempfile.TemporaryDirectory(prefix=".mcskin3d-update-", dir=directory) as job:
        job = Path(job)
        env = dict(os.environ, MCSKIN3D_UPDATE_JOB=str(job))
        with subprocess.Popen([binary], cwd=directory, env=env) as app:
            try:
                deadline = time.monotonic() + 60
                while not (job / "started").exists():
                    error = job / "startup-error"
                    if error.exists():
                        raise RuntimeError(error.read_text())
                    if app.poll() is not None:
                        raise RuntimeError(f"The packaged editor exited with status {app.returncode}")
                    if time.monotonic() >= deadline:
                        raise TimeoutError("The packaged editor did not open its window")
                    time.sleep(0.2)
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        app.kill()


def verify(archive, launch):
    with tempfile.TemporaryDirectory() as scratch:
        directory = Path(scratch).resolve()
        subprocess.run(["/usr/bin/ditto", "-x", "-k", archive, directory], check=True)
        app = directory / "MCSkin3D.app"
        binary = app / "Contents/MacOS/ae-skin-3d"
        if not (app / "Contents/_CodeSignature/CodeResources").is_file():
            raise ValueError(f"{archive} has no bundle resource seal")
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--verbose=2", app], check=True)
        subprocess.run(["/usr/bin/lipo", binary, "-verify_arch", "arm64"], check=True)
        if launch:
            launch_editor(binary, directory)
            print("The packaged editor opened its window.", flush=True)


if __name__ == "__main__":
    minimal, full = map(Path, sys.argv[1:])
    verify(full, launch=False)
    verify(minimal, launch=True)
