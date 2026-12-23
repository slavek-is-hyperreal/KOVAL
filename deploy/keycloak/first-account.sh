#!/bin/bash
# Create the first KOVAL account in Keycloak and make it an administrator.
#   deploy/keycloak/first-account.sh
# Run it as the operator (the user who can read keycloak.env) on the server itself. It asks for a name, an e-mail
# address and a password; nothing is printed or stored, and the password goes to Keycloak only, on this machine.
# Run again for an existing account: it offers to give it the administrator role.
# Env: KOVAL_DATA_DIR (default: from /etc/koval/jail.conf, else /srv/koval), KC_URL (default http://127.0.0.1:8180).
set -euo pipefail
if [ -z "${KOVAL_DATA_DIR:-}" ]; then
    JOBS_BASE=""
    # shellcheck disable=SC1091
    [ -r /etc/koval/jail.conf ] && . /etc/koval/jail.conf
    KOVAL_DATA_DIR=${JOBS_BASE:+$(dirname "$JOBS_BASE")}
fi
export KOVAL_DATA_DIR=${KOVAL_DATA_DIR:-/srv/koval} KC_URL=${KC_URL:-http://127.0.0.1:8180}
exec python3 -I "$(cd "$(dirname "$0")" && pwd)/first-account.py"
