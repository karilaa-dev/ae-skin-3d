"""Run the real Windows updater against a loopback feed with a disposable key."""
import base64
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))
import winsparkle
from windows import compile_resources


def verify(work):
    env = dict(os.environ, SPARKLE_PRIVATE_KEY=base64.b64encode(os.urandom(32)).decode())
    key_tool = ["node", ROOT / "packaging/update-key.mjs"]
    key = subprocess.check_output(key_tool, env=env, text=True).strip()
    env["SPARKLE_PUBLIC_KEY"] = key
    # The HTTP fixture only serves the feed and an inert signed payload.
    served = work / "server"
    served.mkdir()
    exe = served / "ae-skin-3d-windows-x86_64.exe"
    exe.write_bytes(os.urandom(65536))
    signature = subprocess.check_output([*key_tool, exe], env=env, text=True).strip()
    del env["SPARKLE_PRIVATE_KEY"]
    compile_resources(work, winsparkle.updater_resources(env))
    (work / "WinSparkle.dll").unlink()
    subprocess.run(["clang", ROOT / "tests/winsparkle_host.c", "desktop.res",
                    "-o", "host.exe", "-luser32", "-ladvapi32"], cwd=work, check=True)
    handler = partial(SimpleHTTPRequestHandler, directory=str(served))
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        base = f"http://127.0.0.1:{server.server_port}"
        tag = "v" + winsparkle.VERSION
        config = dict(AE_SKIN_BUILD_CHANNEL="stable" if "-" not in tag.split("+")[0] else "prerelease",
                      AE_SKIN_BUILD_RUN="1", AE_SKIN_BUILD_TAG=tag, AE_SKIN_BUILD_UTC="2026-01-01T00:00:00Z")
        feed = winsparkle.appcast(config, signature, exe.stat().st_size, "Test release")
        feed = feed.replace((winsparkle.RELEASES + "/download/" +
                             winsparkle.release_target(config)[0]).encode(), base.encode())
        (served / "appcast.xml").write_bytes(feed)
        (served / "changed.exe").write_bytes(exe.read_bytes() + b"tampered")
        (served / "bad.xml").write_bytes(feed.replace(exe.name.encode(), b"changed.exe"))
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            subprocess.run([work / "host.exe", work / "WinSparkle.dll", base + "/bad.xml",
                            work / "download", base + "/appcast.xml"], cwd=work, timeout=65, check=True)
            assert (work / "download").read_bytes() == exe.read_bytes()
        finally:
            server.shutdown()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        verify(Path(folder))
