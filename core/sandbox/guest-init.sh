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
# $1: where to begin; how far it came stands in a file.
mirror() {
    local pos=$1 size stop=0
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
            echo "$pos" > /tmp/koval-mirror-pos
        fi
        [ "$stop" = 1 ] && break
        sleep 0.25
    done
}
MIRROR=
if [ -c /dev/ttyS0 ] && stty -F /dev/ttyS0 raw -echo 2>/dev/null; then
    mirror 0 > /dev/ttyS0 2>/dev/null &
    MIRROR=$!
fi

cd "$W"
# Blocks: tools that the image does not have, each on a read-only disk of its own.
# /run/ctl/blocks names them, `device name` in each line; their usr/ is laid over
# /usr, without a layer to write to. What is in two places stops the build: which
# of the two a tool would get must not depend on an order.
give_blocks() {
    local dev name at dir path others=(/usr) lower=
    while read -r dev name; do
        at=/run/blocks/$name
        mkdir -p "$at" && mount -t squashfs -o ro,nosuid,nodev "$dev" "$at" || return 1
        [ -d "$at/usr" ] && [ ! -L "$at/usr" ] || { echo "koval: the block $name has no folder usr"; return 1; }
        # A file, not a pipe: an image without find would look like a block without files.
        (cd "$at/usr" && find . -mindepth 1 -printf '%P\n') > /tmp/koval-block && [ -s /tmp/koval-block ] || return 1
        while IFS= read -r path; do
            for dir in "${others[@]}"; do
                [ -e "$dir/$path" ] || [ -L "$dir/$path" ] || continue
                # A folder may be in several, when none of them is a link.
                [ -d "$dir/$path" ] && [ ! -L "$dir/$path" ] && [ -d "$at/usr/$path" ] && [ ! -L "$at/usr/$path" ] && continue
                echo "koval: the block $name has the file /usr/$path, which the image or another block has too"
                return 1
            done
        done < /tmp/koval-block
        others+=("$at/usr"); lower=$at/usr:$lower
    done < /run/ctl/blocks
    rm -f /tmp/koval-block
    mount -t overlay -o "ro,lowerdir=$lower/usr" overlay /usr
}
# The files of a compiler pass, on a disk of their own. The compiler starts
# programs from there, so it is not noexec. $1 is the folder for the LLVM of
# this image; its files take the place of those of the image, or of the empty
# folders that an image without them has. (No name: the disk is only mounted.)
give_pass() {
    local from=/run/pass/$1 to=/usr/lib/koval
    mkdir -p /run/pass && mount -t squashfs -o ro,nosuid,nodev /dev/vde /run/pass || return 1
    [ -n "$1" ] || return 0
    mount --bind "$from/swarog" $to/swarog || return 1
    # The compilers of 32-bit builds, where the image makes such builds: both or
    # none, or those of the image would load the pass of the plugin.
    [ ! -d $to/i686 ] || mount --bind "$from/i686" $to/i686/swarog
}
# A build that should have blocks or a pass never runs without them.
if [ -e /run/ctl/blocks ] && ! give_blocks > "$L" 2>&1; then
    echo "koval: the blocks of this build cannot be used" >> "$L"
    code=96
elif [ -e /run/ctl/pass ] && ! give_pass "$(cat /run/ctl/pass)" > "$L" 2>&1; then
    echo "koval: the disk of the compiler pass cannot be used" >> "$L"
    code=96
else
    bash -c "$(cat /run/ctl/cmd)" > "$L" 2>&1 < /dev/null
    code=$?
fi
# All that the build left running ends before anything is packed: only a disk
# that nobody writes to is a result. Kernel threads and what is over have no exe.
kill -KILL -- -1
for _ in {1..40}; do
    left=
    for p in /proc/[0-9]*; do [ "$p" = /proc/1 ] || [ ! -e "$p/exe" ] || left=1; done
    [ -n "$left" ] || break
    sleep 0.05
done
# The last of the live log (at most 8 KiB), from where the mirror was.
if [ -n "$MIRROR" ]; then
    pos=
    [ ! -f /tmp/koval-mirror-pos ] || read -r pos < /tmp/koval-mirror-pos
    [[ $pos =~ ^[1-9][0-9]{0,15}$ ]] || pos=0
    touch /tmp/koval-mirror-stop
    mirror "$pos" > /dev/ttyS0 2>/dev/null &
    MIRROR=$!
    for _ in 1 2 3 4 5 6 7 8; do kill -0 "$MIRROR" 2>/dev/null || break; sleep 0.25; done
    kill -KILL "$MIRROR" 2>/dev/null
fi
rm -rf "$M/exit_code" "$M/log"
echo "$code" > $M/exit_code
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
