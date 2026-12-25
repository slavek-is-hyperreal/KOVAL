#!/bin/bash
# Runs the real koval-jail without root and without a VM: a user namespace
# gives it a root and several users, systemd a cgroup of its own, and a small
# script stands in for the jailer. The "virtual machine" is a shell that runs
# the text of ctl.img as the job's user, inside the job's jail directory.
#   core/sandbox/test-jail.sh [helper]
# Needs a range in /etc/subuid and a systemd user session; without them it
# says NOT RUN and fails. What it cannot show (the real jailer, sudo, a real
# VM) is in selftest.sh.
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

if [ "${1:-}" != inside ]; then
    HELPER=$(realpath -e "${1:-$HERE/koval-jail}") || exit 1
    # The cgroup's own processes move into a leaf, or it could not pass its controllers on.
    systemd-run --user --scope -p Delegate=yes -q bash -c '
        own=/sys/fs/cgroup$(grep ^0:: /proc/self/cgroup | cut -d: -f3); all="+cpu +memory +pids"
        mkdir "$own/self" "$own/koval" && echo $$ > "$own/self/cgroup.procs" \
            && echo "$all" > "$own/cgroup.subtree_control" && echo "$all" > "$own/koval/cgroup.subtree_control" || exit 77
        exec unshare --map-auto --map-root-user --mount --pid --fork --kill-child --mount-proc \
            bash "$1" inside "$2" "$own"' scope "$HERE/test-jail.sh" "$HELPER"
    rc=$?
    [ "$rc" = 0 ] || [ "$rc" = 1 ] || echo "NOT RUN: no user namespace or no cgroup of its own (code $rc)" >&2
    exit "$rc"
fi

# --- inside the namespaces ---
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
CG=/sys/fs/cgroup
mount --rbind "$3" $CG && mount -t tmpfs tmpfs /run || exit 77
T=/run/t; JOBS=$T/jobs; JAIL=$T/jail; SVC=daemon; BASE=10000
umask 022
mkdir -p $T/fc $JAIL; install -d -o $SVC -g $SVC -m 0750 $JOBS
printf '%s\n' SERVICE_USER=$SVC JOBS_BASE=$JOBS CHROOT_BASE=$JAIL FC_DIR=$T/fc UID_BASE=$BASE UID_COUNT=20 > $T/jail.conf
sed "s#^readonly CONF=.*#readonly CONF=$T/jail.conf#" "$2" > $T/koval-jail; chmod 0755 $T/koval-jail
grep -q "^readonly CONF=$T/jail.conf" $T/koval-jail || exit 77
install -m 0755 /bin/true $T/fc/firecracker
cat > $T/fc/jailer <<'J'
#!/bin/bash
# The jailer's part that matters here: cgroup, owner of the jail, change of user.
set -eu
set_=()
while [ "$1" != -- ]; do
    case "$1" in
        --id) id=$2 ;; --uid) uid=$2 ;; --chroot-base-dir) base=$2 ;; --cgroup) set_+=("$2") ;;
    esac
    shift 2
done
cg=/sys/fs/cgroup/koval/$id
mkdir -p "$cg" "$base/firecracker/$id/root"
for s in "${set_[@]}"; do echo "${s#*=}" > "$cg/${s%%=*}"; done
echo $$ > "$cg/cgroup.procs"
cd "$base/firecracker/$id/root"
chown "$uid:$uid" .
vm=$(cat ctl.img)
for fd in /proc/self/fd/*; do n=${fd##*/}; [ "$n" -le 2 ] || eval "exec $n>&-" 2>/dev/null || true; done
exec env -i PATH=/usr/bin:/bin setpriv --reuid "$uid" --regid "$uid" --clear-groups bash -c "$vm"
J
chmod 0755 $T/fc/jailer

pass=0; fail=0
check() { if eval "$2"; then echo "PASS: $1"; pass=$((pass + 1)); else echo "FAIL: $1"; fail=$((fail + 1)); fi; }
as_svc() { setpriv --reuid $SVC --regid $SVC --init-groups "$@"; }
n=0
job() { # job <text of the VM>: makes a job directory; its id is in J, its path in D
    n=$((n + 1)); J=$(printf '%08x-0000-4000-8000-000000000000' $((0xabc00000 + n))); D=$JOBS/$J
    as_svc mkdir -m 0700 "$D"
    printf 'kernel' | as_svc tee "$D/vmlinux" > /dev/null
    printf 'image' | as_svc tee "$D/rootfs.squashfs" > /dev/null
    printf '%s' "$1" | as_svc tee "$D/ctl.img" > /dev/null
    as_svc truncate -s 1M "$D/in.img"; as_svc truncate -s 256M "$D/out.img"
}
run() { SUDO_USER=$SVC timeout -s KILL 60 $T/koval-jail run "$J" "${1:-20}" 1 128; }
helper() { SUDO_USER=$SVC exec $T/koval-jail run "$J" 20 1 128; } # for kill: the process itself
wait_for() { for _ in $(seq 100); do eval "$1" && return 0; sleep 0.1; done; return 1; }
# Only names with a job's id count: nothing else is made here.
left() { find $JAIL $CG/koval -mindepth 1 -maxdepth 2 -name "*$1*" 2>/dev/null; }

# 1. One job: its output comes back sparse, its fixed inputs are not its own.
job 'printf result > out.img.new; dd if=out.img.new of=out.img conv=notrunc 2>/dev/null
     for f in vmlinux rootfs.squashfs ctl.img vm.json; do chmod 0600 $f 2>/dev/null; echo x 2>/dev/null >> $f && echo "WRITES $f"; done
     sleep 2'
( wait_for '[ -n "$(cat $CG/koval/*"$J"/cgroup.procs 2>/dev/null)" ]'; cat $CG/koval/*"$J"/memory.swap.max > $T/swap ) 2>/dev/null &
out=$(run 2>$T/err); rc=$?; wait
check "a job ends with 0" "[ $rc = 0 ]"; [ $rc = 0 ] || cat $T/err
check "its output comes back" '[ "$(head -c 6 "$D/out.img")" = result ] && [ "$(stat -c "%s %u" "$D/out.img")" = "268435456 1" ]'
check "the output disk stays sparse" '[ "$(du -k "$D/out.img" | cut -f1)" -lt 2048 ]'
check "the VM's user cannot change the read-only files" '[[ "$out" != *WRITES* ]]'
check "the VM does not swap" '[ "$(cat $T/swap)" = 0 ]'
check "nothing is left" '[ -z "$(left "$J")" ]'

# 2. The same job id twice at once: two jails, two users.
job 'echo "$(id -u) $(stat -c %i .)"; sleep 2'
run > $T/a 2>&1 & a=$!; run > $T/b 2>&1 & b=$!
wait $a; ra=$?; wait $b; rb=$?
check "two runs of one id at once have a user and a jail each" \
    '[ $ra$rb = 00 ] && [ "$(cut -d" " -f1 $T/a)" != "$(cut -d" " -f1 $T/b)" ] && [ "$(cut -d" " -f2 $T/a)" != "$(cut -d" " -f2 $T/b)" ]'
run > $T/a 2>&1; ra=$?
check "and one after another" '[ $ra = 0 ] && [ -z "$(left "$J")" ]'

# 3. The helper is killed: its VM ends too, the next run meets nothing.
job 'sleep 30.303'; K=$J
helper > /dev/null 2>&1 & h=$!
wait_for 'pgrep -f "^sleep 30.303" > /dev/null'; kill -KILL $h; wait $h 2>/dev/null
check "a killed helper takes its VM with it" 'wait_for "! pgrep -f \"^sleep 30.303\" > /dev/null"'
pkill -KILL -f '^sleep 30.303' # the test's own process, if the line above failed
job 'id -u'
# The helper's last "sleep 0.5" still holds the lock for a moment.
[ ! -e /run/koval-jail/slot-0.lock ] || flock -w 5 /run/koval-jail/slot-0.lock true
out=$(run 2>/dev/null); rc=$?
check "the next run sweeps what was left" '[ $rc$out = 0$BASE ] && [ -z "$(left "$K")" ]'

# 4. A signal runs the cleanup.
job 'sleep 30.304'
helper > /dev/null 2>&1 & h=$!
wait_for 'pgrep -f "^sleep 30.304" > /dev/null'; kill -TERM $h; sleep 0.6; kill -TERM $h 2>/dev/null; wait $h; rc=$?
check "SIGTERM, also twice: code 143, nothing left" '[ $rc = 143 ] && [ -z "$(left "$J")" ] && ! pgrep -f "^sleep 30.304" > /dev/null'

# 5. A user id with a living process is not given to a job.
setpriv --reuid $BASE --regid $BASE --clear-groups sleep 20 & s=$!; sleep 0.2
job 'id -u'
out=$(run 2>/dev/null); kill $s; wait $s 2>/dev/null
check "a user id in use is passed over" '[ "$out" = $((BASE + 1)) ]'

# 6. Leftovers of a slot far away, with a process, are swept by any run.
O=s7-abcdef00-0000-4000-8000-00000000dead
mkdir -p $JAIL/firecracker/$O/root $CG/koval/$O; ln -s $T/keep $JAIL/firecracker/$O/root/link; mkdir -p $T/keep/me
setpriv --reuid $((BASE + 7)) --regid $((BASE + 7)) --clear-groups sleep 30 & s=$!
echo $s > $CG/koval/$O/cgroup.procs
job 'true'; run > /dev/null 2>&1
check "leftovers of another slot are swept, links not followed" '[ -z "$(left $O)" ] && ! kill -0 $s 2>/dev/null && [ -d $T/keep/me ]'
kill -KILL $s 2>/dev/null; wait $s 2>/dev/null
# A slot whose lock is held is somebody's: hands off.
O=s9-abcdef00-0000-4000-8000-00000000beef
mkdir -p $JAIL/firecracker/$O/root /run/koval-jail
job 'true'; flock /run/koval-jail/slot-9.lock bash -c "$(declare -f run); SVC=$SVC T=$T J=$J; run" > /dev/null 2>&1; rc=$?
check "a slot in use is left alone" '[ $rc = 0 ] && [ -d $JAIL/firecracker/$O/root ]'
rm -r "${JAIL:?}/firecracker/$O"

# 7. Stop file and timeout.
job 'sleep 30.305'
( sleep 1; as_svc touch "$D/cancel" ) & t0=$SECONDS; run > /dev/null 2>&1; rc=$?
check "the file cancel stops the VM: code 12" '[ $rc = 12 ] && [ $((SECONDS - t0)) -lt 8 ] && [ -z "$(left "$J")" ]'
job 'printf partial | dd of=out.img conv=notrunc 2>/dev/null; sleep 30.306'; run 1 > /dev/null 2>&1; rc=$?
check "timeout: code 11, the disk still comes back" '[ $rc = 11 ] && [ "$(head -c 7 "$D/out.img")" = partial ]'
# The answer does not depend on what a link points to.
mkdir -m 0700 $T/secret; touch $T/secret/there
for x in there missing; do job 'sleep 1.5'; as_svc ln -s $T/secret/$x "$D/cancel"; run > /dev/null 2>&1; echo $? > $T/rc.$x; done
check "a link as stop file says nothing about its target" 'cmp -s $T/rc.there $T/rc.missing'

# 8. Links and special files of the service user in the job directory.
echo secret > $T/secret/file
job 'cat in.img'; as_svc ln -sf $T/secret/file "$D/in.img"; out=$(run 2>&1); rc=$?
check "a link as input is refused" '[ $rc = 13 ] && [[ "$out" != *secret* ]]'
job 'true'; as_svc rm "$D/in.img"; as_svc mkfifo "$D/in.img"; t0=$SECONDS; run > /dev/null 2>&1; rc=$?
check "a pipe as input is refused at once" '[ $rc = 13 ] && [ $((SECONDS - t0)) -lt 5 ]'
job 'true'; as_svc mv "$D" "$D.real"; as_svc ln -s "$D.real" "$D"; run > /dev/null 2>&1; rc=$?
check "a link as job directory is refused" '[ $rc = 13 ]'
job 'sleep 1'; echo keep > $T/secret/target; chmod 0666 $T/secret/target
( sleep 0.7; as_svc ln -sf $T/secret/target "$D/out.img" ) & run > /dev/null 2>&1; rc=$?
check "a link in place of the output is not followed" '[ $rc = 13 ] && [ "$(cat $T/secret/target)" = keep ]'
job 'rm out.img; ln -s /run/t/secret/file out.img'; run > /dev/null 2>&1; rc=$?
check "nor one that the VM's user left" '[ $rc = 13 ] && ! grep -q secret "$D/out.img"'
job 'true'; as_svc truncate -s 17G "$D/in.img"; run > /dev/null 2>&1; rc=$?
check "a too large input is refused" '[ $rc = 13 ]'

# 9. While the helper copies, the service user looks for a file of the jail
# that it can open for writing, and for a descriptor of the slot locks.
job 'sleep 1'; head -c 300M /dev/zero | tr '\0' x | as_svc tee "$D/in.img" > /dev/null
cat > $T/look.py <<'P'
import glob, os, sys, time
base, svc, job, end, seen = sys.argv[1], int(sys.argv[2]), sys.argv[3], time.time() + 6, set()
me = os.fork()  # one looks as the service user, one as root through /proc
if me == 0: os.setgroups([]); os.setgid(svc); os.setuid(svc)
while time.time() < end:
    if me == 0:
        for d in [base + "/staging/" + job] + [base + "/firecracker/" + p + job + "/root" for p in ("", "s0-", "s1-")]:
            for f in ("in.img", "ctl.img", "vmlinux"):
                try: os.close(os.open(d + "/" + f, os.O_RDWR)); seen.add("writable " + f)
                except OSError: pass
    else:
        for p in glob.glob("/proc/[0-9]*"):
            try:
                if open(p + "/status").read().split("Uid:\t")[1].split()[0] != str(svc): continue
                for f in os.listdir(p + "/fd"):
                    if "koval-jail/slot" in os.readlink(p + "/fd/" + f): seen.add("lock")
            except (OSError, IndexError): pass
for s in sorted(seen): print(s, flush=True)
if me: os.wait()
P
python3 -I $T/look.py $JAIL "$(id -u $SVC)" "$J" > $T/seen & l=$!
sleep 0.5; run > /dev/null 2>&1; rc=$?; wait $l
check "the service user never holds a jail file or a lock" '[ $rc = 0 ] && [ ! -s $T/seen ]'; cat $T/seen

echo "PASS=$pass FAIL=$fail"
[ "$fail" -eq 0 ]
