"""Add the icon, version and asset archive before Authenticode signing."""
import ctypes
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
from zipfile import ZipFile, ZipInfo

from build_info import ROOT, VERSION
from resources import resources
from winsparkle import updater_resources


def compile_resources(work, updater):
    dll, key, notices = updater
    (work / "WinSparkle.dll").write_bytes(dll)
    (work / "public.key").write_bytes(key)
    (work / "notices.txt").write_bytes(notices)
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


def common_controls(manifest):
    """Extend Blood's DPI-aware manifest without losing its other settings."""
    if b"PerMonitorV2" not in manifest or manifest.count(b"</assembly>") != 1:
        raise ValueError("Missing Blood DPI manifest")
    dependency = b"""<dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
    </dependentAssembly></dependency>"""
    if b"Microsoft.Windows.Common-Controls" in manifest:
        raise ValueError("Check the toolchain's new Common Controls dependency")
    return manifest.replace(b"</assembly>", dependency + b"</assembly>")


def read_manifest(binary):
    # Replace exactly RT_MANIFEST #1, including its original language. Adding
    # another language can select v5 or v6 depending on the user's locale.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    ptr = ctypes.c_void_p
    enum = ctypes.WINFUNCTYPE(ctypes.c_int, ptr, ptr, ptr, ctypes.c_ushort, ctypes.c_ssize_t)
    languages = []
    callback = enum(lambda module, kind, name, lang, arg: languages.append(lang) or 1)
    kernel.LoadLibraryExW.argtypes = [ctypes.c_wchar_p, ptr, ctypes.c_uint32]
    kernel.LoadLibraryExW.restype = ptr
    kernel.FreeLibrary.argtypes = [ptr]
    kernel.EnumResourceLanguagesW.argtypes = [ptr, ptr, ptr, enum, ctypes.c_ssize_t]
    kernel.FindResourceW.argtypes, kernel.FindResourceW.restype = [ptr, ptr, ptr], ptr
    kernel.SizeofResource.argtypes = [ptr, ptr]
    kernel.LoadResource.argtypes, kernel.LoadResource.restype = [ptr, ptr], ptr
    kernel.LockResource.argtypes, kernel.LockResource.restype = [ptr], ptr
    module = kernel.LoadLibraryExW(str(binary.resolve()), None, 2)  # LOAD_LIBRARY_AS_DATAFILE
    if not module:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        if not kernel.EnumResourceLanguagesW(module, 24, 1, callback, 0) or len(languages) != 1:
            raise ValueError("Expected one application manifest")
        entry = kernel.FindResourceW(module, 1, 24)
        size = kernel.SizeofResource(module, entry)
        address = kernel.LockResource(kernel.LoadResource(module, entry))
        if not address or not size:
            raise ctypes.WinError(ctypes.get_last_error())
        return languages[0], ctypes.string_at(address, size)
    finally:
        kernel.FreeLibrary(module)


def embed(binary, data):
    language, manifest = read_manifest(binary)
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
        for kind, name, lang, blob in [*records(data), (24, 1, language, common_controls(manifest))]:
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
        payload = compile_resources(Path(directory), updater_resources(os.environ))
        shutil.copyfile(source, destination)
        embed(destination, payload)
