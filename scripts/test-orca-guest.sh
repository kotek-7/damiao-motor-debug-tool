#!/usr/bin/env bash
# Run scripts/test-orca.sh inside a temporary QEMU guest with a real vcan0 link.
set -euo pipefail
cd "$(dirname "$0")/.."
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
kernel=${VCAN_KERNEL:?supply a Linux kernel with matching modules}
modules=${VCAN_MODULES:?supply the kernel module tree}

cargo build --offline --locked -p dm-tool --features gui
strip -o "$d/dm-tool" "${CARGO_TARGET_DIR:-target}/debug/dm-tool"

guest="$d/root"
mkdir -p "$guest"/{bin,dev,proc,sys,tmp,mods,mnt/host,mnt/stage,mnt/rw,mnt/newroot}
cp /usr/bin/busybox "$guest/bin"
ln -sf busybox "$guest/bin/sh"
cp /usr/bin/ip "$guest/bin"
for lib in $(ldd /usr/bin/ip | awk '/=> \// {print $3} /^\s*\/.*ld-linux/ {print $1}' | sort -u); do
    cp -L --parents "$lib" "$guest"
done
cp -L --parents /lib64/ld-linux-x86-64.so.2 "$guest"

# Resolve module dependencies from modules.dep (9p, overlay, vcan) in load order.
python3 - "$modules" "$guest/mods" <<'PY'
import os, subprocess, sys
from pathlib import Path

mod_root = Path(sys.argv[1])
out_dir = Path(sys.argv[2])
dep_file = mod_root / "modules.dep"

deps = {}
by_name = {}
if dep_file.is_file():
    for line in dep_file.read_text().splitlines():
        if ":" not in line:
            continue
        target, rest = line.split(":", 1)
        target = target.strip()
        deps[target] = [p for p in rest.strip().split() if p]
        stem = Path(target).name.split(".ko")[0].replace("-", "_")
        by_name[stem] = target
else:
    for p in mod_root.rglob("*.ko*"):
        rel = str(p.relative_to(mod_root))
        stem = p.name.split(".ko")[0].replace("-", "_")
        by_name[stem] = rel

wanted = ["netfs", "fscache", "9pnet", "9pnet_virtio", "9p", "overlay", "can", "can_raw", "can_dev", "vcan"]
required = {"can", "can_raw", "can_dev", "vcan"}
seen = set()
ordered = []

def visit(rel):
    if rel in seen:
        return
    seen.add(rel)
    for d in deps.get(rel, []):
        visit(d)
    ordered.append(rel)

for name in wanted:
    rel = by_name.get(name)
    if rel is None:
        if name in required:
            sys.exit(f"Missing guest module: {name}")
        continue
    visit(rel)

load_list = []
for rel in ordered:
    src = mod_root / rel
    dst_name = Path(rel).name.split(".ko")[0] + ".ko"
    dst = out_dir / dst_name
    if str(src).endswith(".zst"):
        data = subprocess.check_output(["zstd", "-qdc", str(src)])
        dst.write_bytes(data)
    elif str(src).endswith(".xz"):
        data = subprocess.check_output(["xz", "-dc", str(src)])
        dst.write_bytes(data)
    else:
        dst.write_bytes(src.read_bytes())
    load_list.append(dst_name)

(out_dir / "load.list").write_text("\n".join(load_list) + "\n")
PY

cat > "$guest/init" <<INIT
#!/bin/sh
export PATH=/bin
/bin/busybox --install -s /bin
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
exec </dev/console >/dev/console 2>&1
run() {
 while read -r mod; do
  [ -n "\$mod" ] || continue
  insmod "/mods/\$mod" || return 1
 done < /mods/load.list
 /bin/ip link set lo up || return 1
 /bin/ip link add dev vcan0 type vcan || return 1
 /bin/ip link set up vcan0 || return 1
 mount -t 9p -o trans=virtio,version=9p2000.L,cache=loose,ro host /mnt/host || return 1
 mount -t 9p -o trans=virtio,version=9p2000.L,cache=loose,ro stage /mnt/stage || return 1
 mount -t tmpfs -o size=1024M tmpfs /mnt/rw || return 1
 mkdir -p /mnt/rw/upper /mnt/rw/work
 mount -t overlay overlay -o lowerdir=/mnt/host,upperdir=/mnt/rw/upper,workdir=/mnt/rw/work /mnt/newroot || return 1
 mount --bind /dev /mnt/newroot/dev || return 1
 mkdir -p /mnt/newroot/dev/pts /mnt/newroot/dev/shm /mnt/newroot/proc /mnt/newroot/sys /mnt/newroot/run /mnt/newroot/tmp
 mount -t devpts devpts /mnt/newroot/dev/pts || return 1
 mount -t tmpfs tmpfs /mnt/newroot/dev/shm || return 1
 mount --bind /proc /mnt/newroot/proc || return 1
 mount --bind /sys /mnt/newroot/sys || return 1
 mount -t tmpfs tmpfs /mnt/newroot/run || return 1
 mount -t tmpfs -o size=1024M tmpfs /mnt/newroot/tmp || return 1
 cp /mnt/stage/dm-tool /mnt/newroot/tmp/dm-tool || return 1
 chmod 755 /mnt/newroot/tmp/dm-tool || return 1
 chmod 1777 /mnt/newroot/tmp /mnt/newroot/dev/shm || return 1
 chroot /mnt/newroot /usr/bin/setpriv --reuid=$(id -u) --regid=$(id -g) --clear-groups \
  /usr/bin/env -i \
  PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
  HOME=/tmp \
  USER="${USER:-runner}" \
  DM_ORCA_BIN=/tmp/dm-tool \
  /bin/bash -c 'cd "$PWD" && bash scripts/test-orca.sh'
}
run && echo ORCA_GUEST_PASSED || echo ORCA_GUEST_FAILED
poweroff -f
INIT
chmod +x "$guest/init"
(cd "$guest" && find . -print0 | cpio --null -o --format=newc --quiet | gzip -1 > "$d/init.cpio.gz")
accel=tcg
cpu_args=()
if [[ -r /dev/kvm && -w /dev/kvm ]]; then
    accel=kvm
    cpu_args=(-cpu host)
fi
echo "QEMU accelerator: $accel"
cpus=$(nproc)
if (( cpus > 4 )); then cpus=4; fi
timeout 2400 qemu-system-x86_64 \
    -accel "$accel" "${cpu_args[@]}" -smp "$cpus" -m 2048M -nodefaults -no-reboot -nographic \
    -serial stdio -nic none \
    -virtfs local,path=/,mount_tag=host,security_model=none,readonly=on,multidevs=remap \
    -virtfs local,path="$d",mount_tag=stage,security_model=none,readonly=on \
    -kernel "$kernel" -initrd "$d/init.cpio.gz" \
    -append 'console=ttyS0 quiet panic=-1' \
    </dev/null > "$d/serial.log" 2>&1 || true
cat "$d/serial.log"
grep -q ORCA_GUEST_PASSED "$d/serial.log"
