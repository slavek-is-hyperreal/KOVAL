#!/bin/bash
# Post-install self-test for koval-jail. Run as root right after setup-host.sh:
#   sudo core/sandbox/selftest.sh <vmlinux> <rootfs.squashfs> [service-user]
# It checks that bad input is refused, that one hello-world job runs and
# returns its output through the single output disk, and that every run has a
# user, a jail and a cgroup of its own and leaves nothing, also when the helper
# is killed. It stops only its own jobs. (test-jail.sh tests the same helper
# without root, with a stand-in for the jailer.)
set -uo pipefail
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -ge 2 ] || { echo "usage: sudo $0 <vmlinux> <rootfs.squashfs> [service-user]" >&2; exit 1; }
KERNEL=$(realpath -e "$1"); ROOTFS=$(realpath -e "$2"); SVC=${3:-koval}
HERE=$(cd "$(dirname "$0")" && pwd)
HELPER=/usr/local/libexec/koval/koval-jail
JOBS_BASE=/srv/koval/jobs; CHROOT_BASE=/srv/koval/jail; UID_BASE=400000
CGROUPS=/sys/fs/cgroup/koval; LOCKS=/run/koval-jail
# shellcheck disable=SC1091
[ -f /etc/koval/jail.conf ] && . /etc/koval/jail.conf
JOBS=$JOBS_BASE
TMP=$(mktemp -d) # root's, 0700
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass + 1)); }
bad() { echo "FAIL: $*"; fail=$((fail + 1)); }
as_svc() { runuser -u "$SVC" -- "$@"; }
# The checkout is often in a home directory the service user cannot enter: root reads, the service user writes.
give() { as_svc tee "$2" < "$1" > /dev/null && as_svc chmod 0755 "$2"; }
jail() { as_svc sudo -n "$HELPER" "$@" >/dev/null 2>&1; echo $?; }
# What is left of a job id; other jobs may run at the same time.
left() { find "$CHROOT_BASE" "$CGROUPS" -mindepth 1 -maxdepth 2 -name "*$1*"; }
vms() { pgrep -f "firecracker .*$1"; } # the VM processes of a job id
uid_of() { awk '/^Uid:/ { print $2 }' "/proc/$1/status" 2>/dev/null; }
# Up to a minute: on a slow disk a run copies its image for ten seconds and more before its VM starts.
wait_for() { for _ in $(seq 600); do "$@" > /dev/null && return 0; sleep 0.1; done; return 1; }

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
[ -z "$(left $H)" ] && ok "jail and cgroup cleaned up" || bad "left behind: $(left $H)"

# 4. What keeps runs apart. A small job that sleeps for the given time.
S=33333333-4444-5555-6666-777777777777
J2=$JOBS/$S
[ -d "$J2" ] && [ ! -L "$J2" ] && rm -r --one-file-system -- "$J2"
as_svc mkdir -m 0700 "$J2"
give "$KERNEL" "$J2/vmlinux"; give "$ROOTFS" "$J2/rootfs.squashfs"
as_svc truncate -s 64M "$J2/in.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/in" "$J2/in.img"
as_svc truncate -s 16M "$J2/out.img"
sleeper() {
    printf 'sleep %s' "$1" | as_svc tee "$W/ctl/cmd" > /dev/null
    as_svc rm -f "$J2/ctl.img" "$J2/cancel"
    as_svc truncate -s 16M "$J2/ctl.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/ctl" "$J2/ctl.img"
}
both() { [ "$(vms $S | wc -l)" = 2 ]; }

sleeper 20 # longer than the two starts lie apart
jail run $S 60 1 256 > "$TMP/a" & jail run $S 60 1 256 > "$TMP/b" &
if wait_for both; then
    sleep 1 # past the change of user
    uids=$(for p in $(vms $S); do uid_of "$p"; done | sort -u)
    [ "$(wc -l <<< "$uids")" = 2 ] && [ "$(sort -n <<< "$uids" | head -1)" -ge "$UID_BASE" ] \
        && ok "two runs of one job id at once: two users" || bad "users of two runs of one job id: $uids"
    [ "$(cat "$CGROUPS"/*$S/cgroup.procs | wc -l)" = 2 ] && [ "$(ls -d "$CHROOT_BASE"/firecracker/*$S | wc -l)" = 2 ] \
        && ok "and two jails and cgroups" || bad "jails or cgroups are shared"
    [ "$(cat "$CGROUPS/memory.max")" != max ] && ok "all VMs together have a memory limit" || bad "no memory limit for all VMs together"
    [ "$(cat "$CGROUPS"/*$S/memory.swap.max | sort -u)" = 0 ] && ok "a VM does not swap" || bad "a VM may swap"
    [ "$(stat -c '%u %a' "$CHROOT_BASE"/firecracker/*$S/root/{vmlinux,rootfs.squashfs,ctl.img,vm.json} | sort -u)" = "0 444" ] \
        && ok "the read-only files belong to root" || bad "read-only files of the jail"
    for p in $(vms $S); do ls -l "/proc/$p/fd"; done | grep -q "$LOCKS" && bad "a VM holds a slot's lock" || ok "no VM holds a slot's lock"
else
    bad "two runs of one job id at once: $(vms $S | wc -l) of 2 VMs run"
fi
wait
[ "$(cat "$TMP/a" "$TMP/b")" = $'0\n0' ] && [ -z "$(left $S)" ] && ok "both end with 0 and leave nothing" || bad "two runs: $(cat "$TMP/a" "$TMP/b") $(left $S)"

sleeper 100
jail run $S 60 1 256 > /dev/null &
wait_for vms $S && sleep 1
pkill -KILL -f "^/bin/bash .*$HELPER run $S" || bad "no helper to kill"
wait
gone() { ! vms $S; }
wait_for gone && ok "a killed helper takes its VM with it" || { bad "the VM outlives its helper"; pkill -KILL -f "firecracker .*$S"; }
sleep 1
sleeper 1
[ "$(jail run $S 60 1 256)" = 0 ] && [ -z "$(left $S)" ] && ok "the next run sweeps what was left" || bad "after a killed helper: $(left $S)"

# A process with the user id of the first free slot.
free=""
for n in $(seq 0 99); do flock -n "$LOCKS/slot-$n.lock" true && { free=$((UID_BASE + n)); break; }; done
setpriv --reuid "$free" --regid "$free" --clear-groups sleep 30 & other=$!
sleeper 3
jail run $S 60 1 256 > "$TMP/a" &
run=$!
wait_for vms $S; sleep 1; got=$(uid_of "$(vms $S | head -1)")
wait $run
[ "$(cat "$TMP/a")" = 0 ] && [ "${got:-0}" -ge "$UID_BASE" ] && [ "$got" != "$free" ] && ok "a user id in use is passed over" || bad "user id $free is in use, the VM got '$got'"
kill $other; wait $other 2>/dev/null

touch "$TMP/there" # in a directory that only root can enter
for x in there missing; do
    sleeper 3; as_svc ln -s "$TMP/$x" "$J2/cancel"
    jail run $S 60 1 256 > "$TMP/rc.$x"
done
cmp -s "$TMP/rc.there" "$TMP/rc.missing" && ok "a link as stop file says nothing about its target" || bad "stop file: the answer depends on a link's target"
sleeper 100
jail run $S 60 1 256 > "$TMP/a" & run=$!
wait_for vms $S; as_svc touch "$J2/cancel"; wait $run
[ "$(cat "$TMP/a")" = 12 ] && [ -z "$(left $S)" ] && ok "the stop file ends the VM" || bad "stop file: $(cat "$TMP/a") $(left $S)"
sleeper 1; as_svc rm -f "$J2/vmlinux"; printf 'no kernel' | as_svc tee "$J2/vmlinux" > /dev/null
[ "$(jail run $S 60 1 256)" = 13 ] && [ -z "$(left $S)" ] && ok "a VM that cannot start is an error" || bad "a VM that cannot start"

# 5. The disk of a compiler pass (any squashfs serves, here the root image once more): the guest's init mounts it, the
# guest cannot write to it, and only the service user's own copy is taken.
as_svc rm -f "$J2/vmlinux"; give "$KERNEL" "$J2/vmlinux"
give "$ROOTFS" "$J2/pass.squashfs"
with_pass() { # with_pass <what the guest runs>
    printf '%s' "$1" | as_svc tee "$W/ctl/cmd" > /dev/null; as_svc touch "$W/ctl/pass"
    as_svc rm -f "$J2/ctl.img" "$J2/cancel" "$J2/in.img" "$J2/out.img"
    as_svc truncate -s 16M "$J2/ctl.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/ctl" "$J2/ctl.img"
    as_svc truncate -s 64M "$J2/in.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/in" "$J2/in.img"
    as_svc truncate -s 16M "$J2/out.img"
}
said() { # what the guest wrote into said.txt
    as_svc rm -rf "$W/out" "$W/meta"; as_svc mkdir "$W/out" "$W/meta"
    as_svc python3 -I "$W/extract-output.py" "$J2/out.img" "$W/out" "$W/meta" > /dev/null; as_svc cat "$W/out/said.txt" 2>/dev/null
}
with_pass '{ [ -d /run/pass/usr ] && echo files; touch /run/pass/x || echo read-only; sh -c "echo x > /dev/vde" && sync; cat /sys/block/vde/ro; } > "$OUT/said.txt" 2>/dev/null'
rc=$(jail run $S 60 1 256 pass); out=$(said | tr '\n' ' ')
[ "$rc" = 0 ] && [ "$out" = "files read-only 1 " ] && ok "a pass is one more read-only disk" || bad "the disk of a pass: exit code $rc, the guest says '$out'"
rc=$(jail run $S 60 1 256); out=$(said)
[ "$rc" = 0 ] && [ -z "$out" ] && ok "without its disk nothing runs in the guest" || bad "a build without the disk of its pass: exit code $rc, the guest says '$out'"
as_svc ln "$J2/pass.squashfs" "$J2/second"
[ "$(jail run $S 60 1 256 pass)" = 13 ] && ok "a pass disk with a second name is refused" || bad "a hard link as pass disk"
as_svc rm -f "$J2/second" "$J2/pass.squashfs"
as_svc ln -s "$ROOTFS" "$J2/pass.squashfs"
[ "$(jail run $S 60 1 256 pass)" = 13 ] && ok "a link as pass disk is refused" || bad "a link as pass disk"
as_svc rm -f "$J2/pass.squashfs"; install -m 0644 "$ROOTFS" "$J2/pass.squashfs"
[ "$(jail run $S 60 1 256 pass)" = 13 ] && ok "a pass disk of another owner is refused" || bad "a pass disk of root"
rm -f -- "$J2/pass.squashfs"
for size in 0 1000 1025M; do
    as_svc truncate -s "$size" "$J2/pass.squashfs"
    [ "$(jail run $S 60 1 256 pass)" = 13 ] && ok "a pass disk of the size $size is refused" || bad "a pass disk of the size $size"
    as_svc rm -f "$J2/pass.squashfs"
done
# 6. Blocks: one more read-only disk each, whose usr/ the guest's init lays over its own. The root image once more would
# have every file twice, so that it must be refused, and nothing of the build runs.
as_svc rm -f "$W/ctl/pass"; give "$ROOTFS" "$J2/block1.squashfs"
with_block() { # with_block <what the guest runs>
    with_pass "$1"; as_svc rm -f "$W/ctl/pass"; echo "/dev/vde selftest" | as_svc tee "$W/ctl/blocks" > /dev/null
    as_svc rm -f "$J2/ctl.img"; as_svc truncate -s 16M "$J2/ctl.img"; as_svc mkfs.ext4 -q -F -O ^has_journal -d "$W/ctl" "$J2/ctl.img"
}
with_block 'echo RAN > "$OUT/said.txt"'
rc=$(jail run $S 60 1 256 blocks=1); out=$(said); log=$(as_svc cat "$W/meta/log" 2>/dev/null)
[ "$rc" = 0 ] && [ -z "$out" ] && [[ "$log" == *"which the image or another block has too"* ]] && ok "a block with files of the image stops the build" || bad "a block with files of the image: exit code $rc, the guest says '$out', $log"
as_svc ln "$J2/block1.squashfs" "$J2/second"
[ "$(jail run $S 60 1 256 blocks=1)" = 13 ] && ok "a block with a second name is refused" || bad "a hard link as block"
as_svc rm -f "$J2/second" "$J2/block1.squashfs" "$W/ctl/blocks"
[ -z "$(left $S)" ] && ok "none of them leaves anything" || bad "left behind: $(left $S)"
as_svc rm -f "$W/ctl/pass"
rm -r --one-file-system -- "$J2" "$TMP"

echo "job files kept for inspection: $J and $W"
echo "PASS=$pass FAIL=$fail"
[ "$fail" -eq 0 ]
