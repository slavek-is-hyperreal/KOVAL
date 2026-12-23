#!/bin/bash
# Install and start koval.service. Run as root after setup-host.sh:
#   sudo [KOVAL_DATA_DIR=...] [KOVAL_IMAGES_DIR=...] KOVAL_FETCH_SYSROOT=... \
#        deploy/systemd/install-service.sh <path-to-koval-server-binary>
# KOVAL_DATA_DIR defaults to the directory configured by setup-host.sh
# (/etc/koval/jail.conf), else /srv/koval. KOVAL_IMAGES_DIR holds the guest
# kernel and root filesystems (default /usr/local/lib/koval/images).
# KOVAL_FETCH_SYSROOT is a pinned Rust toolchain directory readable by the
# service user (needed only when /etc/koval/server.env is created).
set -euo pipefail
umask 022
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -eq 1 ] && [ -f "$1" ] || { echo "usage: sudo $0 <koval-server binary>" >&2; exit 1; }
HERE=$(cd "$(dirname "$0")" && pwd)
id -u koval >/dev/null || { echo "user koval missing: run setup-host.sh first" >&2; exit 1; }

install -d -o root -g root -m 0755 /usr/local/lib/koval
install -o root -g root -m 0755 "$1" /usr/local/lib/koval/koval-server
JOBS_BASE=""
# shellcheck disable=SC1091
[ -f /etc/koval/jail.conf ] && . /etc/koval/jail.conf
D=${KOVAL_DATA_DIR:-${JOBS_BASE:+$(dirname "$JOBS_BASE")}}
D=${D:-/srv/koval}
IMAGES=${KOVAL_IMAGES_DIR:-/usr/local/lib/koval/images}
SYSROOT=${KOVAL_FETCH_SYSROOT:-}
safe_path() { [[ "$1" =~ ^/[A-Za-z0-9._/+-]*$ ]]; }
safe_path "$D" && safe_path "$IMAGES" || { echo "data/images dir must be a plain absolute path" >&2; exit 1; }
[ -z "$SYSROOT" ] || safe_path "$SYSROOT" || { echo "KOVAL_FETCH_SYSROOT must be a plain absolute path" >&2; exit 1; }
render() { sed -e "s|@DATA@|$D|g" -e "s|@IMAGES@|$IMAGES|g" -e "s|@SYSROOT@|$SYSROOT|g" "$1"; }
install -d -o koval -g koval -m 0700 "$D/db" "$D/artifacts" "$D/tmp"
TMP_ENV=$(mktemp); TMP_UNIT=$(mktemp)
trap 'rm -f -- "$TMP_ENV" "$TMP_UNIT"' EXIT
render "$HERE/server.env.example" > "$TMP_ENV"
render "$HERE/koval.service" > "$TMP_UNIT"
if [ ! -f /etc/koval/server.env ]; then
    [ -n "$SYSROOT" ] || { echo "set KOVAL_FETCH_SYSROOT (pinned Rust toolchain dir) for a new install" >&2; exit 1; }
    install -o root -g koval -m 0640 "$TMP_ENV" /etc/koval/server.env
else
    # Add settings that are new in the template; existing values are kept.
    while IFS= read -r line; do
        case "$line" in ''|'#'*) continue ;; esac
        key=${line%%=*}
        if ! grep -q "^${key}=" /etc/koval/server.env; then
            printf '%s\n' "$line" >> /etc/koval/server.env
            echo "server.env: added $key"
        fi
    done < "$TMP_ENV"
fi
install -o root -g root -m 0644 "$TMP_UNIT" /etc/systemd/system/koval.service
systemctl daemon-reload
systemctl enable koval.service
systemctl restart koval.service
sleep 2
systemctl --no-pager --lines=5 status koval.service || true
echo "Admin token file (read once, then delete): $D/db/admin_token"
echo "Accounts and your koval: deploy/setup.sh --account"
