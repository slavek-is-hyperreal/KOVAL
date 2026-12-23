#!/bin/bash
# Post-install self-test for koval-jail. Run as root right after setup-host.sh:
#   sudo deploy/firecracker/selftest.sh <vmlinux> <rootfs.squashfs> [service-user]
# It checks that bad input is refused and that one hello-world job runs and
# returns its output through the single output disk.
set -uo pipefail
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -ge 2 ] || { echo "usage: sudo $0 <vmlinux> <rootfs.squashfs> [service-user]" >&2; exit 1; }
KERNEL=$(realpath -e "$1"); ROOTFS=$(realpath -e "$2"); SVC=${3:-koval}
HERE=$(cd "$(dirname "$0")" && pwd)
HELPER=/usr/local/libexec/koval/koval-jail
JOBS_BASE=/srv/koval/jobs; CHROOT_BASE=/srv/koval/jail
# shellcheck disable=SC1091
[ -f /etc/koval/jail.conf ] && . /etc/koval/jail.conf
JOBS=$JOBS_BASE
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass + 1)); }
bad() { echo "FAIL: $*"; fail=$((fail + 1)); }
as_svc() { runuser -u "$SVC" -- "$@"; }
# The checkout is often in a home directory the service user cannot enter: root reads, the service user writes.
give() { as_svc tee "$2" < "$1" > /dev/null && as_svc chmod 0755 "$2"; }
jail() { as_svc sudo -n "$HELPER" "$@" >/dev/null 2>&1; echo $?; }

# 1. Refusals.
[ "$(jail run not-a-uuid 10 1 128)" = 2 ] && ok "bad uuid refused" || bad "bad uuid"
U=11111111-2222-3333-4444-555555555555
[ "$(jail run $U 010 1 128)" = 2 ] && ok "leading zero refused" || bad "leading zero"
[ "$(jail run $U 10 99 128)" = 2 ] && ok "too many vcpus refused" || bad "vcpus"
[ "$(jail run $U 10 1 128)" = 13 ] && ok "missing job dir refused" || bad "missing job dir"
[ "$(runuser -u nobody -- sudo -n "$HELPER" run $U 10 1 128 >/dev/null 2>&1; echo $?)" != 0 ] \
    && ok "other users cannot run the helper" || bad "helper open to other users"

# 2. Symlink in the job dir must not let root read a file the service user cannot.
J=$JOBS/$U
as_svc mkdir -m 0700 "$J"
for f in vmlinux rootfs.squashfs ctl.img out.img; do as_svc touch "$J/$f"; done
as_svc ln -s /etc/shadow "$J/in.img"
[ "$(jail run $U 10 1 128)" = 13 ] && ok "symlink to /etc/shadow refused" || bad "symlink"
rm -f -- "$J"/in.img
# A hard link to a root-only file cannot even be created by the service user
# (fs.protected_hardlinks=1), so the helper never sees one.
as_svc ln /etc/shadow "$J/in.img" 2>/dev/null && bad "service user could hard-link /etc/shadow" \
    || ok "hard link to /etc/shadow impossible for the service user"
rm -f -- "$J"/vmlinux "$J"/rootfs.squashfs "$J"/ctl.img "$J"/out.img "$J"/in.img; rmdir "$J"

# 3. Hello world through the real sandbox.
H=22222222-3333-4444-5555-666666666666
J=$JOBS/$H
# Leftovers of an earlier self-test run.
[ -d "$J" ] && [ ! -L "$J" ] && rm -r --one-file-system -- "$J"
W=$(as_svc mktemp -d -p "$JOBS")
as_svc mkdir "$W/ctl" "$W/in"
give "$HERE/guest-init.sh" "$W/ctl/init.sh"
printf '%s' 'echo hello-from-koval > "$OUT/hello.txt"' | as_svc tee "$W/ctl/cmd" >/dev/null
as_svc mkdir -m 0700 "$J"
give "$KERNEL" "$J/vmlinux"; give "$ROOTFS" "$J/rootfs.squashfs"
as_svc truncate -s 16M "$J/ctl.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/ctl" "$J/ctl.img"
# Large sparse images, as real jobs use: copies must stay sparse.
as_svc truncate -s 8G "$J/in.img";  as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/in" "$J/in.img"
as_svc truncate -s 2G "$J/out.img"
t0=$(date +%s)
rc=$(jail run $H 60 1 256)
elapsed=$(( $(date +%s) - t0 ))
[ "$elapsed" -le 20 ] && ok "job with 8 GiB sparse input finished in ${elapsed}s" \
    || bad "job took ${elapsed}s (sparse copies should take well under 20s)"
if [ "$rc" = 0 ]; then
    as_svc mkdir "$W/out" "$W/meta"
    give "$HERE/extract-output.py" "$W/extract-output.py"
    if as_svc python3 -I "$W/extract-output.py" "$J/out.img" "$W/out" "$W/meta" >/dev/null \
       && [ "$(as_svc cat "$W/out/hello.txt")" = hello-from-koval ]; then
        ok "hello world job returned its output"
    else
        bad "hello world output missing"
    fi
else
    bad "hello world job exit code $rc"
fi
out_size=$(stat -c %s "$J/out.img"); out_used=$(du -k "$J/out.img" | cut -f1)
[ "$out_size" = $((2 * 1024 * 1024 * 1024)) ] && [ "$out_used" -lt 262144 ] \
    && ok "output disk returned sparse with exact size ($out_used KiB used)" \
    || bad "output disk size $out_size, $out_used KiB used"
[ -z "$(ls "$CHROOT_BASE/firecracker" 2>/dev/null)" ] && [ -z "$(ls "$CHROOT_BASE/staging" 2>/dev/null)" ] \
    && ok "jail and staging cleaned up" || bad "jail or staging left behind"
[ ! -d /sys/fs/cgroup/koval/$H ] && ok "cgroup cleaned up" || bad "cgroup left behind"
echo "job files kept for inspection: $J and $W"
echo "PASS=$pass FAIL=$fail"
[ "$fail" -eq 0 ]
