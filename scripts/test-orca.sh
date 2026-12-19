#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
if [[ -n "${DM_ORCA_BIN:-}" ]]; then
    dm_bin="$DM_ORCA_BIN"
else
    cargo build --offline --locked -p dm-tool --features gui
    dm_bin="${CARGO_TARGET_DIR:-target}/debug/dm-tool"
fi
base=$(mktemp -d)
echo "Speech and test logs: $base"
cp --reflink=auto "$dm_bin" "$base/dm-tool"
export DM_UI_DRIVER="$PWD/scripts/test-orca.py"
export WINIT_X11_SCALE_FACTOR=2
export XDG_RUNTIME_DIR="$base/run" XDG_CONFIG_HOME="$base/config" XDG_CACHE_HOME="$base/cache" XDG_DATA_HOME="$base/data" XDG_STATE_HOME="$base/state"
mkdir -m 700 -p "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$base/spd" "$base/log" "$XDG_CACHE_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME"
export GSETTINGS_BACKEND=memory LIBGL_ALWAYS_SOFTWARE=1 DM_UI_BIN="$base/dm-tool" LANG=C.UTF-8
unset WAYLAND_DISPLAY WAYLAND_SOCKET AT_SPI_BUS_ADDRESS DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE PULSE_SERVER
export ALSA_CONFIG_PATH="$base/alsa.conf"
cat >"$ALSA_CONFIG_PATH" <<ALSA
pcm.!default {
 type file
 slave.pcm { type null }
 file "$base/speech.raw"
 format "raw"
}
ALSA
cp -r /etc/speech-dispatcher/. "$base/spd"
cat >>"$base/spd/speechd.conf" <<CONF
AudioOutputMethod "alsa"
AudioALSADevice "default"
AddModule "espeak-ng" "sd_espeak-ng" "espeak-ng.conf"
DefaultModule espeak-ng
CONF
export DM_SPEECH_BASE="$base" SPEECHD_ADDRESS="unix_socket:$XDG_RUNTIME_DIR/speechd.sock"
xvfb-run -a -s '-screen 0 1400x1000x24' dbus-run-session -- bash -c '
set -eu
b=$DM_SPEECH_BASE
speech-dispatcher -s -C "$b/spd" -S "$XDG_RUNTIME_DIR/speechd.sock" -P "$b/spd.pid" -L "$b/log" -t 0 >"$b/dispatch.log" 2>&1 & sp=$!
trap "kill $sp 2>/dev/null || true" EXIT
for i in $(seq 1 50); do test -S "$XDG_RUNTIME_DIR/speechd.sock" && break; sleep .1; done
/usr/bin/orca --debug-file "$b/orca.log" >"$b/orca.out" 2>&1 & oc=$!
trap "kill $oc $sp 2>/dev/null || true" EXIT
sleep 2
/usr/bin/python3 "$DM_UI_DRIVER" >"$b/driver.log" 2>&1 || { cat "$b/driver.log" >&2; exit 1; }
sleep 1
'

for phrase in 'Queue completed' '37 complete, 2 failed' '2 complete, 0 failed' 'Periodic transmission stopped' 'Disabled' 'applied and read back' 'Disconnected by operator' 'State E: Overload'; do
    grep -F 'SPEECH OUTPUT:' "$base/orca.log" | grep -F "$phrase" >/dev/null
done
python3 - "$base/speech.raw" <<'PYEND'
from pathlib import Path
import sys
data = Path(sys.argv[1]).read_bytes()
assert any(data), "no synthesized audio samples"
print(f"{len(data)} bytes of PCM captured")
PYEND
# 合格時は大きい音声と実行ファイルの複製を消し、ログは残す。
rm -f "$base/speech.raw" "$base/dm-tool"
