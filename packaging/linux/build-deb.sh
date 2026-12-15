#!/usr/bin/env bash
set -euo pipefail

if (( $# > 2 )); then
    printf 'Usage: %s [output-directory] [package-version]\n' "$0" >&2
    exit 2
fi

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
output=${1:-"$repo/dist/rust"}
version=${2:-$(tr -d '[:space:]' < "$repo/VERSION.txt")}
dpkg --validate-version "$version"
architecture=$(dpkg --print-architecture)
case "$architecture" in
    amd64) target=x86_64-unknown-linux-gnu ;;
    arm64) target=aarch64-unknown-linux-gnu ;;
    *) printf 'Unsupported Debian architecture: %s\n' "$architecture" >&2; exit 1 ;;
esac
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
root="$stage/root"
bin="$root/usr/bin"
docs="$root/usr/share/doc/openpnp-rust"
install -d "$root/DEBIAN" "$docs" "$stage/debian"
"$repo/packaging/linux/stage-native.sh" "$root" "$target"
install -m 0644 "$repo/LICENSE.txt" "$docs/copyright"
install -m 0644 "$repo/src/desktop/fonts/OFL.txt" "$docs/Atkinson-Hyperlegible-Next-OFL.txt"

cat > "$stage/debian/control" <<'EOF'
Source: openpnp-rust
Section: electronics
Priority: optional
Maintainer: OpenPnP Contributors <openpnp@googlegroups.com>

Package: openpnp-rust
Architecture: any
Description: OpenPnP pick-and-place software
EOF
linked_libraries=$(cd -- "$stage" && dpkg-shlibdeps -O -e"$bin/openpnp" -e"$bin/openpnp-desktop")
cat > "$root/DEBIAN/control" <<EOF
Package: openpnp-rust
Version: $version
Architecture: $architecture
Section: electronics
Priority: optional
Maintainer: OpenPnP Contributors <openpnp@googlegroups.com>
Depends: ${linked_libraries#shlibs:Depends=}, ffmpeg, libegl1, libgl1, libx11-6, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libxrandr2, libwayland-client0, libwayland-egl1
Recommends: xdg-desktop-portal-gtk | xdg-desktop-portal-backend
Homepage: https://openpnp.org/
Description: OpenPnP pick-and-place software
 Includes the native OpenPnP desktop application and command-line tools.
EOF
dpkg-deb --root-owner-group --build "$root" "$output"
