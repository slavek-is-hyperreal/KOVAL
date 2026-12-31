#!/bin/bash
# The panel's installer and the plugins of a release with REAL programs, without root and without touching anything
# (deploy/test-namespace.sh says how). systemd itself is a stand-in: units are read, not run by it.
#   deploy/test-panel.sh <koval-server> <koval-panel> <oxiterm-cli> [folder with release.json, publisher.json, *.kovalplugin]
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
if [ "${1:-}" != --inside ]; then
    [ $# -ge 3 ] && [ -x "$1" ] && [ -x "$2" ] && [ -x "$3" ] || { sed -n '2,4s/^# \{0,1\}//p' "$0"; exit 2; }
    for d in /etc/systemd /srv /usr/local/lib /var/lib; do [ -d $d ] || { echo "no $d here"; exit 3; }; done
    W=$(mktemp -d); trap 'rm -r -- "$W"' EXIT
    cp -- "$1" "$W/server"; cp -- "$2" "$W/koval-panel"; cp -- "$3" "$W/oxiterm-cli"
    [ -z "${4:-}" ] || cp -r -- "$4" "$W/release"
    unshare --user --map-root-user --mount --pid --fork --mount-proc --net bash "$0" --inside "$W"
    exit
fi
. "$REPO/deploy/test-namespace.sh"
# systemd's part for the panel: settings, credentials (decrypted), then the command of the unit
stand_in unit-run 'W='"$W"'; export W; u=$1; shift
while IFS= read -r l; do case $l in
    EnvironmentFile=*) set -a; . "${l#*=}"; set +a ;;
    Environment=*) export "${l#Environment=}" ;;
    LoadCredential=*) l=${l#*=}; mkdir -p /run/credentials/$u; cp "${l#*:}" /run/credentials/$u/${l%%:*} ;;
    LoadCredentialEncrypted=*) echo "unexpected here" >&2; exit 1 ;;
esac; done
export CREDENTIALS_DIRECTORY=/run/credentials/$u; exec "$@"'
stand_in systemd-creds 'exit 1'   # there is no key of a computer in here: the plain way is tried
stand_in systemd-run 'p=(); u=""; while [ $# -gt 0 ]; do case $1 in -p) p+=("$2"); shift 2 ;; --unit=*) u=${1#*=}; shift ;; --*) shift ;; *) break ;; esac; done
printf "%s\n" "${p[@]}" | unit-run "$u" "$@"'
stand_in panel-services 'W='"$W"'
alive() { [ -s $W/$1.pid ] && kill -0 "$(cat $W/$1.pid)" 2>/dev/null; }
case $1 in is-active) alive koval-panel && alive koval-panel-web ;;
restart) for u in koval-panel koval-panel-web; do
    ! alive $u || { kill "$(cat $W/$u.pid)"; while alive $u; do sleep 0.1; done; }
    c=$(sed -n "s/^ExecStart=//p" /etc/systemd/system/$u.service | sed "s/[$][$]/$/g"); mkdir -p /var/lib/koval-panel-web; cd /var/lib/koval-panel-web
    grep -E "^(EnvironmentFile|Environment|LoadCredential.*)=" /etc/systemd/system/$u.service > $W/$u.lines
    setsid $W/bin/unit-run $u.service bash -c "exec $c" < $W/$u.lines >> $W/$u.log 2>&1 & echo $! > $W/$u.pid
done ;; esac'
mount -t tmpfs tmpfs /run
say_logs() { tail -n 15 "$W"/*.log; }
mkdir -p /srv/koval/db /srv/koval/artifacts /srv/koval/tmp /srv/koval/jobs
cat > /etc/koval/server.env <<ENV
KOVAL_BIND=127.0.0.1
KOVAL_PORT=$PORT
KOVAL_DB=/srv/koval/db/koval.db
KOVAL_ARTIFACTS_DIR=/srv/koval/artifacts
KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval
KOVAL_ROLE_MAP=/etc/koval/roles.json
KOVAL_SANDBOX=firecracker
KOVAL_FC_JOBS_DIR=/srv/koval/jobs
ENV
chmod 0640 /etc/koval/server.env   # root's command takes no settings that others can write
R=$REPO/deploy/setup-lib/root.sh
"$R" roles http://127.0.0.1:1/realms/koval koval-api koval-cli koval-panel
"$REPO/deploy/systemd/install-service.sh" "$W/server" > "$W/install.log" 2>&1 || { say_logs; exit 1; }
check "the server takes the role file of the wizard" "systemctl is-active koval.service"
"$R" roles-admin 1234-abcd me@example.org > "$W/roles.log" 2>&1 || true
check "a first administrator, checked by the server itself" "grep -q 1234-abcd /etc/koval/roles.json"

echo the-secret-of-the-client | "$R" panel-secret client-secret
"$REPO/deploy/systemd/install-panel.sh" "$W/koval-panel" "$W/oxiterm-cli" > "$W/panel.log" 2>&1 || { say_logs; exit 1; }
check "the panel is installed and answers with the rules of its pages" "grep -q 'The panel answers' $W/panel.log"
check "koval-panel refuses whoever does not know the shared secret" "[ \$(curl -s -o /dev/null -w '%{http_code}' -d '{}' http://127.0.0.1:8092/events) = 401 ]"
check "... and takes the one of its credential" "[ \$(curl -s -o /dev/null -w '%{http_code}' -H \"Authorization: Bearer \$(cat /etc/koval/panel/app-token)\" -d '{}' http://127.0.0.1:8092/events) = 400 ]"
check "another name in the address is refused by the pages' live connection" "[ \$(curl -s -o /dev/null -w '%{http_code}' -H 'Host: evil.example' -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' -m 3 http://127.0.0.1:8081/ws) = 403 ]"
if grep -qaF koval-panel-key-v1 "$W/koval-panel" && grep -qaF koval-panel-key-v1 "$W/server"; then
    check "the panel's key: made, entered at the server, given to the service" "grep -q 'LoadCredential=panel-key:' /etc/systemd/system/koval-panel.service && ! grep -q panel-key /etc/systemd/system/koval-panel-web.service"
    check "... and root's record names it" "/usr/local/lib/koval/koval-server admin record 2>&1 | tee $W/record.log | grep -qi panel"
else echo "NOTE  these programs know no key of the panel: that step was not tried"; fi
: > "$W/calls"
"$REPO/deploy/systemd/install-panel.sh" "$W/koval-panel" "$W/oxiterm-cli" > "$W/again.log" 2>&1 || true
check "a second time: nothing changes, nobody is signed out" "grep -q 'nothing was changed' $W/again.log && ! grep -q restart $W/calls"

if [ -d "$W/release" ]; then
    IDS=$(python3 -I -c 'import json, sys; print(*[p["id"] for p in json.load(open(sys.argv[1]))["plugins"]])' "$W/release/release.json")
    rc=0; "$R" release "$W/release/release.json" "$W/release" $IDS > "$W/release.log" 2>&1 || rc=$?
    check "the plugins of the release are in use: $IDS" "[ $rc = 0 ] && grep -qx 'enabled=$IDS' /etc/koval/setup.state"
    set -- $IDS; /usr/local/lib/koval/koval-server admin plugin disable "$1" > /dev/null
    "$R" release "$W/release/release.json" "$W/release" $IDS > "$W/release2.log" 2>&1 || true
    check "one that was switched off stays off, and that is noted" "grep -q 'LEFT AS IT IS: $1' $W/release2.log && ! grep -E '^enabled=(.* )?$1( |$)' /etc/koval/setup.state"
fi
systemctl stop koval.service
[ -z "${VERBOSE:-}" ] && [ $FAILED = 0 ] || say_logs
[ $FAILED = 0 ] && echo "all good" || exit 1
