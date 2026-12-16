#!/usr/bin/env bash
# debのディレクトリから、署名済みのaptリポジトリと利用者向けの接続設定を作る。
# 署名には、GNUPGHOMEの鍵束にある秘密鍵を使う。
set -euo pipefail
debs=$(realpath "${1:?pass the directory of .deb files}")
site=${2:?pass the output directory}
url=${3:?pass the public URL of the output directory}
mkdir -p "$site/pool" "$site/dists/stable/main/binary-amd64"
cd "$site"
cp "$debs"/*.deb pool/
apt-ftparchive packages pool > dists/stable/main/binary-amd64/Packages
grep -q '^Package: dm-tool$' dists/stable/main/binary-amd64/Packages
gzip -9nk dists/stable/main/binary-amd64/Packages
release=$(apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=dm-tool \
    -o APT::FTPArchive::Release::Label=dm-tool \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures=amd64 \
    -o APT::FTPArchive::Release::Components=main \
    release dists/stable)
echo "$release" > dists/stable/Release
gpg --batch --yes --clearsign --output dists/stable/InRelease dists/stable/Release
gpg --batch --yes --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release
{
    printf 'Types: deb\nURIs: %s\nSuites: stable\nComponents: main\nArchitectures: amd64\nSigned-By:\n' "$url"
    gpg --batch --armor --export | sed 's/^$/./; s/^/ /'
} > dm-tool.sources
