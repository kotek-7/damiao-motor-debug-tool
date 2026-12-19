#!/usr/bin/env bash
# Exercise the candidate files before any GitHub release is published.
set -euo pipefail
assets=$(realpath "${1:?pass the candidate asset directory}")
(cd "$assets" && sha256sum -c SHA256SUMS)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar xf "$assets"/*.tar.gz --strip-components=1 -C "$work"
bash packaging/check-notices.sh "$work/THIRD-PARTY.txt"
grep -Fx "./dm-tool gui" "$work/README.md"
test -f "$work/docs/guide/installation.md"
test -f "$work/docs/guide/getting-started.md"
test ! -e "$work/docs/contributing/architecture.md"
test ! -e "$work/docs/design.md"
(cd "$work" && ./dm-tool feedback 002 1101234567892A35 011:002 | grep -F 'MOS 42 °C winding 53 °C')
bash packaging/test-menu.sh "$work/dm-tool"
for image in ubuntu:24.04 fedora:44; do
    docker run --rm -v "$assets:/pkg:ro" -v "$PWD/packaging:/test:ro" "$image" bash -euc '
        if command -v apt-get >/dev/null; then
            apt-get update -qq
            DEBIAN_FRONTEND=noninteractive apt-get install -y /pkg/*.deb xvfb xauth x11-utils libgl1-mesa-dri desktop-file-utils
        else
            dnf install -y /pkg/*.rpm xorg-x11-server-Xvfb xorg-x11-xauth xwininfo mesa-dri-drivers mesa-libGL mesa-libEGL desktop-file-utils
        fi
        bash /test/check-notices.sh /usr/share/licenses/dm-tool/THIRD-PARTY.txt
        grep -Fx "dm-tool gui" /usr/share/dm-tool/README.md
        dm-tool feedback 002 1101234567892A35 011:002 | grep -F "MOS 42 °C winding 53 °C"
        bash /test/test-window.sh
        entry=/usr/share/applications/damiao-motor-debug-tool.desktop
        desktop-file-validate "$entry"
        test -f /usr/share/icons/hicolor/256x256/apps/damiao-motor-debug-tool.png
        if command -v apt-get >/dev/null; then apt-get remove -y dm-tool; else dnf remove -y dm-tool; fi
        ! command -v dm-tool
        test ! -e "$entry"'
done
