#!/usr/bin/env bash
# Boot a temporary guest; CAN devices exist only inside that guest.
set -euo pipefail
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
kernel=${VCAN_KERNEL:?supply a Linux kernel with matching modules}
modules=${VCAN_MODULES:?supply the kernel module tree}
guest="$d/root"
mkdir -p "$guest"/{bin,dev,proc,sys,tmp}
bin=$(cargo test --locked -p can --test vcan --no-run --message-format=json | python3 -c 'import json,sys;print([a["executable"] for l in sys.stdin if (a:=json.loads(l)).get("executable")][-1])')
cp /usr/bin/busybox "$guest/bin"
ln -sf busybox "$guest/bin/sh"
cp /usr/bin/ip /usr/bin/slcand "$guest/bin"
cp "$bin" "$guest/test"
dmtest=$(cargo test --locked -p dm-tool --offline --test vcan --no-run --message-format=json | python3 -c 'import json,sys;print([a["executable"] for l in sys.stdin if (a:=json.loads(l)).get("executable","") and a["target"]["kind"]==["test"]][-1])')
cp "$dmtest" "$guest/tool-test"
strip -o "$guest/bin/dm-tool" "$PWD/target/debug/dm-tool"
mkdir -p "$(dirname "$guest$PWD/target/debug/dm-tool")"
ln -s /bin/dm-tool "$guest$PWD/target/debug/dm-tool"
gui_test=$(cargo test --locked -p dm-tool --features gui --bin dm-tool --offline --no-run --message-format=json | python3 -c 'import json,sys;print([a["executable"] for l in sys.stdin if (a:=json.loads(l)).get("executable")][-1])')
strip -o "$guest/gui-test" "$gui_test"
for lib in $(ldd "$bin" "$gui_test" /usr/bin/ip /usr/bin/slcand | awk '/=> \// {print $3} /^\s*\/.*ld-linux/ {print $1}' | sort -u); do cp -L --parents "$lib" "$guest"; done
cp -L --parents /lib64/ld-linux-x86-64.so.2 "$guest"
for mod in can can-raw can-dev vcan slcan; do
    file=$(find "$modules" -type f -name "$mod.ko*" -print -quit)
    case "$file" in
        *.zst) zstd -qdc "$file" > "$guest/$mod.ko" ;;
        *.xz) xz -dc "$file" > "$guest/$mod.ko" ;;
        *.ko) cp "$file" "$guest/$mod.ko" ;;
        *) echo "Missing guest module $mod" >&2; exit 1 ;;
    esac
done
cat > "$guest/init" <<'INIT'
#!/bin/sh
export PATH=/bin
/bin/busybox --install -s /bin
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mkdir -p /dev/pts /run && mount -t devpts devpts /dev/pts
exec </dev/console >/dev/console 2>&1
run() {
 for mod in can can-raw can-dev vcan slcan; do insmod /$mod.ko || return 1; done
 for link in vcanA vcanB; do /bin/ip link add "$link" type vcan || return 1; done
 /bin/ip link set vcanA mtu 72 up && /bin/ip link set vcanB mtu 16 up || return 1
 /bin/ip -j -d link show type vcan
 export DM_VCAN_A=vcanA DM_VCAN_B=vcanB
 /gui-test --list | grep -q "gui::empty_vcan_recovers_with_a_new_peer: test" || return 1
 /gui-test --ignored --exact gui::empty_vcan_recovers_with_a_new_peer --nocapture || return 1
 /gui-test --ignored --exact gui::a_vcan_that_returns_is_reopened_without_transmission --nocapture || return 1
 /gui-test --ignored --exact gui::gui_simulator_over_vcan_persists_state_switches_and_keeps_external_peer --nocapture || return 1
 /test --ignored --exact two_channel_round_trip --nocapture || return 1
 /tool-test --ignored --exact queue_validates_before_send_and_preserves_order --nocapture || return 1
 /tool-test --ignored --exact raw_cli_submits_one_padded_frame --nocapture || return 1
 /tool-test --ignored --exact separate_motor_process_and_isolated_reader --nocapture || return 1
 /tool-test --ignored --exact independent_virtual_motors_add_stop_and_reconnect_on_vcan --nocapture || return 1
 /tool-test --ignored --exact links_are_created_attached_and_removed --nocapture || return 1
 echo 'std 42 classic 1 55' >/tmp/rows
 dm-tool queue vcanB /tmp/rows 12 200 >/tmp/run.log 2>&1 &
 queue=$!
 for x in $(seq 1 30); do grep -q 'pass 1 row 1 submitted' /tmp/run.log && break; sleep .02; done
 grep -q 'pass 1 row 1 submitted' /tmp/run.log || return 1
 ip link set vcanB down || return 1
 wait "$queue" && return 1
 grep -q 'pass 2 row 1:' /tmp/run.log || return 1
 ip link set vcanB up || return 1
 dm-tool queue vcanB /tmp/rows 1 1 || return 1
 echo QUEUE_DOWN_RECONNECT_PASSED
 dm-tool simulate vcanB >/tmp/peer.log 2>&1 &
 peer=$!
 for x in $(seq 1 30); do grep -q Ready /tmp/peer.log && break; sleep .05; done
 grep -q Ready /tmp/peer.log || return 1
 ip link set vcanB down || return 1
 wait "$peer" && return 1
 cat /tmp/peer.log
 grep -q 'disconnected or down' /tmp/peer.log || return 1
 ip link set vcanB up || return 1
 dm-tool simulate vcanA distinct >/tmp/peerA.log 2>&1 &
 peerA=$!
 for x in $(seq 1 30); do grep -q Ready /tmp/peerA.log && break; sleep .05; done
 /gui-test --ignored --exact gui::worker::tests::vcan_drives_while_reading_registers --nocapture || return 1
 kill "$peerA"; wait "$peerA" || true
 /tool-test --ignored --exact separate_motor_process_and_isolated_reader --nocapture || return 1
 dm-tool link add-vcan vcan0 || return 1
 dm-tool simulate vcan0 distinct >/tmp/doc-sim.log 2>&1 &
 doc_sim=$!
 for x in $(seq 1 30); do grep -q 'Ready on vcan0' /tmp/doc-sim.log && break; sleep .05; done
 grep -q 'Ready on vcan0' /tmp/doc-sim.log || return 1
 disc=$(dm-tool discover vcan0) || return 1
 printf '%s\n' "$disc" | grep -q 'ESC 001 Master 002' || return 1
 printf '%s\n' "$disc" | grep -q 'ESC 011 Master 003' || return 1
 read_out=$(dm-tool read vcan0 01 02 0E) || return 1
 printf '%s\n' "$read_out" | grep -q 'sw_ver demo (64656D6F)' || return 1
 kill "$doc_sim"; wait "$doc_sim" || true
 dm-tool link delete-vcan vcan0 || return 1
 echo DOC_WALKTHROUGH_PASSED
}
run && echo GUEST_TEST_PASSED || echo GUEST_TEST_FAILED
poweroff -f
INIT
chmod +x "$guest/init"
(cd "$guest" && find . -print0 | cpio --null -o --format=newc --quiet | gzip -1 > "$d/init.cpio.gz")
accel=tcg
if [[ -r /dev/kvm && -w /dev/kvm ]]; then accel=kvm; fi
timeout 150 qemu-system-x86_64 -accel "$accel" -m 1536M -nodefaults -no-reboot -nographic -serial stdio -nic none -kernel "$kernel" -initrd "$d/init.cpio.gz" -append 'console=ttyS0 quiet panic=-1' </dev/null > "$d/serial.log" 2>&1 || true
cat "$d/serial.log"
grep -q GUEST_TEST_PASSED "$d/serial.log"
