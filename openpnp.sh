#!/usr/bin/env bash
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
for desktop in "${CARGO_TARGET_DIR:-$repo/target}"/{release,debug}/openpnp-desktop \
    /Applications/OpenPnP.app/Contents/MacOS/openpnp-desktop /usr/bin/openpnp-desktop; do
    if [[ -x "$desktop" ]]; then
        exec "$desktop" "$@"
    fi
done
printf '%s\n' 'Install an OpenPnP Rust package or build with cargo build --locked --release --all-features.' >&2
exit 1
