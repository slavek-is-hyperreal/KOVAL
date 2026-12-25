#!/bin/bash
# One-time host setup for KOVAL Firecracker build sandboxes. Run as root:
#   sudo ./setup-host.sh <path-to-firecracker-release-v1.19.0-x86_64-dir> [service-user]
#
# What it does (and nothing else):
#   1. verifies the pinned SHA-256 of firecracker and jailer v1.19.0 and
#      installs them root-owned to /usr/local/lib/koval/firecracker/;
#   2. creates the service user (default: system user "koval") if missing;
#   3. creates /srv/koval/jobs (service user, 0750) and /srv/koval/jail (root, 0711);
#   4. installs the koval-jail helper root-owned to /usr/local/libexec/koval/;
#   5. installs one sudoers rule: the service user may run only that helper;
#   6. installs a systemd unit that creates the "koval" cgroup with the cpu,
#      memory and pids controllers at boot, and starts it now.
# Per-job uids 400000-400999 are numeric only (no passwd entries).
# Undo: see docs/deployment-firecracker.md.
set -euo pipefail
umask 022

[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -ge 1 ] || { echo "usage: sudo $0 <firecracker-release-dir> [service-user]" >&2; exit 1; }
SRC=$1
SVC=${2:-koval}
# Job and jail directories hold multi-GB sparse disk images; put them on a
# large filesystem with KOVAL_DATA_DIR=/path (default /srv/koval).
DATA=${KOVAL_DATA_DIR:-/srv/koval}
# jail.conf is read by a shell: only names that need no quotes there.
[[ "$DATA" =~ ^/[A-Za-z0-9_./+-]*$ ]] || { echo "KOVAL_DATA_DIR must be absolute, of letters, digits and _ . / + -" >&2; exit 1; }
[[ "$SVC" =~ ^[a-z_][a-z0-9_-]*$ ]] || { echo "not a name for a service user: $SVC" >&2; exit 1; }
HERE=$(cd "$(dirname "$0")" && pwd)

FC_SHA=2f356bb4eeb6b2a2d7985825f68d88025a15d61b3018143c641c692de9da7c7a
JAILER_SHA=774afbfb220a3eceadaf33175076ae7cfcfb00ddef9d862091b0f56ab1eb51d6

echo "== 1. verify and install firecracker + jailer v1.19.0"
echo "$FC_SHA  $SRC/firecracker-v1.19.0-x86_64" | sha256sum -c -
echo "$JAILER_SHA  $SRC/jailer-v1.19.0-x86_64" | sha256sum -c -
install -d -o root -g root -m 0755 /usr/local/lib/koval/firecracker
install -o root -g root -m 0755 "$SRC/firecracker-v1.19.0-x86_64" /usr/local/lib/koval/firecracker/firecracker
install -o root -g root -m 0755 "$SRC/jailer-v1.19.0-x86_64" /usr/local/lib/koval/firecracker/jailer

echo "== 2. service user: $SVC"
if ! id -u "$SVC" >/dev/null 2>&1; then
    useradd --system --home-dir /srv/koval --shell /usr/sbin/nologin "$SVC"
fi

echo "== 3. directories"
install -d -o root -g root -m 0755 "$DATA"
install -d -o "$SVC" -g "$(id -gn "$SVC")" -m 0750 "$DATA/jobs"
install -d -o root -g root -m 0711 "$DATA/jail"

echo "== 4. helper"
install -d -o root -g root -m 0755 /usr/local/libexec/koval
install -o root -g root -m 0755 "$HERE/koval-jail" /usr/local/libexec/koval/koval-jail
install -d -o root -g root -m 0755 /etc/koval
# Written beside the old file and then renamed: a run that starts now reads one
# or the other. Other settings of the administrator stay.
CONF=/etc/koval/jail.conf
NEW_CONF=$(mktemp "$CONF.XXXXXX")
{
    [ ! -f "$CONF" ] || grep -vE '^(SERVICE_USER|JOBS_BASE|CHROOT_BASE)=' "$CONF" || true
    printf 'SERVICE_USER=%s\n' "$SVC"
    printf 'JOBS_BASE=%s\n' "$DATA/jobs"
    printf 'CHROOT_BASE=%s\n' "$DATA/jail"
} > "$NEW_CONF"
chown root:root "$NEW_CONF"; chmod 0644 "$NEW_CONF"
mv -T -- "$NEW_CONF" "$CONF"

echo "== 5. sudoers rule"
TMP_SUDO=$(mktemp)
{
    # The caller's environment never reaches the helper, whatever /etc/sudoers says.
    printf 'Defaults!/usr/local/libexec/koval/koval-jail env_reset, !setenv, !env_keep\n'
    printf '%s ALL=(root) NOPASSWD: /usr/local/libexec/koval/koval-jail run *\n' "$SVC"
} > "$TMP_SUDO"
visudo -cf "$TMP_SUDO"
install -o root -g root -m 0440 "$TMP_SUDO" /etc/sudoers.d/koval-jail
rm -f -- "$TMP_SUDO"

echo "== 6. cgroup unit"
cat > /etc/systemd/system/koval-cgroup.service <<'UNIT'
[Unit]
Description=cgroup for KOVAL Firecracker build jobs
After=local-fs.target

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/sh -c 'mkdir -p /sys/fs/cgroup/koval && echo "+cpu +memory +pids" > /sys/fs/cgroup/koval/cgroup.subtree_control'

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable --now koval-cgroup.service

echo "done. Test as $SVC: sudo -u $SVC sudo -n /usr/local/libexec/koval/koval-jail run 00000000-0000-0000-0000-000000000000 1 1 128  (expect 'job directory missing')"
