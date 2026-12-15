#!/usr/bin/env bash
# Shared payload for native Linux packages. The caller supplies an empty staging directory.
set -euo pipefail

root=$1
target=$2
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
cd -- "$repo"
build_dir=${CARGO_TARGET_DIR:-"$repo/target"}
cargo build --locked --release --all-features --target "$target" --target-dir "$build_dir" \
    --bin openpnp --bin openpnp-desktop

bin="$root/usr/bin"
applications="$root/usr/share/applications"
icons="$root/usr/share/icons/hicolor/256x256/apps"
install -d "$bin" "$applications" "$icons"
install -m 0755 "$build_dir/$target/release/openpnp" "$build_dir/$target/release/openpnp-desktop" "$bin/"
install -m 0644 "$repo/packaging/linux/org.openpnp.OpenPnP.desktop" "$applications/"
install -m 0644 "$repo/src/main/resources/icons/OpenPNP-logo.iconset/icon_256x256.png" "$icons/org.openpnp.OpenPnP.png"
desktop-file-validate "$applications/org.openpnp.OpenPnP.desktop"
