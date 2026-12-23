#!/bin/bash
# Install Keycloak for KOVAL as systemd units that start and stop together
# with koval.service. Run as root (after setup-host.sh / install-service.sh):
#   sudo KOVAL_DATA_DIR=/srv/koval OPERATOR=<user> \
#        [KOVAL_PAUSE_LOCK=<measurement lock file>] [KOVAL_PAUSE_FLAG=<file>] \
#        deploy/keycloak/install.sh
# - copies compose.yaml, realm template, login theme and scripts to
#   /usr/local/lib/koval/keycloak (root-owned: root never runs files from a
#   user-writable checkout);
# - creates ${KOVAL_DATA_DIR}/keycloak via setup.sh;
# - installs koval-keycloak.service (docker compose up/stop, PartOf koval),
#   optionally koval-keycloak-pause.service (freezes Keycloak while the
#   measurement lock is held), and a koval.service drop-in that pulls them in.
# Keycloak listens on 127.0.0.1:8180 only.
set -euo pipefail
umask 022
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
: "${KOVAL_DATA_DIR:?set KOVAL_DATA_DIR}"; : "${OPERATOR:?set OPERATOR}"
safe_path() { [[ "$1" =~ ^/[A-Za-z0-9._/+-]*$ ]]; }
safe_path "$KOVAL_DATA_DIR" || { echo "KOVAL_DATA_DIR must be a plain absolute path" >&2; exit 1; }
for v in "${KOVAL_PAUSE_LOCK:-}" "${KOVAL_PAUSE_FLAG:-}"; do
  [ -z "$v" ] || safe_path "$v" || { echo "pause paths must be plain absolute paths" >&2; exit 1; }
done
HERE=$(cd "$(dirname "$0")" && pwd)
DOCKER=$(command -v docker) || { echo "docker not found" >&2; exit 1; }
LIB=/usr/local/lib/koval/keycloak
install -d -o root -g root -m 0755 "$LIB"
install -o root -g root -m 0644 "$HERE/compose.yaml" "$HERE/realm-koval.json" "$LIB/"
install -o root -g root -m 0755 "$HERE/pause-watch.sh" "$HERE/rotate-keys.sh" "$LIB/"
(cd "$HERE" && find themes -type d -exec install -d -o root -g root -m 0755 "$LIB/{}" \; \
             -o -type f -exec install -o root -g root -m 0644 {} "$LIB/{}" \;)
KOVAL_DATA_DIR="$KOVAL_DATA_DIR" OPERATOR="$OPERATOR" "$HERE/setup.sh"

cat > /etc/systemd/system/koval-keycloak.service <<UNIT
[Unit]
Description=Keycloak for KOVAL (docker compose, localhost only)
Requires=docker.service
After=docker.service network-online.target
PartOf=koval.service

[Service]
Type=oneshot
RemainAfterExit=yes
Environment=KOVAL_DATA_DIR=$KOVAL_DATA_DIR
ExecStart=$DOCKER compose -f $LIB/compose.yaml up -d
ExecStop=-$DOCKER compose -f $LIB/compose.yaml unpause
ExecStop=$DOCKER compose -f $LIB/compose.yaml stop
TimeoutStartSec=300

[Install]
WantedBy=koval.service
UNIT

install -d -m 0755 /etc/systemd/system/koval.service.d
WANTS="koval-keycloak.service"
if [ -n "${KOVAL_PAUSE_LOCK:-}" ]; then
  cat > /etc/systemd/system/koval-keycloak-pause.service <<UNIT
[Unit]
Description=Freeze KOVAL's Keycloak during host timing measurements
After=koval-keycloak.service
PartOf=koval-keycloak.service
Requires=koval-keycloak.service

[Service]
Environment=KOVAL_DATA_DIR=$KOVAL_DATA_DIR
Environment=KOVAL_PAUSE_LOCK=$KOVAL_PAUSE_LOCK
Environment=KOVAL_PAUSE_FLAG=${KOVAL_PAUSE_FLAG:-}
ExecStart=$LIB/pause-watch.sh
Restart=on-failure
RestartSec=10

[Install]
WantedBy=koval-keycloak.service
UNIT
  WANTS="$WANTS koval-keycloak-pause.service"
fi
# Fast key rotation (P-384, see rotate-keys.sh): checked hourly, rotated
# every ROTATE_EVERY seconds; runs as the operator, who can read keycloak.env.
cat > /etc/systemd/system/koval-keycloak-rotate.service <<UNIT
[Unit]
Description=Rotate KOVAL realm token-signing keys (P-384)
After=koval-keycloak.service
Requisite=koval-keycloak.service

[Service]
Type=oneshot
User=$OPERATOR
Environment=KOVAL_DATA_DIR=$KOVAL_DATA_DIR
Environment=ROTATE_EVERY=${ROTATE_EVERY:-21600}
ExecStart=$LIB/rotate-keys.sh
UNIT
cat > /etc/systemd/system/koval-keycloak-rotate.timer <<UNIT
[Unit]
Description=Hourly check of KOVAL realm key age
PartOf=koval-keycloak.service

[Timer]
OnActiveSec=2min
OnUnitActiveSec=1h
RandomizedDelaySec=60

[Install]
WantedBy=koval-keycloak.service
UNIT
WANTS="$WANTS koval-keycloak-rotate.timer"
printf '[Unit]\nWants=%s\nAfter=koval-keycloak.service\n' "$WANTS" > /etc/systemd/system/koval.service.d/keycloak.conf
systemctl daemon-reload
for u in $WANTS; do systemctl enable "$u"; done
systemctl start $WANTS
systemctl --no-pager --lines=3 status $WANTS || true
echo "Keycloak was running already? It sees new files of compose.yaml and the theme after: systemctl restart koval-keycloak"
echo "Keycloak: http://127.0.0.1:8180"
echo "Your own account (an administrator, with a second factor): deploy/setup.sh --account"
echo "(the password in $KOVAL_DATA_DIR/keycloak/keycloak.env is for the scripts; you do not log in with it)"
