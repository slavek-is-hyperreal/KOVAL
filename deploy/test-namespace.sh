# Read by test-upgrade.sh and test-panel.sh, inside a namespace of their own (unshare --user --map-root-user --mount --pid
# --net): /etc, /srv, /usr/local/lib and /var/lib are empty folders in memory, and systemctl is a stand-in that starts and
# stops the real programs. Nothing of the computer is touched. Whose a file is cannot be tried: there is one user in here.
W=$2; PORT=18090; FAILED=0
check() { if eval "$2"; then echo "PASS  $1"; else echo "FAIL  $1"; FAILED=1; fi; }
ip link set lo up 2>/dev/null || true
# /etc is covered as a whole by a copy, because /etc/koval may not exist here
mkdir "$W/etc"; cp -a /etc/passwd /etc/group /etc/nsswitch.conf /etc/hosts "$W/etc/" 2>/dev/null || true
cp -a /etc/ld.so.cache /etc/ld.so.conf "$W/etc/" 2>/dev/null || true; cp -aL /etc/alternatives "$W/etc/" 2>/dev/null || true
mount --bind "$W/etc" /etc; mkdir -p /etc/koval /etc/systemd/system
for d in /srv /usr/local/lib /var/lib; do mount -t tmpfs tmpfs $d; done
mkdir -p "$W/bin" /usr/local/lib/koval /srv/koval
stand_in() { printf '#!/bin/bash\n%s\n' "$2" > "$W/bin/$1"; chmod +x "$W/bin/$1"; }
# one user only in here: whose a file is cannot be tried
stand_in install 'a=(); while [ $# -gt 0 ]; do case $1 in -o|-g) shift 2 ;; *) a+=("$1"); shift ;; esac; done; exec /usr/bin/install "${a[@]}"'
stand_in chown 'exit 0'; stand_in useradd 'exit 0'; stand_in id '[ "$1" != -u ] || echo 0'
stand_in runuser 'shift 3; exec "$@"'
stand_in systemctl 'W='"$W"'
stop() { [ -s $W/pid ] || return 0; kill "$(cat $W/pid)" 2>/dev/null; while kill -0 "$(cat $W/pid)" 2>/dev/null; do sleep 0.1; done; : > $W/pid; }
start() { ( set -a; . /etc/koval/server.env; set +a; cd /srv/koval; exec setsid /usr/local/lib/koval/koval-server >> $W/server.log 2>&1 < /dev/null ) & echo $! > $W/pid
    for i in $(seq 100); do kill -0 "$(cat $W/pid)" 2>/dev/null || return 1; curl -sf http://127.0.0.1:'$PORT'/auth/config >/dev/null && return 0; sleep 0.1; done; return 1; }
echo "$*" >> $W/calls
case "$*" in *koval-panel*) exec $W/bin/panel-services "$1" ;; esac
case "$1 ${*: -1}" in "stop koval.service") stop ;; "start koval.service") start ;; "restart koval.service") stop; start ;;
    "is-active koval.service") [ -s $W/pid ] && kill -0 "$(cat $W/pid)" 2>/dev/null ;; esac'
export PATH=$W/bin:/usr/sbin:/usr/bin:/sbin:/bin LANG=C.UTF-8
