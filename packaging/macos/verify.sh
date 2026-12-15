#!/bin/bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo "Usage: $0 first-version.dmg-or-app newer-version.dmg" >&2
    exit 2
fi

script_dir=$(cd -- "$(dirname -- "$0")" && pwd)
repo=$(cd -- "$script_dir/../.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/openpnp-install-test.XXXXXXXX")
mountpoint="$scratch/image"
mounted=false
cleanup() {
    if $mounted && ! hdiutil detach -quiet "$mountpoint"; then
        echo "Could not detach $mountpoint; the temporary files are preserved." >&2
        return
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT

export HOME="$scratch/home"
export OPENPNP_CONFIG_DIR="$HOME/.openpnp2"
export JAVA_HOME="$scratch/unused-java"
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
mkdir -p -- "$mountpoint" "$scratch/Applications" "$OPENPNP_CONFIG_DIR" "$HOME/Documents"
fixture="$repo/src/test/resources/config/JobProcessorTest"
cp "$fixture"/{machine,packages,parts}.xml "$OPENPNP_CONFIG_DIR/"
cp "$fixture"/{pnp-test-panelized.job,pnp-test.board,pnp-test.panel}.xml "$HOME/Documents/"
job="$HOME/Documents/pnp-test-panelized.job.xml"
app="$scratch/Applications/OpenPnP.app"

fingerprint() {
    shasum -a 256 "$OPENPNP_CONFIG_DIR/"*.xml "$HOME/Documents/"*.xml
}
expected=$(fingerprint)

install_image() {
    local image=$1
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mountpoint" "$image"
    mounted=true
    [[ $(readlink "$mountpoint/Applications") == /Applications ]]
    local source="$mountpoint/OpenPnP.app"
    codesign --verify --deep --strict "$source"
    if [[ -d "$app" ]]; then
        mv -- "$app" "$scratch/replaced.app"
    fi
    ditto "$source" "$app"
    hdiutil detach -quiet "$mountpoint"
    mounted=false
    codesign --verify --deep --strict "$app"
}

version() {
    plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist"
}

start() {
    "$app/Contents/MacOS/openpnp" --version
    "$app/Contents/MacOS/openpnp" inspect "$job"
    "$app/Contents/MacOS/openpnp" simulate "$job" --config "$OPENPNP_CONFIG_DIR" > "$scratch/simulation.json"
    if [[ ${OPENPNP_MACOS_SKIP_WINDOW_SMOKE:-0} == 1 ]]; then
        printf 'Skipped the desktop window check for a headless session.\n'
    else
        swift "$script_dir/verify-launch.swift" "$app" "$job"
    fi
    [[ $(fingerprint) == "$expected" ]]
}

if [[ -f "$1/Contents/Info.plist" ]]; then
    ditto "$1" "$app"
    first_version=$(version)
    printf 'Staged the existing OpenPnP %s bundle\n' "$first_version"
else
    install_image "$1"
    first_version=$(version)
    printf 'Installed OpenPnP %s\n' "$first_version"
    start
fi
install_image "$2"
second_version=$(version)
if [[ "$first_version" == "$second_version" ]]; then
    echo 'Supply images with different versions so the replacement can be verified.' >&2
    exit 1
fi
printf 'Replaced OpenPnP %s with %s\n' "$first_version" "$second_version"
start
rm -rf -- "$app"
[[ ! -e "$app" && $(fingerprint) == "$expected" ]]
printf 'Removed OpenPnP. The installed bundles were isolated and the legacy configuration and jobs are byte-for-byte unchanged.\n'
