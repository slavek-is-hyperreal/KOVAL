#!/bin/bash
# One-time host setup for KOVAL's Keycloak. Run as root (it creates a
# directory under KOVAL_DATA_DIR, which is root-owned):
#   sudo KOVAL_DATA_DIR=/srv/koval OPERATOR=<user> deploy/keycloak/setup.sh
# Creates ${KOVAL_DATA_DIR}/keycloak/{data,keycloak.env}; the env file holds
# the bootstrap admin password (mode 600). Nothing secret goes to the repo.
set -euo pipefail
: "${KOVAL_DATA_DIR:?set KOVAL_DATA_DIR}"
: "${OPERATOR:?set OPERATOR (the user that runs docker compose)}"
KC="$KOVAL_DATA_DIR/keycloak"
install -d -m 750 -o "$OPERATOR" -g "$OPERATOR" "$KC"
# Keycloak's container user is uid 1000; data dir must be writable by it.
install -d -m 700 -o 1000 -g 1000 "$KC/data"
if [ ! -e "$KC/keycloak.env" ]; then
  umask 077
  pw=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
  printf 'KC_BOOTSTRAP_ADMIN_USERNAME=admin\nKC_BOOTSTRAP_ADMIN_PASSWORD=%s\n' "$pw" > "$KC/keycloak.env"
  chown "$OPERATOR:$OPERATOR" "$KC/keycloak.env"
  chmod 600 "$KC/keycloak.env"
  echo "bootstrap admin password written to $KC/keycloak.env"
fi
echo "done: $KC"
echo "start: KOVAL_DATA_DIR=$KOVAL_DATA_DIR docker compose -f deploy/keycloak/compose.yaml up -d"
