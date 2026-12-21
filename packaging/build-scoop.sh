#!/usr/bin/env bash
# 最新リリースのWindows ZIPとそのSHA-256から、GitHub Pages配信用のScoopマニフェストを生成する。
set -euo pipefail
version=${1:?pass the release version without leading v}
sums=${2:?pass the path to SHA256SUMS}
out=${3:?pass the output directory}
zip="dm-tool-${version}-windows-x86_64.zip"
hash=$(awk -v file="$zip" '$2 == file { print tolower($1) }' "$sums")
if [[ ! "$hash" =~ ^[0-9a-f]{64}$ ]]; then
    echo "missing or invalid SHA-256 for $zip in $sums" >&2
    exit 1
fi
mkdir -p "$out"
jq -n \
    --arg version "$version" \
    --arg url "https://github.com/kotek-7/damiao-motor-debug-tool/releases/download/v${version}/${zip}" \
    --arg hash "$hash" \
    '{
        version: $version,
        description: "Configure, drive and analyze DAMIAO motors over CAN",
        homepage: "https://github.com/kotek-7/damiao-motor-debug-tool",
        license: "MIT",
        architecture: {
            "64bit": {
                url: $url,
                hash: $hash
            }
        },
        bin: "dm-tool.exe",
        shortcuts: [
            ["dm-tool.exe", "DAMIAO Motor Debug Tool", "gui", "icon.ico"]
        ]
    }' > "$out/dm-tool.json"
