#!/usr/bin/env bash
# 公開中のaptリポジトリを利用者と同じ手順で登録し、指定した版が入ることを確かめる。
set -euo pipefail
docker run --rm -e VERSION="${1:?pass the expected version}" ubuntu:24.04 bash -euc '
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq curl ca-certificates
    curl -fsSLo /etc/apt/sources.list.d/dm-tool.sources https://kotek-7.github.io/damiao-motor-debug-tool/apt/dm-tool.sources
    # Pagesのキャッシュが前の版を返す間は待つ。
    for _ in $(seq 40); do
        apt-get update --error-on=any && apt-cache policy dm-tool | grep -F "Candidate: $VERSION" && break
        sleep 20
    done
    DEBIAN_FRONTEND=noninteractive apt-get install -y dm-tool
    dm-tool --version | grep -Fx "dm-tool $VERSION"
    test -f /usr/share/applications/damiao-motor-debug-tool.desktop'
