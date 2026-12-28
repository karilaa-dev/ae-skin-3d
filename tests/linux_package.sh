#!/usr/bin/env bash
# Launch the final payload outside the checkout, without FUSE or any SDK paths.
set -euo pipefail
tests=$(cd "$(dirname "$0")" && pwd)
image=$(realpath "${1:?expected an AppImage}")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
unset AE_SKIN_ASSETS LD_LIBRARY_PATH WAYLAND_DISPLAY WAYLAND_SOCKET SDL_RENDER_DRIVER
"$image" --appimage-extract >/dev/null
app="$scratch/squashfs-root/AppRun"
binary="$scratch/squashfs-root/usr/bin/ae-skin-3d"
desktop-file-validate squashfs-root/*.desktop
# A build runner with SDL installed can otherwise hide a missing library.
ldd "$binary" > deps
for name in libSDL3 libSDL3_ttf; do
    grep -F "$name.so.0 => $scratch/squashfs-root/" deps
done
if grep -F 'not found' deps; then exit 1; fi
test -s squashfs-root/usr/assets/Models/Players/Steve.xml
test -s squashfs-root/usr/assets/shaders/preview.vert.spv
test -s squashfs-root/usr/assets/shaders/terrain.frag.spv

export HOME="$scratch/home" XDG_RUNTIME_DIR="$scratch/runtime"
mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR"
export GSETTINGS_BACKEND=memory SDL_VIDEODRIVER=x11 GDK_BACKEND=x11
export LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=3 SDL_GPU_DRIVER=vulkan
run_desktop() {
    xvfb-run -a -s "-screen 0 1600x1060x24 +extension GLX +render -noreset" \
        dbus-run-session -- /usr/bin/python3 "$tests/$1" "$app"
}
run_desktop linux_desktop.py
run_desktop editor_parity.py
SDL_RENDER_DRIVER=opengl run_desktop editor_parity.py
SDL_RENDER_DRIVER=software run_desktop editor_parity.py
