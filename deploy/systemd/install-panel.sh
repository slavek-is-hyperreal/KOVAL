#!/bin/bash
# Install or update KOVAL's panel: koval-panel.service and koval-panel-web.service (docs/install.md, "The panel").
# deploy/setup.sh runs it; by hand, as root, after install-service.sh:
#   sudo [KOVAL_PANEL_ISSUER=...] [KOVAL_PANEL_URL=...] [KOVAL_PANEL_CLIENT_ID=...] \
#        deploy/systemd/install-panel.sh <koval-panel program> <oxiterm-cli program>
# KOVAL_PANEL_ISSUER    the identity provider (default: KOVAL_OIDC_ISSUER of /etc/koval/server.env)
# KOVAL_PANEL_URL       where people open the panel (default: KOVAL_PANEL_URL of server.env, else http://127.0.0.1:8081)
# The secret of the panel's client at the provider comes first: root.sh panel-secret client-secret < FILE
# (a public client needs none). Lines of /etc/koval/panel.env that are there stay. A second run changes nothing.
set -euo pipefail
umask 022
R=${KOVAL_SETUP_TEST_ROOT:-}   # tests only; sudo does not pass it on
[ "$(id -u)" -eq 0 ] || { echo "run with sudo" >&2; exit 1; }
[ $# -eq 2 ] && [ -f "$1" ] && [ -f "$2" ] || { echo "usage: sudo $0 <koval-panel program> <oxiterm-cli program>" >&2; exit 1; }
PANEL=$1 OXITERM=$2
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT_SH=$HERE/../setup-lib/root.sh
case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) PL=1 ;; *) PL=0 ;; esac
say() { if [ "$PL" = 1 ]; then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }
stop() { say "koval: $1" "koval: $2" >&2; exit 1; }
ENV=$R/etc/koval/panel.env SECRETS=$R/etc/koval/panel LIB=$R/usr/local/lib/koval UNITS=$R/etc/systemd/system
setting() { [ ! -r "$1" ] || sed -n "s/^$2=//p" "$1" | tail -n 1 | tr -d "\"' \t\r"; }

# setup.state says "panel=installed" only after the panel has answered. A unit that is switched off without that is an
# installation that did not end; with it, somebody has switched the panel off, and it stays off.
DONE=0; [ "$(setting "$R/etc/koval/setup.state" panel)" != installed ] || DONE=1
OFF=0
for u in koval-panel koval-panel-web; do
    if [ $DONE = 1 ] && [ -e "$UNITS/$u.service" ] && [ "$(systemctl is-enabled $u.service 2>/dev/null || true)" = disabled ]; then OFF=1; fi
done

# ---- may these two programs become the panel? ----
"$ROOT_SH" panel-programs "$PANEL" "$OXITERM"

JOBS_BASE=""
# shellcheck disable=SC1091
[ ! -f "$R/etc/koval/jail.conf" ] || . "$R/etc/koval/jail.conf"
D=${KOVAL_DATA_DIR:-${JOBS_BASE:+$(dirname "$JOBS_BASE")}}; D=${D:-/srv/koval}
SERVER_ENV=$R/etc/koval/server.env
BIND=$(setting "$SERVER_ENV" KOVAL_BIND); PORT=$(setting "$SERVER_ENV" KOVAL_PORT)
case ${BIND:=127.0.0.1} in 0.0.0.0|::) BIND=127.0.0.1 ;; *:*) BIND="[$BIND]" ;; esac
URL=${KOVAL_PANEL_URL:-$(setting "$SERVER_ENV" KOVAL_PANEL_URL)}; URL=${URL:-http://127.0.0.1:8081}; URL=${URL%/}
ISSUER=${KOVAL_PANEL_ISSUER:-$(setting "$SERVER_ENV" KOVAL_OIDC_ISSUER)}
CLIENT=${KOVAL_PANEL_CLIENT_ID:-koval-panel}
# an installed panel keeps the provider and the client it has
v=$(setting "$ENV" KOVAL_OIDC_ISSUER); ISSUER=${v:-$ISSUER}; v=$(setting "$ENV" KOVAL_PANEL_CLIENT_ID); CLIENT=${v:-$CLIENT}
[[ $URL =~ ^(https://[a-z0-9.-]+(:[0-9]+)?|http://(127\.0\.0\.1|localhost)(:[0-9]+)?)$ ]] ||
    stop "KOVAL_PANEL_URL must be https://host[:port] in lower case (http only for this computer): $URL" \
         "KOVAL_PANEL_URL musi mieć postać https://host[:port], małymi literami (http tylko dla tego komputera): $URL"
[[ $ISSUER =~ ^https?://[A-Za-z0-9._~:/%-]+$ && $CLIENT =~ ^[A-Za-z0-9._:-]+$ && $D =~ ^/[A-Za-z0-9._/+-]*$ ]] ||
    stop "the address of the identity provider is missing or odd (KOVAL_PANEL_ISSUER)" "brakuje adresu dostawcy tożsamości albo jest dziwny (KOVAL_PANEL_ISSUER)"
WEB_PORT=8081; [[ ! $URL =~ ^http://[^:]+:([0-9]+)$ ]] || WEB_PORT=${BASH_REMATCH[1]}
HOSTS=127.0.0.1:$WEB_PORT,localhost:$WEB_PORT; case $URL in https://*) HOSTS+=,${URL#https://} ;; esac

# ---- everything that will be, in one place; then compared with what is ----
T=$(mktemp -d); NEW=""
trap 'rm -r -- "$T" ${NEW:+"$NEW"}' EXIT
sed -e "s|@KOVAL_URL@|http://$BIND:${PORT:-8090}|" -e "s|@ISSUER@|$ISSUER|" -e "s|@CLIENT_ID@|$CLIENT|" -e "s|@WEB_PORT@|$WEB_PORT|g" \
    -e "s|@HOSTS@|$HOSTS|" -e "s|@LANG@|$([ $PL = 1 ] && echo pl || echo en)|" "$HERE/panel.env.example" > "$T/template"
if [ -f "$ENV" ]; then
    cp -- "$ENV" "$T/panel.env"
    [ -z "$(tail -c 1 "$T/panel.env")" ] || echo >> "$T/panel.env"
    while IFS= read -r line; do
        case $line in ''|'#'*) continue ;; esac
        grep -q "^${line%%=*}=" "$ENV" || { printf '%s\n' "$line" >> "$T/panel.env"; echo "panel.env: added ${line%%=*}"; }
    done < "$T/template"
    # the address that is asked for now has to be let in, whatever stands there
    hosts=$(setting "$T/panel.env" OXITERM_ALLOWED_HOSTS)
    case ",$hosts," in *",${HOSTS##*,},"*|,,) ;; *) sed -i "s|^OXITERM_ALLOWED_HOSTS=.*|OXITERM_ALLOWED_HOSTS=$hosts,${HOSTS##*,}|" "$T/panel.env" ;; esac
else
    cp -- "$T/template" "$T/panel.env"
fi
[ -e "$SECRETS/app-token" ] || [ -e "$SECRETS/app-token.cred" ] ||
    head -c 32 /dev/urandom | od -An -vtx1 | tr -d ' \n' | "$ROOT_SH" panel-secret app-token
is_there() { [ -e "$SECRETS/$1" ] || [ -e "$SECRETS/$1.cred" ]; }
credential() {   # credential <name>: the line of the unit, by how root.sh has stored it
    if [ -e "$SECRETS/$1.cred" ]; then echo "LoadCredentialEncrypted=$1:/etc/koval/panel/$1.cred"
    else echo "LoadCredential=$1:/etc/koval/panel/$1"; fi
}
make_units() {
    {   # what koval-panel gets, and under which setting
        for pair in app-token:OXITERM_APP_TOKEN_FILE client-secret:KOVAL_PANEL_CLIENT_SECRET_FILE panel-key:KOVAL_PANEL_KEY_FILE; do
            is_there "${pair%%:*}" || continue
            credential "${pair%%:*}"; echo "Environment=${pair#*:}=/run/credentials/koval-panel.service/${pair%%:*}"
        done
    } > "$T/c1"
    credential app-token > "$T/c2"
    unit() { sed -e "s|@DATA@|$D|g" -e "/^@CREDENTIALS@\$/{r $2" -e 'd}' "$HERE/$1" > "$T/$1"; }   # unit <name> <its credentials>
    unit koval-panel.service "$T/c1"; unit koval-panel-web.service "$T/c2"
}
make_units

for u in koval-panel koval-panel-web; do
    id -u $u >/dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin $u
done

# ---- the new program reads the new settings and the secrets as the service would; only then is anything replaced ----
install -d -o root -g root -m 0755 "$LIB"
NEW=$(mktemp -d "$LIB/.panel.XXXXXX")
chmod 0755 "$NEW"; install -m 0755 "$PANEL" "$NEW/koval-panel"
install -m 0600 "$T/panel.env" "$NEW/panel.env"
props=()
while IFS= read -r line; do props+=(-p "${line//koval-panel.service/koval-panel-check.service}"); done < "$T/c1"
systemd-run --quiet --wait --pipe --collect --unit=koval-panel-check.service --uid=koval-panel --gid=koval-panel \
    -p "EnvironmentFile=${NEW#"$R"}/panel.env" "${props[@]}" "${NEW#"$R"}/koval-panel" --check-config ||
    stop "the panel does not start with these settings (above): nothing was changed" "panel nie uruchomi się z tymi ustawieniami (wyżej): nic nie zmieniłem"
mkdir "$NEW/page"; "$NEW/koval-panel" pages "$NEW/page"

# The panel's own key (docs/api.md): made here, its public part entered at the server by root. THE SWITCH: it is done as
# soon as both programs know such a key, and passed over without a word before that.
SERVER=$LIB/koval-server
if grep -qaF "koval-panel-key-v1" "$PANEL" && grep -qsaF "koval-panel-key-v1" "$SERVER"; then
    if ! is_there panel-key; then
        K=$(mktemp -d "$([ -d "$R/run" ] && echo "$R/run" || echo "$T")/koval-panel-key.XXXXXX")   # /run is memory
        trap 'rm -r -- "$T" "$K" "$NEW"' EXIT
        "$PANEL" new-key "$K/panel-key" | tee "$K/said"
        id=$(grep -oE 'koval:ml-dsa-87:sha384:[0-9a-f]+' "$K/said" | head -n 1 || true)
        [ -n "$id" ] || stop "the panel's key could not be made (above)" "nie udało się zrobić klucza panelu (wyżej)"
        # first at the server: a key that it does not know would be of no use, and the next run makes another one
        "$SERVER" admin panel key "$K/panel-key.pub" --digest "$id"
        "$ROOT_SH" panel-secret panel-key < "$K/panel-key"
        install -o root -g root -m 0644 "$K/panel-key.pub" "$SECRETS/panel-key.pub"
        make_units   # now with the key
    fi
fi

changed=0
put() {   # put <mode> <from> <to>: only when it differs, and in one step
    if cmp -s "$2" "$3" && [ "$(stat -c %a "$3")" = "$1" ]; then return 0; fi
    install -o root -g root -m "$1" "$2" "$3.new"; mv -fT -- "$3.new" "$3"; changed=1
}
install -d -o root -g root -m 0755 "$LIB/panel"
put 755 "$PANEL" "$LIB/koval-panel"
put 755 "$OXITERM" "$LIB/oxiterm-cli"
put 644 "$NEW/page/panel.thtml" "$LIB/panel/panel.thtml"
put 600 "$T/panel.env" "$ENV"
put 644 "$T/koval-panel.service" "$UNITS/koval-panel.service"
put 644 "$T/koval-panel-web.service" "$UNITS/koval-panel-web.service"
# a secret that was given anew counts from the next start
[ ! -e "$SECRETS/.new" ] || changed=1
if [ $OFF = 1 ]; then
    [ $changed = 0 ] || systemctl daemon-reload
    say "The panel was switched off here and stays off; its files are up to date. To use it: sudo systemctl enable --now koval-panel koval-panel-web" \
        "Panel ktoś tu wyłączył i zostaje wyłączony; jego pliki są aktualne. Żeby go używać: sudo systemctl enable --now koval-panel koval-panel-web"
    exit 0
fi
[ $DONE = 1 ] || changed=1
if [ $changed = 0 ] && systemctl is-active --quiet koval-panel.service && systemctl is-active --quiet koval-panel-web.service; then
    say "The panel is installed already: nothing was changed." "Panel jest już zainstalowany: nic nie zmieniłem."; exit 0
fi
"$ROOT_SH" state-set panel=unfinished
systemctl daemon-reload
systemctl enable koval-panel.service koval-panel-web.service
systemctl restart koval-panel.service koval-panel-web.service   # everybody signs in again
rm -f -- "$SECRETS/.new"
WEB=$(setting "$ENV" KOVAL_PANEL_WEB_PORT)
"$ROOT_SH" panel-answers "$WEB" || {
    systemctl --no-pager --lines=8 status koval-panel.service koval-panel-web.service || true
    systemctl disable --now koval-panel-web.service || true
    stop "the panel does not answer as it must (above); its pages are switched off again. The KOVAL server is not touched." \
         "panel nie odpowiada tak, jak musi (wyżej); jego strony wyłączyłem. Serwera KOVAL to nie dotyczy."
}
"$ROOT_SH" state-set panel=installed
say "The panel answers at http://127.0.0.1:$WEB (for people: $URL)." "Panel odpowiada pod http://127.0.0.1:$WEB (dla ludzi: $URL)."
