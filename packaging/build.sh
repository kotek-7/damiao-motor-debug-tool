#!/usr/bin/env bash
set -euo pipefail
export VERSION
VERSION=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["workspace"]["package"]["version"])')
cargo build --release --locked -p dm-tool --features gui
mkdir -p dist/stage dist/assets
install -m 755 target/release/dm-tool dist/stage/dm-tool
strip dist/stage/dm-tool
cp LICENSE README.md dist/stage/
cp -R docs dist/stage/
tar -czf "dist/assets/dm-tool-${VERSION}-linux-x86_64.tar.gz" -C dist/stage dm-tool LICENSE README.md docs
for format in deb rpm; do
    nfpm package --config packaging/nfpm.yaml --packager "$format" --target "dist/assets/dm-tool-${VERSION}-linux-x86_64.$format"
done
(cd dist/assets && sha256sum -- *.deb *.rpm *.tar.gz > SHA256SUMS)
