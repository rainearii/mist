#!/bin/bash
# Run only the trusted client and Python as host inputs. Never extract community archives here.
set -euo pipefail
if [[ $# != 3 && $# != 5 ]]; then
    echo "Usage: $0 MUD_CLIENT ARCHIVE_DIR VMLINUZ [SHARD SHARDS]" >&2
    exit 2
fi
shard=${4:-0}
shards=${5:-1}
[[ $shard =~ ^[0-9]+$ && $shards =~ ^[1-9][0-9]*$ ]] && (( shard < shards )) || exit 2
here=$(cd "$(dirname "$0")" && pwd)
client=$(realpath "$1")
archives=$(realpath "$2")
kernel=$(realpath "$3")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root="$work/root"
mkdir -p "$root"/{bin,dev,proc,sys,tmp,usr/bin,usr/lib,lib64,lib/x86_64-linux-gnu,archives,tests,etc/ssl/certs}
chmod 755 "$root"
install -m755 "$client" "$root/mist-client"
install -m755 "$(command -v busybox)" "$root/bin/busybox"
ln -s busybox "$root/bin/sh"
install -m755 /usr/bin/python3.12 "$root/usr/bin/python3.12"
cp -r /usr/lib/python3.12 "$root/usr/lib/"
cp -L /lib64/ld-linux-x86-64.so.2 "$root/lib64/"
cp -L /lib/x86_64-linux-gnu/{libgcc_s.so.1,libm.so.6,libc.so.6,libpcre2-8.so.0,libexpat.so.1,libz.so.1,libcrypto.so.3,libbz2.so.1.0,liblzma.so.5,libffi.so.8} "$root/lib/x86_64-linux-gnu/"
# The offline HTTP client expects a nonempty root store. Never copy host configuration.
cp /usr/share/ca-certificates/mozilla/ISRG_Root_X1.crt "$root/etc/ssl/certs/ca-certificates.crt"
echo '127.0.0.1 localhost' > "$root/etc/hosts"
touch "$root/etc/mud-catalogue-disposable-guest"
cp "$here"/catalogue.{py,json} "$here/catalogue_repairs.py" "$root/tests/"
python3 - "$root" "$archives" "$shard" "$shards" <<'PY'
import json, os, pathlib, shutil, sys
sys.path.insert(0, str(pathlib.Path(sys.argv[1]) / "tests"))
from catalogue import COMPANIONS, EXAMPLES, REPAIR_EXAMPLES
repairs = os.environ.get("CATALOGUE_REPAIRS") == "1"
root, inputs = map(pathlib.Path, sys.argv[1:3])
for index, item in enumerate(json.loads((root / "tests/catalogue.json").read_text())["items"]):
    name = item["file"]
    examples = os.environ.get("CATALOGUE_EXAMPLES") == "1"
    if repairs and name not in REPAIR_EXAMPLES:
        continue
    if not (examples and name in COMPANIONS.values()):
        if index % int(sys.argv[4]) != int(sys.argv[3]) or (examples and name not in EXAMPLES):
            continue
    if pathlib.Path(name).name != name or not (inputs / name).is_file() or (inputs / name).is_symlink():
        raise ValueError(name)
    dest = root / "archives" / name
    shutil.copyfile(inputs / name, dest)
    dest.chmod(0o644)
PY
cat > "$root/init" <<'SH'
#!/bin/sh
export PATH=/bin:/usr/bin HOME=/ TMPDIR=/tmp LANG=C.UTF-8
/bin/busybox --install -s /bin
mount -t devtmpfs devtmpfs /dev
exec </dev/null >/dev/ttyS0 2>&1
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mkdir -p /dev/shm
mount -t tmpfs tmpfs /dev/shm
chmod 1777 /tmp
ip link set lo up
cd /tests
/usr/bin/python3.12 -BS catalogue.py run --binary /mist-client --archives /archives $(cat /shard)
echo "GUEST_EXIT=$?"
poweroff -f
SH
echo "--shard $shard --shards $shards" > "$root/shard"
if [[ ${CATALOGUE_EXAMPLES:-0} == 1 ]]; then echo "--examples" >> "$root/shard"; fi
if [[ ${CATALOGUE_REPAIRS:-0} == 1 ]]; then echo "--repairs" >> "$root/shard"; fi
chmod 755 "$root/init"
(cd "$root" && find . -print0 | cpio -0 -o -H newc --owner=0:0) > "$work/initrd"
# No host shares, guest NICs, display, monitor or persistent disk.
timeout --kill-after=5 3600 qemu-system-x86_64 -machine pc,accel=tcg -cpu max -m 1400 -smp 2 \
    -nodefaults -no-user-config -display none -monitor none -serial stdio -nic none -no-reboot \
    -sandbox on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny \
    -kernel "$kernel" -initrd "$work/initrd" \
    -append 'console=ttyS0 quiet panic=1 rdinit=/init random.trust_cpu=on' </dev/null |
    tr -d '\r' | tee "$work/results"
grep -qx 'GUEST_EXIT=0' "$work/results"
