#!/bin/bash
# Install and start koval.service. Run as root after setup-host.sh:
#   sudo deploy/systemd/install-service.sh <path-to-koval-server-binary>
set -euo pipefail
umask 022
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -eq 1 ] && [ -f "$1" ] || { echo "usage: sudo $0 <koval-server binary>" >&2; exit 1; }
HERE=$(cd "$(dirname "$0")" && pwd)
id -u koval >/dev/null || { echo "user koval missing: run setup-host.sh first" >&2; exit 1; }

install -d -o root -g root -m 0755 /usr/local/lib/koval
install -o root -g root -m 0755 "$1" /usr/local/lib/koval/koval-server
D=/vectorlegis_ssd_pool/koval-data
install -d -o koval -g koval -m 0700 "$D/db" "$D/artifacts" "$D/tmp"
if [ ! -f /etc/koval/server.env ]; then
    install -o root -g koval -m 0640 "$HERE/server.env.example" /etc/koval/server.env
fi
install -o root -g root -m 0644 "$HERE/koval.service" /etc/systemd/system/koval.service
systemctl daemon-reload
systemctl enable koval.service
systemctl restart koval.service
sleep 2
systemctl --no-pager --lines=5 status koval.service || true
echo "Admin token file (read once, then delete): $D/db/admin_token"
