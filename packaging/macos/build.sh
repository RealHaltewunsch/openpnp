#!/bin/bash
set -euo pipefail

if [[ $(uname -s) != Darwin ]]; then
    echo 'Build the macOS disk image on macOS with the Xcode command line tools.' >&2
    exit 1
fi
if [[ $# -gt 1 ]]; then
    echo "Usage: $0 [output-directory]" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(cd -- "$script_dir/../.." && pwd)
output=${1:-"$repo/dist/macos"}
version=${OPENPNP_VERSION:-$(tr -d '\r\n' < "$repo/VERSION.txt")}
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Invalid macOS release version: $version" >&2
    exit 2
fi

identity=${OPENPNP_MACOS_SIGN_IDENTITY:--}
notary_profile=${OPENPNP_MACOS_NOTARY_PROFILE:-}
if [[ -n "$notary_profile" && "$identity" != 'Developer ID Application:'* ]]; then
    echo 'Notarization requires a Developer ID Application signing identity.' >&2
    exit 2
fi

mkdir -p -- "$output"
output=$(cd -- "$output" && pwd)
stage=$(mktemp -d "${TMPDIR:-/tmp}/openpnp-dmg.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT

cd -- "$repo"
toolchain=${OPENPNP_RUST_TOOLCHAIN:-1.85.0}
cargo_bin=$(rustup which --toolchain "$toolchain" cargo)
export PATH="$(dirname -- "$cargo_bin"):$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target}"
"$cargo_bin" build --locked --release --all-features --bins

image_root="$stage/image"
app="$image_root/OpenPnP.app"
contents="$app/Contents"
mkdir -p -- "$contents/MacOS" "$contents/Resources"
install -m 755 "$CARGO_TARGET_DIR/release/openpnp-desktop" "$contents/MacOS/openpnp-desktop"
install -m 755 "$CARGO_TARGET_DIR/release/openpnp" "$contents/MacOS/openpnp"
install -m 644 "$repo/src/main/resources/icons/OpenPnP-logo.icns" "$contents/Resources/OpenPnP.icns"
install -m 644 "$repo/LICENSE.txt" "$contents/Resources/LICENSE.txt"
install -m 644 "$repo/src/desktop/fonts/OFL.txt" "$contents/Resources/AtkinsonHyperlegibleNext-OFL.txt"
sed "s/@VERSION@/$version/g" "$script_dir/Info.plist" > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"
ln -s /Applications "$image_root/Applications"

sign_options=(--sign "$identity" --force)
if [[ "$identity" == - ]]; then
    sign_options+=(--timestamp=none)
else
    sign_options+=(--timestamp --options runtime)
fi
codesign "${sign_options[@]}" --identifier org.openpnp.openpnp.cli "$contents/MacOS/openpnp"
codesign "${sign_options[@]}" "$app"
codesign --verify --deep --strict "$app"

arch=$(lipo -archs "$contents/MacOS/openpnp-desktop" | tr ' ' '-')
image="$stage/OpenPnP-$version-macos-$arch.dmg"
hdiutil create -quiet -volname OpenPnP -srcfolder "$image_root" -fs HFS+ -format UDZO "$image"
if [[ "$identity" != - ]]; then
    codesign --sign "$identity" --timestamp --identifier org.openpnp.openpnp.dmg "$image"
    codesign --verify --strict "$image"
fi
if [[ -n "$notary_profile" ]]; then
    notary_arguments=(--keychain-profile "$notary_profile")
    if [[ -n ${OPENPNP_MACOS_NOTARY_KEYCHAIN:-} ]]; then
        notary_arguments+=(--keychain "$OPENPNP_MACOS_NOTARY_KEYCHAIN")
    fi
    xcrun notarytool submit "$image" "${notary_arguments[@]}" --wait
    xcrun stapler staple "$image"
    xcrun stapler validate "$image"
fi
hdiutil verify -quiet "$image"
mv -- "$image" "$output/"
printf '%s\n' "$output/$(basename -- "$image")"
