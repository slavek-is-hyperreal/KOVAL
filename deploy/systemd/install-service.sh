#!/bin/bash
# Install and start koval.service, and koval-advisories.timer, which fetches the public advisories for KOVAL Guard
# (docs/guard.md) as a user of its own. Run as root after setup-host.sh:
#   sudo [KOVAL_DATA_DIR=...] [KOVAL_IMAGES_DIR=...] KOVAL_FETCH_SYSROOT=... \
#        deploy/systemd/install-service.sh <path-to-koval-server-binary>
# KOVAL_DATA_DIR defaults to the directory configured by setup-host.sh
# (/etc/koval/jail.conf), else /srv/koval. KOVAL_IMAGES_DIR holds the guest
# kernel and root filesystems (default /usr/local/lib/koval/images).
# KOVAL_FETCH_SYSROOT is a pinned Rust toolchain directory readable by the
# service user (needed only when /etc/koval/server.env is created).
# A new line of server.env names the newest image file that matches the template's pattern (checksum, signature
# and config files beside it are skipped); never a file that is not there: without one the line is empty, and said so.
set -euo pipefail
umask 022
R=${KOVAL_SETUP_TEST_ROOT:-}   # tests only; sudo does not pass it on
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -eq 1 ] && [ -f "$1" ] || { echo "usage: sudo $0 <koval-server binary>" >&2; exit 1; }
HERE=$(cd "$(dirname "$0")" && pwd)
id -u koval >/dev/null || { echo "user koval missing: run setup-host.sh first" >&2; exit 1; }
case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) PL=1 ;; *) PL=0 ;; esac
say() { if [ "$PL" = 1 ]; then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }
# This server program does not start with API tokens or without an identity provider. Settings it would refuse
# stop the installation here, before the running program is replaced.
if [ -f "$R/etc/koval/server.env" ]; then
    setting() { sed -n "s/^$1=//p" "$R/etc/koval/server.env" | tail -n 1 | tr -d "\"' \t\r"; }
    mode=$(setting KOVAL_AUTH_MODE)
    if { [ -n "$mode" ] && [ "${mode,,}" != oidc ]; } || [ -z "$(setting KOVAL_OIDC_ISSUER)" ]; then
        say "koval: nothing was changed. /etc/koval/server.env still lets API tokens in, which this server no longer does: run deploy/setup.sh first (it moves the installation to accounts of an identity provider), then this again." \
            "koval: nic nie zmieniłem. /etc/koval/server.env wpuszcza jeszcze tokeny API, a ten serwer już tego nie robi: najpierw uruchom deploy/setup.sh (przeniesie instalację na konta u dostawcy tożsamości), potem to jeszcze raz." >&2
        exit 1
    fi
fi

JOBS_BASE=""
# shellcheck disable=SC1091
[ -f "$R/etc/koval/jail.conf" ] && . "$R/etc/koval/jail.conf"
D=${KOVAL_DATA_DIR:-${JOBS_BASE:+$(dirname "$JOBS_BASE")}}
D=${D:-/srv/koval}
IMAGES=${KOVAL_IMAGES_DIR:-/usr/local/lib/koval/images}
SYSROOT=${KOVAL_FETCH_SYSROOT:-}
safe_path() { [[ "$1" =~ ^/[A-Za-z0-9._/+-]*$ ]]; }
safe_path "$D" && safe_path "$IMAGES" || { echo "data/images dir must be a plain absolute path" >&2; exit 1; }
[ -z "$SYSROOT" ] || safe_path "$SYSROOT" || { echo "KOVAL_FETCH_SYSROOT must be a plain absolute path" >&2; exit 1; }
render() { sed -e "s|@DATA@|$D|g" -e "s|@IMAGES@|$IMAGES|g" -e "s|@SYSROOT@|$SYSROOT|g" "$1"; }
TMP_ENV=$(mktemp); TMP_UNIT=$(mktemp); TMP_NEXT=$(mktemp); TMP_GUARD=$(mktemp)
trap 'rm -f -- "$TMP_ENV" "$TMP_UNIT" "$TMP_NEXT" "$TMP_GUARD"' EXIT
render "$HERE/server.env.example" > "$TMP_ENV"
render "$HERE/koval.service" > "$TMP_UNIT"
render "$HERE/koval-advisories.service" > "$TMP_GUARD"
IMAGE_KEYS="KOVAL_FC_KERNEL KOVAL_FC_ROOTFS KOVAL_FC_ROOTFS_C"
newest() {   # newest <name pattern>: the newest such file of $IMAGES, else nothing
    local f found=""
    for f in "$R$IMAGES"/$1; do
        [ -f "$f" ] || continue
        case $f in *.sha256 | *.asc | *.sig | *.config | *.partial) continue ;; esac   # beside a kernel, not one
        if [ -z "$found" ] || [ "$f" -nt "$found" ]; then found=$f; fi
    done
    found=${found#"$R"}
    safe_path "$found" || found=""
    echo "$found"
}
# a name of a missing file makes the server refuse every job; only the template is changed here, never server.env
for key in $IMAGE_KEYS; do
    pattern=$(sed -n "s/^$key=//p" "$TMP_ENV")
    value=$(newest "${pattern##*/}")
    sed -i "s|^$key=.*|$key=$value|" "$TMP_ENV"
done
# server.env as it will be: what is there, plus the settings that are new in the template (existing values are kept)
ADDED=()
if [ ! -f "$R/etc/koval/server.env" ]; then
    [ -n "$SYSROOT" ] || { echo "set KOVAL_FETCH_SYSROOT (pinned Rust toolchain dir) for a new install" >&2; exit 1; }
    cp -- "$TMP_ENV" "$TMP_NEXT"
else
    cp -- "$R/etc/koval/server.env" "$TMP_NEXT"
    while IFS= read -r line; do
        case "$line" in ''|'#'*) continue ;; esac
        key=${line%%=*}
        if ! grep -q "^${key}=" "$R/etc/koval/server.env"; then
            [ ${#ADDED[@]} -gt 0 ] || [ -z "$(tail -c 1 "$TMP_NEXT")" ] || echo >> "$TMP_NEXT"
            printf '%s\n' "$line" >> "$TMP_NEXT"; ADDED+=("$line")
        fi
    done < "$TMP_ENV"
fi
# the new program says whether it would start with them, before anything is replaced
"$HERE/../setup-lib/root.sh" check-config "$1" --file "$TMP_NEXT"

install -d -o root -g root -m 0755 "$R/usr/local/lib/koval"
install -o root -g root -m 0755 "$1" "$R/usr/local/lib/koval/koval-server"
install -d -o koval -g koval -m 0700 "$R$D/db" "$R$D/artifacts" "$R$D/tmp"
if [ ! -f "$R/etc/koval/server.env" ]; then
    install -o root -g koval -m 0640 "$TMP_NEXT" "$R/etc/koval/server.env"
else
    [ ${#ADDED[@]} -eq 0 ] || [ -z "$(tail -c 1 "$R/etc/koval/server.env")" ] || echo >> "$R/etc/koval/server.env"
    for line in ${ADDED[@]+"${ADDED[@]}"}; do
        printf '%s\n' "$line" >> "$R/etc/koval/server.env"
        echo "server.env: added ${line%%=*}"
    done
fi
install -o root -g root -m 0644 "$TMP_UNIT" "$R/etc/systemd/system/koval.service"
# The updater of the advisories: no rights of a build, no settings, no database.
id -u koval-advisories >/dev/null 2>&1 ||
    useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin koval-advisories
install -d -o koval-advisories -g koval-advisories -m 0755 "$R$D/advisories"
install -o root -g root -m 0644 "$TMP_GUARD" "$R/etc/systemd/system/koval-advisories.service"
install -o root -g root -m 0644 "$HERE/koval-advisories.timer" "$R/etc/systemd/system/koval-advisories.timer"
systemctl daemon-reload
systemctl enable koval.service
systemctl restart koval.service
systemctl enable --now koval-advisories.timer
# The first copy (about 100 MB) now and not in an hour; without a network the installation is still good.
systemctl start --no-block koval-advisories.service ||
    say "The advisories for KOVAL Guard could not be fetched now; the timer tries again every hour." \
        "Nie udało się teraz pobrać ostrzeżeń dla KOVAL Guarda; zegar próbuje co godzinę."
sleep 2
systemctl --no-pager --lines=5 status koval.service || true
TODO=0
for key in $IMAGE_KEYS; do   # what server.env says now, the person's own lines included
    value=$(sed -n "s/^$key=//p" "$R/etc/koval/server.env" | tail -n 1 |
        sed -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'$/\1/")
    if [ -n "$value" ]; then
        [ ! -f "$R$value" ] || continue
        say "WARNING: server.env: $key names no file: $value. The server refuses every job until this is repaired." \
            "UWAGA: server.env: $key wskazuje na plik, którego nie ma: $value. Serwer odrzuca każde zadanie, dopóki tego nie poprawisz." >&2
    elif [ "$key" = KOVAL_FC_ROOTFS_C ]; then
        say "server.env: $key is empty: C/C++ builds are off." "server.env: $key jest puste: budowanie C/C++ jest wyłączone."
    else
        say "server.env: $key is empty: builds do not work until it names your file." \
            "server.env: $key jest puste: budowanie nie działa, dopóki nie wskażesz tu swojego pliku."
    fi
    TODO=1
done
[ "$TODO" = 0 ] || say "To change: edit /etc/koval/server.env, then: sudo systemctl restart koval.service" \
    "Aby to zmienić: popraw /etc/koval/server.env, potem: sudo systemctl restart koval.service"
# keys that sign build results: deploy/setup.sh makes them, this script alone does not
if [ ! -e "$R$D/db/provenance-keys/keys.json" ] && ! grep -q '^KOVAL_PROVENANCE_KEYS_DIR=.' "$R/etc/koval/server.env"; then
    say "No signing keys yet: the server signs nothing. deploy/setup.sh makes them (docs/provenance.md)." \
        "Nie ma jeszcze kluczy podpisu: serwer niczego nie podpisuje. Zrobi je deploy/setup.sh (docs/provenance.md)."
fi
echo "Accounts and your koval: deploy/setup.sh --account"
