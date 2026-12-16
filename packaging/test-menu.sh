#!/usr/bin/env bash
# 利用者のメニューを変えないよう、一時的なデータ領域で登録と削除を確かめる。
set -euo pipefail
tool=$(realpath "${1:?pass the dm-tool executable}")
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
export HOME="$dir" XDG_DATA_HOME="$dir/share" XDG_CONFIG_HOME="$dir/config"
entry="$XDG_DATA_HOME/applications/damiao-motor-debug-tool.desktop"
icon="$XDG_DATA_HOME/icons/hicolor/256x256/apps/damiao-motor-debug-tool.png"
"$tool" desktop install
grep -Fx "Exec=\"$tool\" gui" "$entry"
grep -Fx "TryExec=$tool" "$entry"
test -s "$icon"
"$tool" desktop uninstall
test ! -e "$entry"
test ! -e "$icon"
