#!/bin/bash
# PID 1 in the guest (via init=/bin/sh -c ...). Control disk is ro on /run/ctl.
export PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/run/in
M=/run/meta; mkdir -p /run/in /run/meta
mount -t tmpfs tmpfs /tmp; mount -t tmpfs -o size=64m tmpfs /run/meta
mount -t sysfs sysfs /sys 2>/dev/null
W=/run/in
mount -t ext4 -o rw,nosuid,nodev /dev/vdc "$W" || { echo 97 > $M/exit_code; echo "mount input failed" > $M/log; }
export OUT="$W/koval-out"; mkdir -p "$OUT"
cd "$W"
bash -c "$(cat /run/ctl/cmd)" > $M/log 2>&1 < /dev/null
echo $? > $M/exit_code
cd /
tar --format=posix --numeric-owner -cf /dev/vdd -C "$W" koval-out -C $M exit_code log 2>>$M/log
sync
# Minimal images (Debian minbase) have no reboot binary; fall back to sysrq.
reboot -f 2>/dev/null || { echo 1 > /proc/sys/kernel/sysrq; echo b > /proc/sysrq-trigger; }
sleep 60
