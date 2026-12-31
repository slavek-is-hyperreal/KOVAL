#!/bin/bash
# The upgrade and the way back with two REAL server programs, an older one and a newer one:
#   deploy/test-upgrade.sh <older koval-server> <newer koval-server>
# It needs no root and touches nothing: in a namespace of its own /etc/koval, /etc/systemd, /srv and /usr/local/lib are
# empty folders in memory, and systemctl is a stand-in that starts and stops the program there. No build runs.
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
if [ "${1:-}" != --inside ]; then
    [ $# -eq 2 ] && [ -x "$1" ] && [ -x "$2" ] || { sed -n '2,5s/^# \{0,1\}//p' "$0"; exit 2; }
    for d in /etc/systemd /srv /usr/local/lib /var/lib; do [ -d $d ] || { echo "no $d here"; exit 3; }; done
    W=$(mktemp -d); trap 'rm -r -- "$W"' EXIT
    cp -- "$1" "$W/old"; cp -- "$2" "$W/new"
    unshare --user --map-root-user --mount --pid --fork --mount-proc --net bash "$0" --inside "$W"
    exit
fi
. "$REPO/deploy/test-namespace.sh"
DB=/srv/koval/db/koval.db
facts() { python3 -I -c 'import sqlite3, sys
c = sqlite3.connect("file:%s?mode=ro" % sys.argv[1], uri=True)
print(c.execute("PRAGMA user_version").fetchone()[0], c.execute("SELECT count(*) FROM jobs").fetchone()[0], c.execute("PRAGMA integrity_check").fetchone()[0])' "$1"; }
job() { python3 -I -c 'import sqlite3, sys
c = sqlite3.connect(sys.argv[1], timeout=20); c.execute("PRAGMA foreign_keys = OFF")
info = c.execute("PRAGMA table_info(jobs)").fetchall()
fixed = {"status": "failed", "job_type": "standard"}
want = {i[1]: fixed[i[1]] if i[1] in fixed else 1 if "INT" in i[2].upper() else sys.argv[2] for i in info if (i[3] and i[4] is None) or i[5] or i[1] in fixed}
c.execute("INSERT INTO jobs (%s) VALUES (%s)" % (",".join(want), ",".join("?" * len(want))), list(want.values())); c.commit()' "$DB" "$1"; }

# ---- the older version as it stands on a server ----
mkdir -p /srv/koval/db /srv/koval/artifacts /srv/koval/tmp /srv/koval/jobs
cat > /etc/koval/server.env <<ENV
KOVAL_BIND=127.0.0.1
KOVAL_PORT=$PORT
KOVAL_DB=$DB
KOVAL_ARTIFACTS_DIR=/srv/koval/artifacts
KOVAL_AUTH_MODE=oidc
KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval
KOVAL_SANDBOX=firecracker
KOVAL_FC_JOBS_DIR=/srv/koval/jobs
MINE=1
ENV
cp "$W/old" /usr/local/lib/koval/koval-server
systemctl start koval.service || { tail "$W/server.log"; exit 1; }
job 11111111-1111-1111-1111-111111111111
read -r OLD_FORMAT OLD_JOBS _ <<< "$(facts $DB)"
echo "older: format $OLD_FORMAT, $OLD_JOBS job"

# ---- upgrade ----
"$REPO/deploy/systemd/install-service.sh" "$W/new" > "$W/upgrade.log" 2>&1 || { cat "$W/upgrade.log"; tail "$W/server.log"; exit 1; }
STAMP=$(sed -n 's/.*root.sh restore //p' "$W/upgrade.log")
read -r FORMAT JOBS GOOD <<< "$(facts $DB)"
echo "newer: format $FORMAT, copy $STAMP"
check "the newer server runs on the same data" "[ '$JOBS $GOOD' = '$OLD_JOBS ok' ] && systemctl is-active koval.service"
check "the database has changed its format" "[ $FORMAT != $OLD_FORMAT ]"
check "the copy is the older one, whole" "[ \"\$(facts /srv/koval/backup/$STAMP/koval.db)\" = '$OLD_FORMAT $OLD_JOBS ok' ]"
systemctl stop koval.service
cp "$W/old" /usr/local/lib/koval/koval-server
systemctl start koval.service && echo "note: the older program does start with the newer database" || echo "note: the older program does not start with the newer database"
systemctl stop koval.service; cp "$W/new" /usr/local/lib/koval/koval-server; systemctl start koval.service
: > "$W/calls"
"$REPO/deploy/systemd/install-service.sh" "$W/new" > "$W/again.log" 2>&1
check "a second time: nothing is stopped or changed" "grep -q 'nothing was changed' $W/again.log && ! grep -qE '^(stop|restart)' $W/calls"

# ---- back, forward, back and up again ----
job 22222222-2222-2222-2222-222222222222
read -r NEW_FORMAT NEW_JOBS _ <<< "$(facts $DB)"
back() { "$REPO/deploy/setup-lib/root.sh" restore "$1" > "$W/restore.log" 2>&1 || { cat "$W/restore.log"; tail "$W/server.log"; }; }
back "$STAMP"; AFTER=$(sed -n 's/.*root.sh restore \([^ ]*\) .*/\1/p' "$W/restore.log" | head -n 1)
check "back: the older program runs on its own database" "cmp -s $W/old /usr/local/lib/koval/koval-server && [ \"\$(facts $DB)\" = '$OLD_FORMAT $OLD_JOBS ok' ] && systemctl is-active koval.service"
back "$AFTER"
check "forward again: nothing of the newer one is lost" "cmp -s $W/new /usr/local/lib/koval/koval-server && [ \"\$(facts $DB)\" = '$NEW_FORMAT $NEW_JOBS ok' ] && systemctl is-active koval.service"
sleep 1; back "$STAMP"; sleep 1
"$REPO/deploy/systemd/install-service.sh" "$W/new" > "$W/upgrade2.log" 2>&1 || cat "$W/upgrade2.log"
check "back and upgraded once more, over the newer log and plugin folder" "[ \"\$(facts $DB)\" = '$FORMAT $OLD_JOBS ok' ] && systemctl is-active koval.service"
check "the log of events is whole" "( set -a; . /etc/koval/server.env; /usr/local/lib/koval/koval-server admin log check ) > $W/log.txt 2>&1"
[ -z "${VERBOSE:-}" ] || cat "$W/upgrade.log" "$W/restore.log" "$W/log.txt"

# ---- a disk that fills up while the copy is made: a real one of 40 MB ----
systemctl stop koval.service; cp "$W/old" /usr/local/lib/koval/koval-server
mkdir "$W/small"; mount -t tmpfs -o size=40m tmpfs "$W/small"
python3 -I -c 'import sqlite3, sys; c = sqlite3.connect(sys.argv[1]); c.execute("CREATE TABLE filler (x)"); c.execute("INSERT INTO filler VALUES (zeroblob(25000000))"); c.commit()' "$DB"
systemctl start koval.service || true
mkdir -p /srv/koval/backup; mount --bind "$W/small" /srv/koval/backup; dd if=/dev/zero of="$W/small/fill" bs=1M count=20 status=none
rc=0; "$REPO/deploy/systemd/install-service.sh" "$W/new" > "$W/full.log" 2>&1 || rc=$?
check "no room for the copy: the older server goes on, no half copy stays" "[ $rc != 0 ] && grep -q 'disk is full' $W/full.log && cmp -s $W/old /usr/local/lib/koval/koval-server && [ \"\$(ls $W/small)\" = fill ]"
systemctl stop koval.service
umount /srv/koval/backup "$W/small"
[ $FAILED = 0 ] && echo "all good" || { tail -n 20 "$W/server.log"; exit 1; }
