#!/usr/bin/env bash
set -euo pipefail

if (( $# > 2 )); then
    printf 'Usage: %s [output-directory] [package-version]\n' "$0" >&2
    exit 2
fi

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
output=${1:-"$repo/dist/rust"}
version=${2:-$(tr -d '[:space:]' < "$repo/VERSION.txt")}
if [[ ! "$version" =~ ^[0-9][0-9A-Za-z._+~^]*$ ]]; then
    printf 'Invalid RPM package version: %s\n' "$version" >&2
    exit 2
fi
architecture=$(rpm --eval '%{_arch}')
case "$architecture" in
    x86_64 | aarch64) target="$architecture-unknown-linux-gnu" ;;
    *) printf 'Unsupported RPM architecture: %s\n' "$architecture" >&2; exit 1 ;;
esac
mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
payload="$stage/payload"
licenses="$payload/usr/share/licenses/openpnp-rust"
"$repo/packaging/linux/stage-native.sh" "$payload" "$target"
install -d "$licenses"
install -m 0644 "$repo/LICENSE.txt" "$licenses/"
install -m 0644 "$repo/src/desktop/fonts/OFL.txt" "$licenses/Atkinson-Hyperlegible-Next-OFL.txt"

rpmbuild -bb \
    --define "_topdir $stage" \
    --define "_rpmdir $output" \
    --define "openpnp_version $version" \
    --define "openpnp_payload $payload" \
    "$repo/packaging/linux/openpnp-rust.spec"
