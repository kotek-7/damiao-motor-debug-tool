#!/usr/bin/env bash
set -euo pipefail
export VERSION
VERSION=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')
cargo build --release --locked -p dm-tool --features gui
mkdir -p dist/stage dist/assets
install -m 755 target/release/dm-tool dist/stage/dm-tool
strip dist/stage/dm-tool
cp LICENSE README.md dist/stage/
mkdir -p dist/stage/docs/images
cp docs/installation.md docs/vcan.md dist/stage/docs/
cp docs/images/gui-waveforms.png dist/stage/docs/images/
python3 packaging/third-party.py dist/stage/THIRD-PARTY.txt
bash packaging/check-notices.sh dist/stage/THIRD-PARTY.txt
tar -czf "dist/assets/dm-tool-${VERSION}-linux-x86_64.tar.gz" -C dist/stage dm-tool LICENSE THIRD-PARTY.txt README.md docs/installation.md docs/vcan.md docs/images/gui-waveforms.png
for format in deb rpm; do
    nfpm package --config packaging/nfpm.yaml --packager "$format" --target "dist/assets/dm-tool-${VERSION}-linux-x86_64.$format"
done
(cd dist/assets && sha256sum -- *.deb *.rpm *.tar.gz > SHA256SUMS)
