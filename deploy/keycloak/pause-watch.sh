#!/bin/bash
# Freezes Keycloak while the host runs timing measurements, so an idle JVM
# (GC threads, timers) does not disturb them. `pause` freezes the container's
# cgroup (zero CPU) and resumes instantly, without a JVM restart.
#   KOVAL_PAUSE_LOCK   lock file held by the measurement harness (required)
#   KOVAL_PAUSE_FLAG   optional file whose presence also means "measuring"
#   KOVAL_PAUSE_EVERY  poll interval in seconds (default 30)
set -u
: "${KOVAL_PAUSE_LOCK:?set KOVAL_PAUSE_LOCK}"
: "${KOVAL_DATA_DIR:?set KOVAL_DATA_DIR}"
export KOVAL_DATA_DIR
here=$(cd "$(dirname "$0")" && pwd)
dc() { docker compose -f "$here/compose.yaml" "$@"; }
state=""
while :; do
  busy=0
  flock -n -s "$KOVAL_PAUSE_LOCK" true || busy=1  # only an exclusive holder (a measurement) counts
  [ -n "${KOVAL_PAUSE_FLAG:-}" ] && [ -e "$KOVAL_PAUSE_FLAG" ] && busy=1
  if [ "$busy" = 1 ] && [ "$state" != paused ]; then
    dc pause >/dev/null 2>&1 && state=paused && echo "$(date +%T) paused"
  elif [ "$busy" = 0 ] && [ "$state" != running ]; then
    dc unpause >/dev/null 2>&1; state=running; echo "$(date +%T) running"
  fi
  sleep "${KOVAL_PAUSE_EVERY:-30}"
done
