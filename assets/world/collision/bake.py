"""Usage: python bake.py /path/to/26.4-server.jar (requires JDK 25 on PATH).

Source: https://piston-data.mojang.com/v1/objects/61082a6d523bb729ae1e775a0c3c74bdee576c27/server.jar
The server and its libraries are temporary inputs. collision.json.gz contains only
the extracted registered collision boxes, property lookups and ground friction.
defaults.json.gz supplies the registered default block properties for rendering.
"""

import gzip
import hashlib
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

here = Path(__file__).resolve().parent
source = Path(sys.argv[1])
with source.open("rb") as stream:
    if (
        hashlib.file_digest(stream, "sha1").hexdigest()
        != "61082a6d523bb729ae1e775a0c3c74bdee576c27"
    ):
        raise SystemExit("Expected the official Minecraft 26.4 server jar")

with TemporaryDirectory() as tmp, ZipFile(source) as server:
    jars = [
        server.extract(n, tmp)
        for n in server.namelist()
        if n.startswith(("META-INF/libraries/", "META-INF/versions/"))
        and n.endswith(".jar")
    ]
    target = Path(tmp) / "collision.json"
    defaults = Path(tmp) / "defaults.json"
    subprocess.run(
        ["java", "-cp", os.pathsep.join(jars), str(here / "Dump.java"), str(target), str(defaults)],
        cwd=tmp,
        check=True,
    )
    (here / "collision.json.gz").write_bytes(
        gzip.compress(target.read_bytes(), mtime=0)
    )
    (here.parent / "defaults.json.gz").write_bytes(
        gzip.compress(defaults.read_bytes(), mtime=0)
    )
