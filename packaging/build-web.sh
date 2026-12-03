#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
target_dir=${CARGO_TARGET_DIR:-target}
site=${1:-"$target_dir/web"}

cargo build --locked --release --bin ae-skin-3d --target wasm32-unknown-unknown --target-dir "$target_dir"
mkdir -p "$site/pkg"
wasm-bindgen "$target_dir/wasm32-unknown-unknown/release/ae-skin-3d.wasm" \
    --target web --no-typescript --remove-name-section --remove-producers-section --out-name ae_skin_3d --out-dir "$site/pkg"
cp web/index.html "$site/"
cp packaging/ae-skin-3d.png "$site/icon.png"
cp assets/fonts/NotoSans-LICENSE "$site/NotoSans-LICENSE.txt"
echo "Static site built in $site/"
