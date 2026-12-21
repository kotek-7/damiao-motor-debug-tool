#!/usr/bin/env bash
# cargo-aboutはclarifyのファイルやハッシュが合わなくても警告だけで続行する。
# 明示指定した表示が実際に収録されたことを確かめる。
set -eu
for entry in epaint_default_fonts 'Source Foundry Authors' 'Bitstream Vera' 'emoji-icon-font.ttf' \
    'Ubuntu Font Licence v1.0' 'SIL Open Font License 1.1' 'Rich Felker' 'Frank Denis' \
    'Copyright 2014-2020 The Rust Project Developers' 'John McNamara' 'Phosphor Icons' socketcan nusb; do
    grep -Fq "$entry" "$1" || { echo "missing notice: $entry" >&2; exit 1; }
done
