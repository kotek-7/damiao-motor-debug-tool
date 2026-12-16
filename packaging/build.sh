#!/usr/bin/env bash
set -euo pipefail
export VERSION
VERSION=$(cargo metadata --locked --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="dm-tool").version')
mkdir -p dist/stage/docs/images dist/assets
cp docs/installation.md docs/vcan.md dist/stage/docs/
cp docs/images/gui-waveforms.png dist/stage/docs/images/
python3 packaging/third-party.py dist/stage/THIRD-PARTY.txt
bash packaging/check-notices.sh dist/stage/THIRD-PARTY.txt

dist build --artifacts=local --tag "v$VERSION"
archive=dm-tool-x86_64-unknown-linux-gnu.tar.gz
(cd target/distrib && sha256sum -c "$archive.sha256")
base="dm-tool-${VERSION}-linux-x86_64"
cp "target/distrib/$archive" "dist/assets/$base.tar.gz"
tar -xzf "target/distrib/$archive" --strip-components=1 -C dist/stage "dm-tool-x86_64-unknown-linux-gnu/dm-tool"
for format in deb rpm; do
    nfpm package --config packaging/nfpm.yaml --packager "$format" --target "dist/assets/$base.$format"
done
(cd dist/assets && sha256sum "$base".{deb,rpm,tar.gz} > SHA256SUMS)
