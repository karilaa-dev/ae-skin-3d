"""Install the pinned Blood compiler and native SDL dependencies into target/."""
import hashlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

from build_info import ROOT, SDK, TOOLCHAIN

TARGET = ROOT / "target"
DOWNLOADS = TARGET / "downloads"
BLOOD = TARGET / "blood"
# Hashes of the native compiler archives for the toolchain in package.blood.
COMPILERS = {
    "linux": ("linux-x86_64.tar.gz", "6722f48ec0407017595c0539682077132385607710f1657e3766884a6483365b"),
    "darwin": ("macos-arm64.tar.gz", "67037f4b13d6e8eacfd9f320dac2a02f9f6fe393263bed06d02ba281db2d9ee1"),
    "win32": ("windows-x86_64.zip", "096ab95093b94792736121437f43f5eed7a240d14030196c126db79dd1f6aa0b"),
}
# The application uses the SDL GPU renderer and SDL_ttf 3.2 font API.
SDL = {
    "SDL3": ("SDL", "3.4.22", {
        "tar.gz": "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427",
        "dmg": "9f5e89a9280b25ed82fc74f647d56fc75e5aac10da3e79851db43c9725365231",
    }),
    "SDL3_ttf": ("SDL_ttf", "3.2.2", {
        "tar.gz": "63547d58d0185c833213885b635a2c0548201cc8f301e6587c0be1a67e1e045d",
        "dmg": "2c7035eba9e63df137dbe95d2672f4c52e68d76bf6dd7c47a325f29bb6ba3cf7",
    }),
}
# SDL_ttf's release-3.2.2 submodules, folded into its static Windows library.
TTF_DEPS = {
    "freetype": ("9973564cfa63763a3e4ac67c09147899539b1e07",
                 "026a05a49d114a1235d2926f4c03a9330e4b1a6efe7c217ec9607904c32907d4"),
    "harfbuzz": ("564bf9818a18709776856533829c0c04950773d6",
                 "a448dd6c22d8e1e1cf39438c662251c1f97f810b8780eed4a6d6ada948c99ddc"),
}


def run(*command):
    subprocess.run(command, check=True)


def fetch(url, sha256, filename=None):
    DOWNLOADS.mkdir(parents=True, exist_ok=True)
    path = DOWNLOADS / (filename or url.rsplit("/", 1)[1])
    if not path.exists():
        run("curl", "-fsSL", "--retry", "3", "-o", path, url)
    with path.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != sha256:
        raise ValueError(f"Checksum mismatch for {path.name}: {actual}")
    return path


def install_blood():
    suffix, checksum = COMPILERS[sys.platform]
    url = f"https://github.com/anomalyco/blood/releases/download/v{TOOLCHAIN}/blood-{TOOLCHAIN}-{suffix}"
    archive = fetch(url, checksum)
    if sys.platform == "win32":
        # The installer restores the packaged standard library's proof timestamps.
        installer = fetch(f"https://raw.githubusercontent.com/anomalyco/blood/v{TOOLCHAIN}/tools/install/install.ps1",
                          "f61a2ef0cac6a53b01fede3aec66e14a67085d99371b6b1c7f7e8d3a12a784af",
                          f"install-{TOOLCHAIN}.ps1")
        sums = fetch(f"https://github.com/anomalyco/blood/releases/download/v{TOOLCHAIN}/SHA256SUMS.txt",
                     "4aeba791cf32f29ca111e3b9774d04d0cbb91a7f79244fd4e271384c8a890150",
                     f"SHA256SUMS-{TOOLCHAIN}.txt")
        run("pwsh", "-NoProfile", "-File", installer, "-Version", TOOLCHAIN, "-InstallRoot", BLOOD,
            "-NoPathUpdate", "-ArchivePath", archive, "-ChecksumsPath", sums, "-ExpectedSha256", checksum)
    else:
        BLOOD.mkdir(parents=True, exist_ok=True)
        run("tar", "-xzf", archive, "-C", BLOOD)


def sdl_archive(name, ext):
    repo, version, hashes = SDL[name]
    url = f"https://github.com/libsdl-org/{repo}/releases/download/release-{version}/{name}-{version}.{ext}"
    return fetch(url, hashes[ext])


def install_framework(name, work):
    mount = work / "volume"
    mount.mkdir(exist_ok=True)
    run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, sdl_archive(name, "dmg"))
    try:
        source = mount / f"{name}.xcframework/macos-arm64_x86_64/{name}.framework/Versions/A/{name}"
        library = SDK / "lib" / f"lib{name}.dylib"
        run("lipo", source, "-thin", "arm64", "-output", library)
        library.chmod(0o755)
        # Native test processes run outside the bundle with a clean environment.
        # package.py replaces the SDK paths before signing the app.
        args = ["install_name_tool", "-id", library]
        if name == "SDL3_ttf":
            args += ["-change", "@rpath/SDL3.framework/Versions/A/SDL3", "@loader_path/libSDL3.dylib"]
        run(*args, library)
        run("codesign", "--force", "--sign", "-", library)
        shutil.copyfile(mount / "LICENSE.txt", SDK / "licenses" / f"{name}.txt")
    finally:
        run("hdiutil", "detach", mount)


def extract(archive, directory):
    with tarfile.open(archive) as source:
        # The source archives include Xcode framework and README links. The
        # CMake builds need only regular files, even on Windows without symlink privileges.
        files = (item for item in source if item.isdir() or item.isfile())
        source.extractall(directory, members=files, filter="data")
    return directory / archive.name.removesuffix(".tar.gz")


def build_sdl(name, work):
    windows = sys.platform == "win32"
    source = extract(sdl_archive(name, "tar.gz"), work)
    build = work / f"build-{name}"
    shutil.copyfile(source / "LICENSE.txt", SDK / "licenses" / f"{name}.txt")
    options = ["-DCMAKE_BUILD_TYPE=Release", "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
               f"-DCMAKE_INSTALL_PREFIX={SDK}", "-DCMAKE_INSTALL_LIBDIR=lib", f"-DCMAKE_PREFIX_PATH={SDK}"]
    if windows:
        options += ["-A", "x64", "-DBUILD_SHARED_LIBS=OFF"]
    else:
        options += ["-G", "Ninja", "-DBUILD_SHARED_LIBS=ON"]
    if name == "SDL3":
        options += ["-DSDL_TEST_LIBRARY=OFF", "-DSDL_TESTS=OFF", "-DSDL_EXAMPLES=OFF"]
        options += (["-DSDL_SHARED=OFF", "-DSDL_STATIC=ON"] if windows else
                    ["-DSDL_SHARED=ON", "-DSDL_STATIC=OFF"])
    else:
        options += ["-DSDLTTF_SAMPLES=OFF", "-DSDLTTF_PLUTOSVG=OFF"]
        if windows:
            # HarfBuzz is compiled as one C++ translation unit.
            options += ["-DSDLTTF_VENDORED=ON", "-DSDLTTF_HARFBUZZ=ON", "-DCMAKE_CXX_FLAGS_INIT=/bigobj"]
            for lib, (revision, checksum) in TTF_DEPS.items():
                archive = fetch(f"https://codeload.github.com/libsdl-org/{lib}/tar.gz/{revision}",
                                checksum, f"{lib}-{revision}.tar.gz")
                tree = source / "external" / lib
                extract(archive, work).rename(tree)
                notice = "docs/FTL.TXT" if lib == "freetype" else "COPYING"
                shutil.copyfile(tree / notice, SDK / "licenses" / f"{lib}.txt")
    run("cmake", "-S", source, "-B", build, *options)
    run("cmake", "--build", build, "--config", "Release", "--parallel", "4")
    run("cmake", "--install", build, "--config", "Release")
    if windows:
        static = SDK / "lib" / f"{name}-static.lib"
        if static.exists():
            shutil.copyfile(static, SDK / "lib" / f"{name}.lib")
        if not (SDK / "lib" / f"{name}.lib").is_file():
            raise RuntimeError(f"Missing static library for {name}")


def install_sdl():
    (SDK / "lib").mkdir(parents=True, exist_ok=True)
    (SDK / "licenses").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=TARGET) as work:
        for name in SDL:
            if sys.platform == "darwin":
                install_framework(name, Path(work))
            else:
                build_sdl(name, Path(work))


if __name__ == "__main__":
    if sys.argv[1:] == ["blood"]:
        install_blood()
    elif sys.argv[1:] == ["sdl"]:
        install_sdl()
    else:
        sys.exit("Usage: python packaging/dependencies.py blood|sdl")
