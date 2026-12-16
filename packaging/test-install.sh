#!/usr/bin/env bash
# Runs in a disposable Linux CI runner. All release downloads are anonymous.
set -euo pipefail
repo=https://github.com/kotek-7/damiao-motor-debug-tool
base="$repo/releases/download/v$VERSION"
menu=$(realpath packaging/test-menu.sh)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
fetch() { curl --retry 5 --retry-all-errors -fsSL "$1" -o "$2"; }
asset() {
    file="dm-tool-$VERSION-linux-x86_64.$1"
    fetch "$base/$file" "$file"
    fetch "$base/SHA256SUMS" SHA256SUMS
    awk -v file="$file" '$2 == file' SHA256SUMS | sha256sum -c -
}
smoke() {
    "$1" --version | grep -Fx "dm-tool $VERSION"
    "$1" feedback 002 1101234567892A35 011:002 | grep -F 'MOS 42 °C winding 53 °C'
}
case "$ROUTE" in
    archive)
        asset tar.gz
        tar xzf "$file" --strip-components=1
        smoke ./dm-tool
        bash "$menu" ./dm-tool
        ;;
    apt)
        asset deb
        docker run --rm -v "$dir:/pkg:ro" ubuntu:24.04 bash -ec '
          apt-get update -qq
          DEBIAN_FRONTEND=noninteractive apt-get install -y /pkg/*.deb
          dm-tool feedback 002 1101234567892A35 011:002 | grep -F "MOS 42 °C winding 53 °C"
          apt-get remove -y dm-tool
          ! command -v dm-tool'
        ;;
    dnf)
        asset rpm
        docker run --rm -v "$dir:/pkg:ro" fedora:44 bash -ec '
          dnf install -y /pkg/*.rpm
          dm-tool feedback 002 1101234567892A35 011:002 | grep -F "MOS 42 °C winding 53 °C"
          dnf remove -y dm-tool
          ! command -v dm-tool'
        ;;
    cargo)
        cargo install --locked --git "$repo.git" --tag "v$VERSION" --features gui --root "$dir/install" dm-tool
        smoke "$dir/install/bin/dm-tool"
        bash "$menu" "$dir/install/bin/dm-tool"
        cargo uninstall --root "$dir/install" dm-tool
        test ! -e "$dir/install/bin/dm-tool"
        ;;
    mise)
        fetch https://github.com/jdx/mise/releases/download/v2026.12.9/mise-v2026.12.9-linux-x64.tar.gz mise.tar.gz
        echo '3112ee794a9dcd23749df068b95acae96f4fb8380a0469f47aa7b2adcf8fac25  mise.tar.gz' | sha256sum -c -
        tar xzf mise.tar.gz
        export MISE_DATA_DIR="$dir/data" MISE_CACHE_DIR="$dir/cache" MISE_CONFIG_DIR="$dir/config" MISE_STATE_DIR="$dir/state"
        tool="github:kotek-7/damiao-motor-debug-tool[asset_pattern=dm-tool-*-linux-x86_64.tar.gz,postinstall=dm-tool desktop install]@$VERSION"
        export XDG_DATA_HOME="$dir/share"
        ./mise/bin/mise install "$tool"
        grep -F "$dir/data/installs/" "$XDG_DATA_HOME/applications/damiao-motor-debug-tool.desktop"
        ./mise/bin/mise exec "$tool" -- dm-tool feedback 002 1101234567892A35 011:002 | grep -F 'MOS 42 °C winding 53 °C'
        ./mise/bin/mise uninstall "$tool"
        ;;
    *) exit 2 ;;
esac
