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
printf '%s\n' SERVICE_USER=$SVC JOBS_BASE=$JOBS CHROOT_BASE=$JAIL FC_DIR=$T/fc UID_BASE=$BASE UID_COUNT=20 MAX_RUNS=10 MAX_TOTAL_MEM_MIB=900 > $T/jail.conf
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
run() { SUDO_USER=$SVC timeout -s KILL 60 $T/koval-jail run "$J" "${1:-20}" 1 128 "${@:2}"; }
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

# 8b. The disk of a compiler pass: only when it is asked for, and only the server's own copy.
pass_job() { job "$1"; printf 'pass%508s' '' | as_svc tee "$D/pass.squashfs" > /dev/null; }
SEE='[ ! -e pass.squashfs ] || printf "%s " "$(head -c 4 pass.squashfs)" "$(stat -c "%u %a" pass.squashfs)"; chmod 0600 pass.squashfs 2>/dev/null
     echo x 2>/dev/null >> pass.squashfs && echo WRITES; python3 -I -c "import json; print([(d[\"path_on_host\"], d[\"is_read_only\"]) for d in json.load(open(\"vm.json\"))[\"drives\"]][4:])"'
pass_job "$SEE"; out=$(run 20 pass 2>&1); rc=$?
check "the disk of a pass is root's, read-only and the last" '[ $rc = 0 ] && [ "$out" = "pass 0 444 [('"'pass.squashfs'"', True)]" ]'; [ $rc = 0 ] || echo "$out"
check "nothing of it is left" '[ -z "$(left "$J")" ]'
pass_job 'ls pass.squashfs 2>/dev/null; grep -c pass vm.json'; out=$(run 2>/dev/null); rc=$?
check "without the word the file is not looked at" '[ "$out" = 0 ]'
job 'true'; run 20 pass > /dev/null 2>&1; rc=$?
check "the word without the file is refused" '[ $rc = 13 ]'
pass_job 'true'; for word in Pass pass.squashfs ../pass ""; do run 20 "$word" > /dev/null 2>&1; echo $?; done > $T/words; run 20 pass pass > /dev/null 2>&1; echo $? >> $T/words
check "any other word is refused" '[ "$(sort -u $T/words)" = 2 ]'
bad() { # bad <name> <message> <what makes the file, as root, in $D>
    job 'echo RAN'; (cd "$D" && eval "$3"); want=$2
    out=$(run 20 pass 2>&1); rc=$?
    check "a pass disk that is $1 is refused" '[ $rc = 13 ] && [[ "$out" == *"$want"* ]] && [[ "$out" != *RAN* ]]'
}
sector="printf 'pass%508s' ''"
bad "a link" "cannot copy" "$sector > $T/passfile; chmod 644 $T/passfile; as_svc ln -s $T/passfile pass.squashfs"
bad "a pipe" "not a regular file" 'as_svc mkfifo pass.squashfs'
bad "of another owner" "alone" "$sector > pass.squashfs; chmod 644 pass.squashfs"
bad "a second name of a file" "alone" "$sector | as_svc tee pass.squashfs > /dev/null; as_svc ln pass.squashfs other"
bad "empty" "size" 'as_svc touch pass.squashfs'
bad "not of whole sectors" "size" 'printf 1234567 | as_svc tee pass.squashfs > /dev/null'
bad "too large" "too large" 'as_svc truncate -s 1025M pass.squashfs'

# 8c. Blocks: as many more disks as the word says, after that of a pass, each under the same rules.
block_job() { # block_job <text of the VM> <number of blocks>
    job "$1"; for i in $(seq "$2"); do printf 'blk%s%508s' "$i" '' | as_svc tee "$D/block$i.squashfs" > /dev/null; done
}
DISKS='python3 -I -c "import json; print(*[(d[\"drive_id\"], d[\"path_on_host\"], d[\"is_read_only\"]) for d in json.load(open(\"vm.json\"))[\"drives\"]][4:])"'
block_job "head -c 4 block1.squashfs; head -c 4 block2.squashfs; stat -c ' %u %a' block2.squashfs; echo x 2>/dev/null >> block1.squashfs && echo WRITES; $DISKS" 2
printf 'pass%508s' '' | as_svc tee "$D/pass.squashfs" > /dev/null
out=$(run 20 pass blocks=2 2>&1); rc=$?
check "blocks are root's, read-only, in their order and after a pass" '[ $rc = 0 ] && [ "$out" = "blk1blk2 0 444
$(printf "('"'%s', '%s.squashfs'"', True) " pass pass block1 block1 block2 block2 | sed "s/ $//")" ]'; [ $rc = 0 ] || echo "$out"
block_job "$DISKS" 2; out=$(run 20 blocks=1 2>&1); rc=$?
check "only as many as were asked for" '[ $rc = 0 ] && [[ "$out" == *block1* ]] && [[ "$out" != *block2* ]] && [[ "$out" != *pass* ]]'
check "nothing of them is left" '[ -z "$(left "$J")" ]'
block_job 'true' 1; run 20 blocks=2 > /dev/null 2>&1; rc=$?
check "a block that is not there is refused" '[ $rc = 13 ]'
block_job 'true' 2; for word in blocks blocks= blocks=0 blocks=9 blocks=01 blocks=1x blocks=-1 "blocks=1 2" "blocks=a[0]" Blocks=1; do run 20 "$word" > /dev/null 2>&1; echo $?; done > $T/words
for two in "blocks=1 pass" "blocks=1 blocks=1" "pass blocks=1 pass"; do run 20 $two > /dev/null 2>&1; echo $?; done >> $T/words
check "any other word or order is refused" '[ "$(sort -u $T/words)" = 2 ]'
spoiled() { # spoiled <name> <message> <what makes the second of two blocks, as root, in $D>
    block_job 'echo RAN' 1; (cd "$D" && eval "$3"); want=$2
    out=$(run 20 blocks=2 2>&1); rc=$?
    check "a block that is $1 is refused" '[ $rc = 13 ] && [[ "$out" == *"block2.squashfs"*"$want"* ]] && [[ "$out" != *RAN* ]]'
}
spoiled "a link" "" "as_svc ln -s block1.squashfs block2.squashfs"
spoiled "a pipe" "not a regular file" 'as_svc mkfifo block2.squashfs'
spoiled "of another owner" "alone" "$sector > block2.squashfs; chmod 644 block2.squashfs"
spoiled "a second name of a file" "alone" "$sector | as_svc tee block2.squashfs > /dev/null; as_svc ln block2.squashfs other"
spoiled "empty" "size" 'as_svc touch block2.squashfs'
spoiled "not of whole sectors" "size" 'printf 1234567 | as_svc tee block2.squashfs > /dev/null'
spoiled "too large" "too large" 'as_svc truncate -s 1025M block2.squashfs'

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


# 10. The end of the VM's process: its number is free for others at once, and
# its exit code counts.
job 'sleep 1'
cat > $T/reuse.py <<'P'
import os, sys, time
helper, job_dir = int(sys.argv[1]), sys.argv[2]
def child():
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            name, rest = open("/proc/%s/stat" % p).read().split("(", 1)[1].rsplit(")", 1)
            if name == "unshare" and int(rest.split()[1]) == helper: return int(p)
        except OSError: pass
for _ in range(100):
    vm = child()
    if vm: break
    time.sleep(0.05)
else: sys.exit("no VM seen")
end = time.time() + 10
while os.path.exists("/proc/%d" % vm) and time.time() < end: time.sleep(0.005)
for _ in range(50): # take the number of the process that ended
    with open("/proc/sys/kernel/ns_last_pid", "w") as f: f.write(str(vm - 1))
    p = os.fork()
    if p == 0:
        time.sleep(4 if os.getpid() == vm else 0); os._exit(0)
    if p == vm: break
    os.waitpid(p, 0)
else: sys.exit("the number was not given again")
open(job_dir + "/cancel", "w").close()
print("alive" if os.waitstatus_to_exitcode(os.waitpid(p, 0)[1]) == 0 else "killed")
P
helper > /dev/null 2>&1 & h=$!
out=$(python3 -I $T/reuse.py $h "$D" 2>&1); wait $h; rc=$?
check "a process that gets the VM's old number is not touched ($out)" '[ "$out" = alive ] && [ $rc = 0 ]'
job 'echo "cause of the end" >&2; exit 7'; out=$(run 2>&1); rc=$?
check "a VM process that fails: code 13 and its message" '[ $rc = 13 ] && [[ "$out" == *"cause of the end"* ]]'
job 'head -c 9000000 /dev/zero | tr "\0" y >&2; exit 7'; out=$(run 2>&1); rc=$?
check "of a long message only a part" '[ $rc = 13 ] && [ ${#out} -lt 5000 ]'

# 11. Slow programs, made with a wrapper in the place of the real one.
slow() { # slow <program> <pattern of the first argument> <seconds>
    cp "/usr/bin/$1" "$T/$1.real"
    printf '#!/bin/bash\ncase "$1" in %s) echo $$ > %s; sleep %s ;; esac\nexec %s "$@"\n' "$2" "$T/slow.pid" "$3" "$T/$1.real" > "$T/$1.slow"
    chmod 0755 "$T/$1.slow"; rm -f $T/slow.pid; mount --bind "$T/$1.slow" "/usr/bin/$1"
}
job 'touch /run/t/started; sleep 5'; mkdir -p $T; rm -f $T/started; chmod 1777 $T
slow setpriv --pdeathsig 1
helper > /dev/null 2>&1 & h=$!
wait_for '[ -s $T/slow.pid ]'; kill -KILL $h; wait $h 2>/dev/null
sleep 2.5; umount /usr/bin/setpriv; chmod 755 $T
check "a helper killed while it starts the VM: no VM" '[ -s $T/slow.pid ] && [ ! -e $T/started ]'
wait_for '! pgrep -x unshare > /dev/null'
job 'sleep 30.307'; slow find -P 25; t0=$SECONDS; run 2 > /dev/null 2>&1; rc=$?; umount /usr/bin/find
check "a slow look for the stop file does not hold up the timeout" '[ $rc = 11 ] && [ $((SECONDS - t0)) -lt 15 ]'

# 12. A terminal's stop key does not stop the clock, its quit key cleans up.
job 'sleep 30.308'
SUDO_USER=$SVC $T/koval-jail run "$J" 3 1 128 > /dev/null 2>&1 & h=$!
sleep 1; kill -TSTP $h; sleep 4.5
check "a stop signal does not hold up the timeout" '! kill -0 $h 2>/dev/null'
kill -CONT $h 2>/dev/null; wait $h
# (a shell's background process ignores SIGQUIT unless told otherwise)
job 'sleep 30.309'; SUDO_USER=$SVC env --default-signal=QUIT $T/koval-jail run "$J" 20 1 128 > /dev/null 2>&1 & h=$!
wait_for 'pgrep -f "^sleep 30.309" > /dev/null'; kill -QUIT $h; wait $h; rc=$?
check "SIGQUIT: code 143, nothing left" '[ $rc = 143 ] && [ -z "$(left "$J")" ]'

# 13. Names that are not a slot of this installation.
mkdir -p $JAIL/firecracker/{s08-x,s50-x,s7-late}/root
job 'true'; run > /dev/null 2>&1; rc=$?
check "names that are no slot are left alone and disturb nobody" '[ $rc = 0 ] && [ -d $JAIL/firecracker/s08-x/root ] && [ -d $JAIL/firecracker/s50-x/root ]'
check "and do not end the sweep" '[ ! -e $JAIL/firecracker/s7-late ]'
rm -rf $JAIL/firecracker/s7-late; mkdir -p $JAIL/firecracker/s50-x; run > /dev/null 2>&1
check "a slot beyond UID_COUNT is not this helper's" '[ -d $JAIL/firecracker/s50-x ]'
rm -r $JAIL/firecracker/s08-x $JAIL/firecracker/s50-x

# 14. A user id in use as the effective one only; many slots that stay in use.
python3 -I -c "import os, time; os.seteuid($BASE); time.sleep(6)" & s=$!; sleep 0.3
job 'id -u'; out=$(run 2>/dev/null)
check "an effective user id in use is passed over" '[ "$out" = $((BASE + 1)) ]'
kill $s; wait $s 2>/dev/null
pids=()
for i in 11 12 13; do # outside the cgroup, so nothing stops them
    mkdir -p $CG/koval/s$i-stuck
    setpriv --reuid $((BASE + i)) --regid $((BASE + i)) --clear-groups sleep 60 & pids+=($!)
done
sleep 0.2; job 'true'; t0=$SECONDS; run > /dev/null 2>&1; rc=$?
check "slots that stay in use cost one wait, not one each" '[ $rc = 0 ] && [ $((SECONDS - t0)) -lt 16 ]'
kill "${pids[@]}"; wait "${pids[@]}" 2>/dev/null; rmdir $CG/koval/s1[123]-stuck 2>/dev/null

# 15. Limits over all runs, and for each file.
check "all VMs together have a memory limit" '[ "$(cat $CG/koval/memory.max)" = $((900 << 20)) ]'
sed '/^MAX_TOTAL_MEM_MIB/d; /^MAX_RUNS/d' -i.bak $T/jail.conf; job 'true'; run 2>/dev/null
ram=$(awk '/^MemTotal:/ { print $2 * 1024 }' /proc/meminfo); max=$(cat $CG/koval/memory.max)
check "without a setting it is a part of the machine's memory" '[ "$max" != max ] && [ "$max" -gt $((ram / 2)) ] && [ "$max" -lt $((ram * 9 / 10)) ]'
{ cat $T/jail.conf; echo MAX_RUNS=1; echo MAX_TOTAL_MEM_MIB=200; } > $T/conf.one; cp $T/conf.one $T/jail.conf
job 'sleep 2; echo ran'; run > $T/a 2>/dev/null & a=$!; wait_for 'pgrep -f "^sleep 2" > /dev/null'
out=$(run 2>&1); rb=$?; wait $a; ra=$?
check "MAX_RUNS=1: one run works, a second at the same time is refused" '[ $ra = 0 ] && grep -q ran $T/a && [ $rb = 13 ] && [[ "$out" == *MAX_RUNS* ]]'
echo MAX_RUNS=none >> $T/jail.conf; out=$(run 2>&1); rc=$?
check "a setting that is no number is refused" '[ $rc = 13 ] && [[ "$out" == *MAX_RUNS* ]]'
sed '/^UID_COUNT/d' $T/jail.conf.bak | sed '/^MAX_/d' > $T/jail.conf; echo UID_COUNT=2 >> $T/jail.conf
run > /dev/null 2>&1; rc=$?
check "few user ids and no MAX_RUNS: it still works" '[ $rc = 0 ]'
{ sed '/^MAX_TOTAL/d' $T/jail.conf.bak; echo MAX_TOTAL_MEM_MIB=200; } > $T/jail.conf # the VM alone may use 384
job 'exec python3 -I -c "b = bytearray(300 << 20); print(len(b))"'; out=$(run 2>&1); rc=$?
check "the common memory limit holds: code 13, and the message says killed" '[ $rc = 13 ] && [[ "$out" == *"code 137"* ]]'
mv $T/jail.conf.bak $T/jail.conf
for f in vmlinux:300M ctl.img:100M rootfs.squashfs:5G out.img:3G; do
    job 'true'; as_svc truncate -s ${f#*:} "$D/${f%:*}"; run > /dev/null 2>&1; rc=$?
    check "a ${f%:*} of ${f#*:} is refused" '[ $rc = 13 ]'
done

# 16. The copy: an error of the disk is an error, not a hole; it always ends.
sed -n "/^read -r -d '' COPY/,/^PY$/p" "$2" | sed '1d;$d' | sed '/^name = job$/,$d' > $T/copy.py
cat > $T/copytest.py <<'P'
import errno, os, sys
code = open(sys.argv[1]).read(); real = os.lseek
os.chdir(sys.argv[2]); open("src", "wb").write(b"d" * 1000000)
def run(fake):
    sys.argv = ["x", "daemon", "a", "b", "c", "1", str(1 << 34), "in", "src"]
    env = {"__name__": "copy"}; exec(code, env); env["name"] = "src"
    s = os.open("src", os.O_RDONLY); d = os.open("dst", os.O_RDWR | os.O_CREAT | os.O_TRUNC)
    os.lseek = fake
    try: env["copy"](s, d)
    except OSError as e: return errno.errorcode[e.errno]
    finally: os.lseek = real
    return "same" if open("dst", "rb").read() == open("src", "rb").read() else "different"
def error(n):
    def f(*a): raise OSError(n, "test")
    return f
print(run(real), run(error(errno.EIO)), run(error(errno.EINVAL)), run(lambda fd, pos, how: pos))
P
out=$(timeout 10 python3 -I $T/copytest.py $T/copy.py $T 2>&1 | tail -1)
check "disk errors, no hole support, a hole that moves ($out)" '[ "$out" = "same EIO same same" ]'

echo "PASS=$pass FAIL=$fail"
[ "$fail" -eq 0 ]
