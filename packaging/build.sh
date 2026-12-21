#!/usr/bin/env bash
set -euo pipefail
export VERSION
VERSION=$(cargo metadata --locked --no-deps --format-version 1 | jq -r '.packages[] | select(.name=="dm-tool").version')
assets=${1:-dist/assets/$VERSION}
# Only these manuals belong in the binary distribution.
rm -rf -- dist/stage/docs
mkdir -p dist/stage/docs/guide dist/stage/docs/images "$assets"
cp docs/guide/installation.md docs/guide/getting-started.md dist/stage/docs/guide/
# The archive runs in place. System packages put the executable on PATH.
sed 's|@command@|./dm-tool|g' packaging/manual.md.in > dist/stage/README.md
sed 's|@command@|dm-tool|g' packaging/manual.md.in > dist/stage/system-manual.md
cp docs/images/gui-waveforms.png dist/stage/docs/images/
cargo about generate --locked --fail --manifest-path crates/dm-tool/Cargo.toml --config about.toml \
    --features gui --output-file dist/stage/THIRD-PARTY.txt packaging/third-party.hbs
bash packaging/check-notices.sh dist/stage/THIRD-PARTY.txt

target=x86_64-unknown-linux-gnu
dist build --artifacts=local --target "$target" --tag "v$VERSION"
archive="dm-tool-$target.tar.gz"
(cd target/distrib && sha256sum -c "$archive.sha256")
base="dm-tool-${VERSION}-linux-x86_64"
cp "target/distrib/$archive" "$assets/$base.tar.gz"
tar -xzf "target/distrib/$archive" --strip-components=1 -C dist/stage "dm-tool-$target/dm-tool"
# cargo installで導入した版のGUIは、この公開ファイルを開く。
cp dist/stage/THIRD-PARTY.txt "$assets/dm-tool-$VERSION-third-party.txt"
for format in deb rpm; do
    nfpm package --config packaging/nfpm.yaml --packager "$format" --target "$assets/$base.$format"
done
(cd "$assets" && sha256sum "$base".{deb,rpm,tar.gz} "dm-tool-$VERSION-third-party.txt" > SHA256SUMS)
