"""Add the icon, version and asset archive before Authenticode signing."""
import ctypes
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
from zipfile import ZipFile, ZipInfo

from build_info import ROOT, VERSION
from resources import resources


def compile_resources(work):
    with ZipFile(work / "assets.zip", "w") as archive:
        for source, relative in resources():
            # Already compressed artwork dominates the file. Store each entry
            # with a fixed timestamp so loading does not need an inflater.
            archive.writestr(ZipInfo(relative.as_posix()), source.read_bytes())
    template = (ROOT / "packaging/windows.rc").read_text()
    numeric = VERSION.partition("+")[0].partition("-")[0].replace(".", ",") + ",0"
    script = template.replace("@VERSION_NUMERIC@", numeric).replace("@VERSION@", VERSION)
    (work / "desktop.rc").write_text(script, encoding="ascii")
    shutil.copyfile(ROOT / "packaging/ae-skin-3d.ico", work / "ae-skin-3d.ico")
    subprocess.run(["llvm-rc", "/no-preprocess", "/FO", "desktop.res", "desktop.rc"],
                   cwd=work, check=True)
    return (work / "desktop.res").read_bytes()


def records(data):
    """Our .rc uses only ordinal names and types, giving fixed 32-byte headers."""
    offset = 0
    while offset < len(data):
        size, header, a, kind, b, name, _, _, language, _, _ = struct.unpack_from(
            "<IIHHHHIHHII", data, offset)
        offset += header
        if header != 32 or a != 0xffff or b != 0xffff or offset + size > len(data):
            raise ValueError("Invalid Windows resource header")
        if size:  # Skip the null resource at the front of the .res.
            yield kind, name, language, data[offset:offset + size]
        offset += (size + 3) & ~3


def embed(binary, data):
    # Preserve Blood's PerMonitorV2 manifest and replace its compiler version.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ptr = ctypes.c_void_p
    begin = kernel.BeginUpdateResourceW
    begin.argtypes, begin.restype = [ctypes.c_wchar_p, ctypes.c_int], ptr
    update = kernel.UpdateResourceW
    update.argtypes = [ptr, ptr, ptr, ctypes.c_ushort, ptr, ctypes.c_uint32]
    end = kernel.EndUpdateResourceW
    end.argtypes = [ptr, ctypes.c_int]
    handle = begin(str(binary), False)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        for kind, name, lang, blob in records(data):
            if not update(handle, kind, name, lang, blob, len(blob)):
                raise ctypes.WinError(ctypes.get_last_error())
    except BaseException:
        end(handle, True)
        raise
    if not end(handle, False):
        raise ctypes.WinError(ctypes.get_last_error())


if __name__ == "__main__":
    source, destination = map(Path, sys.argv[1:])
    destination.parent.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory() as directory:
        payload = compile_resources(Path(directory))
        shutil.copyfile(source, destination)
        embed(destination, payload)
