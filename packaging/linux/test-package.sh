#!/usr/bin/env bash
# Run on a disposable Linux machine with a native Rust toolchain and package tools.
set -euo pipefail

format=${1:-deb}
case "$format" in
    deb)
        architecture=$(dpkg --print-architecture)
        installed_version() { dpkg-query -W -f='${Version}' openpnp-rust; }
        install_package() { "${admin[@]}" apt-get -y install "$work/openpnp-rust_${1}_${architecture}.deb"; }
        uninstall_package() { "${admin[@]}" apt-get -y purge openpnp-rust; }
        ;;
    rpm)
        architecture=$(rpm --eval '%{_arch}')
        installed_version() { rpm -q --queryformat '%{VERSION}' openpnp-rust; }
        install_package() { "${admin[@]}" dnf -y install "$work/$architecture/openpnp-rust-$1"-*."$architecture.rpm"; }
        uninstall_package() { "${admin[@]}" dnf -y --setopt=clean_requirements_on_remove=False remove openpnp-rust; }
        ;;
    *) printf 'Usage: %s [deb|rpm]\n' "$0" >&2; exit 2 ;;
esac
if installed_version >/dev/null 2>&1; then
    printf 'The lifecycle test requires a machine without an existing openpnp-rust package.\n' >&2
    exit 1
fi
admin=()
if (( EUID != 0 )); then
    admin=(sudo)
fi

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
work=$(mktemp -d)
cleanup() {
    if installed_version >/dev/null 2>&1; then
        uninstall_package || true
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT
# APT can read the local packages as its unprivileged download user.
chmod 0755 "$work"
legacy_home="$work/home"
legacy_config="$legacy_home/.openpnp2"
jobs="$legacy_home/jobs"
mkdir -p "$legacy_config" "$jobs"
fixture="$repo/src/test/resources/config/JobProcessorTest"
cp "$fixture/"{machine.xml,parts.xml,packages.xml} "$legacy_config/"
cp "$fixture/"*.xml "$jobs/"
job="$jobs/pnp-test-panelized.job.xml"
find "$legacy_config" "$jobs" -type f -print0 | xargs -0 sha256sum > "$work/user-data.sha256"
unset OPENPNP_CONFIG_DIR

launcher=/usr/share/applications/org.openpnp.OpenPnP.desktop
for version in '0.0.0~ci1' '0.0.0~ci2'; do
    "$repo/packaging/linux/build-$format.sh" "$work" "$version"
    install_package "$version"
    [[ $(installed_version) == "$version" ]]

    HOME="$legacy_home" /usr/bin/openpnp --version
    HOME="$legacy_home" /usr/bin/openpnp inspect "$job"
    HOME="$legacy_home" /usr/bin/openpnp simulate "$job" > "$work/simulation.json"
    grep -q '"operation": "place"' "$work/simulation.json"

    desktop-file-validate "$launcher"
    executable=$(sed -n 's/^Exec=\([^ ]*\) %f$/\1/p' "$launcher")
    [[ "$executable" == /usr/bin/openpnp-desktop ]]
    HOME="$legacy_home" LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a bash -s -- "$executable" "$job" <<'EOF'
set -euo pipefail
"$1" "$2" &
desktop=$!
trap 'kill "$desktop" 2>/dev/null || true; wait "$desktop" 2>/dev/null || true' EXIT
for _ in {1..100}; do
    kill -0 "$desktop"
    if xwininfo -root -tree | grep '"OpenPnP"' >/dev/null; then
        exit 0
    fi
    sleep 0.1
done
printf 'OpenPnP did not open a window under Xvfb.\n' >&2
exit 1
EOF
    sha256sum --quiet -c "$work/user-data.sha256"
done

uninstall_package
[[ ! -e /usr/bin/openpnp && ! -e /usr/bin/openpnp-desktop && ! -e "$launcher" ]]
sha256sum --quiet -c "$work/user-data.sha256"
