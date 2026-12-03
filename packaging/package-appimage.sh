#!/usr/bin/env bash
set -euo pipefail
umask 022

binary=$(realpath "${1:?expected the ae-skin-3d executable}")
output=$(realpath -m "${2:?expected the output AppImage path}")
packaging=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$(dirname "$output")"

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"

# Pin the runtime separately so appimagetool never downloads a moving release.
curl --fail --location --silent --show-error --retry 3 -o linuxdeploy \
    https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
curl --fail --location --silent --show-error --retry 3 -o runtime \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sha256sum --check <<'CHECKSUMS'
c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  linuxdeploy
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime
CHECKSUMS
chmod +x linuxdeploy
./linuxdeploy --appimage-extract >/dev/null

# linuxdeploy resolves shared libraries and sets their relative search paths.
LDAI_RUNTIME_FILE="$PWD/runtime" LDAI_OUTPUT="$output" ./squashfs-root/AppRun \
    --appdir AppDir --executable "$binary" \
    --desktop-file "$packaging/ae-skin-3d.desktop" --icon-file "$packaging/ae-skin-3d.png" \
    --output appimage
