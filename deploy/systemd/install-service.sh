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
# Over an installation: the server is stopped, program, settings and database are saved as one set, and only then the
# new files take their place; at the end stands the command that goes back. The same version again changes nothing.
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
# a server that knows no phone codes gets no setting for them
grep -qaF KOVAL_PHONE_KEY_FILE "$1" || sed -i -e '/^KOVAL_PHONE_KEY_FILE=/d' "$TMP_ENV"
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

LIB=$R/usr/local/lib/koval UNITS=$R/etc/systemd/system ETC=$R/etc/koval DB=$R$D/db/koval.db
install -d -o root -g root -m 0755 "$LIB" "$UNITS"
install -d -o koval -g koval -m 0700 "$R$D/db" "$R$D/artifacts" "$R$D/tmp" "$R$D/keys"
# The updater of the advisories: no rights of a build, no settings, no database.
id -u koval-advisories >/dev/null 2>&1 ||
    useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin koval-advisories
install -d -o koval-advisories -g koval-advisories -m 0755 "$R$D/advisories"
# Everything new is laid beside the old first; what is the same is left out. So a full disk shows before anything stops.
# What somebody has switched off stays off; a new unit is switched on, and so is one of an installation that did not end.
was_off() {
    [ -e "$UNITS/$1" ] && ! grep -qsx status=in-progress "$ETC/setup.state" && [ "$(systemctl is-enabled "$1" 2>/dev/null || true)" = disabled ]
}
SERVER_OFF=0; ! was_off koval.service || SERVER_OFF=1
TIMER_OFF=0; ! was_off koval-advisories.timer || TIMER_OFF=1
NEW_FILES=() PROGRAM=0 STOPPED=0 REPLACING=0 SAME=0 STAMP=""
lay() {   # lay <mode> <group> <from> <to>
    if cmp -s "$3" "$4"; then return 0; fi
    NEW_FILES+=("$4")
    if [ "$4" = "$ETC/server.env" ] && [ -e "$4" ]; then cp -a -- "$4" "$4.new"; cat "$3" > "$4.new"   # its owner and mode stay
    else install -o root -g "$2" -m "$1" "$3" "$4.new"; fi
}
clean() {
    local rc=$? f
    rm -f -- "$TMP_ENV" "$TMP_UNIT" "$TMP_NEXT" "$TMP_GUARD"
    [ $rc != 0 ] || return 0
    for f in ${NEW_FILES[@]+"${NEW_FILES[@]}"}; do rm -f -- "$f.new"; done
    [ $REPLACING = 0 ] || return 0
    [ $STOPPED = 0 ] || systemctl start koval.service || true   # the old one, as it was
    say "koval: stopped before anything was replaced; the server that was there goes on." \
        "koval: przerwane, zanim cokolwiek zastąpiłem; dalej działa serwer, który był." >&2
}
trap clean EXIT
if [ -e "$LIB/koval-server" ] && [ -e "$DB" ] && ! cmp -s "$1" "$LIB/koval-server"; then PROGRAM=1; fi
if [ $PROGRAM = 1 ]; then   # room for the copy, for what the new program writes, and for the programs
    need=$(( ($(stat -c %s "$DB") * 2 + $(stat -c %s "$1") * 2) / 1024 + 102400 ))
    free=$(df -Pk "$R$D" | awk 'NR==2 { print $4 }')
    [ "${free:-0}" -ge "$need" ] || { say "koval: $((${free:-0} / 1024)) MB are free in $D; the copy of the database before the upgrade needs $((need / 1024)) MB." \
        "koval: w $D jest wolne $((${free:-0} / 1024)) MB; kopia bazy przed aktualizacją potrzebuje $((need / 1024)) MB." >&2; exit 1; }
fi
lay 0755 root "$1" "$LIB/koval-server"
lay 0640 koval "$TMP_NEXT" "$ETC/server.env"
lay 0644 root "$TMP_UNIT" "$UNITS/koval.service"
lay 0644 root "$TMP_GUARD" "$UNITS/koval-advisories.service"
lay 0644 root "$HERE/koval-advisories.timer" "$UNITS/koval-advisories.timer"
if [ ${#NEW_FILES[@]} -eq 0 ] && systemctl is-active --quiet koval.service; then
    say "This version is installed already and runs: nothing was changed." "Ta wersja jest już zainstalowana i działa: nic nie zmieniłem."
    SAME=1
fi
way_back() {
    [ -z "$STAMP" ] || say "The version of before is saved. The way back:  sudo deploy/setup-lib/root.sh restore $STAMP" \
        "Poprzednia wersja jest zapisana. Droga powrotna:  sudo deploy/setup-lib/root.sh restore $STAMP"
}
if [ $SAME = 0 ]; then
if [ $PROGRAM = 1 ]; then
    # The new program changes the database at its first start, and the old one cannot go on with it afterwards. So first a
    # whole set of the old: made while nothing writes, and read again before anything is replaced.
    STAMP=${KOVAL_BACKUP_STAMP:-$(date +%Y%m%d-%H%M%S)}
    [ ! -e "$ETC/backup-$STAMP" ] || STAMP=$STAMP-b
    STOPPED=1; systemctl stop koval.service
    "$HERE/../setup-lib/root.sh" backup "$D" "$STAMP" --program
fi
REPLACING=1
for f in ${NEW_FILES[@]+"${NEW_FILES[@]}"}; do mv -fT -- "$f.new" "$f"; done
for line in ${ADDED[@]+"${ADDED[@]}"}; do echo "server.env: added ${line%%=*}"; done
systemctl daemon-reload
if [ $SERVER_OFF = 0 ]; then systemctl enable koval.service
else say "koval.service was switched off for the start of the computer and stays so; it is started now." \
    "koval.service ktoś wyłączył ze startu komputera i tak zostaje; teraz ją uruchamiam."; fi
systemctl restart koval.service || { way_back; exit 1; }
if [ $TIMER_OFF = 1 ]; then
    say "koval-advisories.timer was switched off here and stays off: the known vulnerabilities are not brought up to date." \
        "koval-advisories.timer ktoś tu wyłączył i zostaje wyłączony: lista znanych luk się nie odświeża."
else systemctl enable --now koval-advisories.timer; fi
# The first copy (about 100 MB) now and not in an hour; without a network the installation is still good.
[ $TIMER_OFF = 1 ] || systemctl start --no-block koval-advisories.service ||
    say "The advisories for KOVAL Guard could not be fetched now; the timer tries again every hour." \
        "Nie udało się teraz pobrać ostrzeżeń dla KOVAL Guarda; zegar próbuje co godzinę."
sleep 2
systemctl --no-pager --lines=5 status koval.service || true
fi
way_back
PLUGINS=0; ! compgen -G "$R$D/db/plugin-store/store/*/" >/dev/null || PLUGINS=1
TODO=0
for key in $IMAGE_KEYS; do   # what server.env says now, the person's own lines included
    value=$(sed -n "s/^$key=//p" "$R/etc/koval/server.env" | tail -n 1 |
        sed -e 's/[[:space:]]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'$/\1/")
    if [ -n "$value" ]; then
        [ ! -f "$R$value" ] || continue
        say "WARNING: server.env: $key names no file: $value. The server refuses every job until this is repaired." \
            "UWAGA: server.env: $key wskazuje na plik, którego nie ma: $value. Serwer odrzuca każde zadanie, dopóki tego nie poprawisz." >&2
    elif [ $PLUGINS = 1 ] && [ "$key" != KOVAL_FC_KERNEL ]; then
        say "server.env: $key is empty: only a plugin can bring that language (sudo $LIB/koval-server admin plugin list)." \
            "server.env: $key jest puste: ten język może dać tylko wtyczka (sudo $LIB/koval-server admin plugin list)."
        continue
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
