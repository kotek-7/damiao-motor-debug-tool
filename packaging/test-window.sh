#!/usr/bin/env bash
set -eu
dir=$(mktemp -d)
Xvfb -displayfd 3 -screen 0 1024x768x24 3>"$dir/display" & xvfb=$!
trap 'kill "$xvfb" ${gui:+"$gui"} 2>/dev/null || true; rm -rf "$dir"' EXIT
for _ in {1..50}; do test -s "$dir/display" && break; sleep .1; done
export DISPLAY=":$(cat "$dir/display")" LIBGL_ALWAYS_SOFTWARE=1
dm-tool gui & gui=$!
for _ in {1..30}; do
    kill -0 "$gui"
    if xwininfo -root -tree | grep -F 'DAMIAO Motor Debug Tool'; then exit 0; fi
    sleep 1
done
exit 1
