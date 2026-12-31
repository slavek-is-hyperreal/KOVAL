#!/bin/bash
# PID 1 in the guest (via init=/bin/sh -c ...). Control disk is ro on /run/ctl.
export PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/run/in
M=/run/meta; mkdir -p /run/in /run/meta
mount -t tmpfs tmpfs /tmp; mount -t tmpfs -o size=64m tmpfs /run/meta
mount -t sysfs sysfs /sys 2>/dev/null
# devtmpfs has no /dev/fd: without it `<(command)` fails in bash scripts, ours
# and a project's.
[ -e /dev/fd ] || ln -s /proc/self/fd /dev/fd
W=/run/in
mount -t ext4 -o rw,nosuid,nodev /dev/vdc "$W" || { echo 97 > $M/exit_code; echo "mount input failed" > $M/log; }
# The build writes its log on the input disk: a long one must not fill the
# 64 MiB of /run/meta and fail the build.
L="$W/.koval-log"
export OUT="$W/koval-out"; mkdir -p "$OUT"

# Live log: a copy of the log goes to the serial port, which the host reads
# while the VM runs. The build writes only to $L (the log returned on the
# output disk); this loop copies new bytes every 0.25 s, at most
# 8 KiB each time (32 KiB/s). The port carries about 78 KiB/s and each byte
# costs the guest a VM exit: at full speed it slowed CPU work 2.4 times with
# one vCPU (none measurable with two). When the copy falls behind, it skips
# ahead and says so. The build never waits for it.
mirror() {
    local pos=0 size stop=0
    while :; do
        [ -e /tmp/koval-mirror-stop ] && stop=1
        size=$(stat -c %s "$L" 2>/dev/null || echo 0)
        [ "$size" -lt "$pos" ] && pos=0
        if [ "$((size - pos))" -gt 8192 ]; then
            printf '\n[koval: %d bytes not shown in the live view; the full log follows when the job ends]\n' "$((size - 8192 - pos))"
            pos=$((size - 8192))
        fi
        if [ "$size" -gt "$pos" ]; then
            tail -c +"$((pos + 1))" "$L" | head -c "$((size - pos))"
            pos=$size
        fi
        [ "$stop" = 1 ] && break
        sleep 0.25
    done
}
MIRROR=
if [ -c /dev/ttyS0 ] && stty -F /dev/ttyS0 raw -echo 2>/dev/null; then
    mirror > /dev/ttyS0 2>/dev/null &
    MIRROR=$!
fi

cd "$W"
# The files of a compiler pass, on a disk of their own. The compiler starts
# programs from there, so it is not noexec. A build that should have a pass
# never runs without it.
if [ -e /run/ctl/pass ] && ! { mkdir -p /run/pass && mount -t squashfs -o ro,nosuid,nodev /dev/vde /run/pass; } > "$L" 2>&1; then
    echo "koval: the disk of the compiler pass cannot be used" >> "$L"
    echo 96 > $M/exit_code
else
    bash -c "$(cat /run/ctl/cmd)" > "$L" 2>&1 < /dev/null
    echo $? > $M/exit_code
fi
# A last copy (at most 8 KiB), then the mirror stops.
if [ -n "$MIRROR" ]; then
    touch /tmp/koval-mirror-stop
    for _ in 1 2 3 4 5 6 7 8; do kill -0 "$MIRROR" 2>/dev/null || break; sleep 0.25; done
    kill "$MIRROR" 2>/dev/null
fi
cd /
# What goes back: the whole log, or of a long one the beginning and the end
# (the same limits as in the host's extractor).
size=$(stat -c %s "$L" 2>/dev/null || echo 0)
if [ "$size" -le 4190208 ]; then
    cat "$L" > $M/log 2>/dev/null
else
    { head -c 1048576 "$L"
      printf '\n[koval: %d bytes cut from the middle of this log; it was %d bytes long]\n' "$((size - 4190208 + 256))" "$size"
      tail -c 3141376 "$L"; } > $M/log
fi
tar --format=posix --numeric-owner -cf /dev/vdd -C "$W" koval-out -C $M exit_code log 2>>$M/log
sync
# Minimal images (Debian minbase) have no reboot binary; fall back to sysrq.
reboot -f 2>/dev/null || { echo 1 > /proc/sys/kernel/sysrq; echo b > /proc/sysrq-trigger; }
sleep 60
