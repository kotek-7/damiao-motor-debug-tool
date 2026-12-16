#!/usr/bin/env bash
set -eu
for entry in epaint_default_fonts Ubuntu-font-1.0 UFL.txt Hack-Regular.txt egui-icons.txt OFL.txt emoji-icon-font-mit-license.txt socketcan rust_xlsxwriter; do
    grep -Fq "$entry" "$1"
done
