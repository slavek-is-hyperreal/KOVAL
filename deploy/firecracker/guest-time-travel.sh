#!/bin/bash
# Time-travel test (koval.toml [time_travel]). Runs inside the build microVM
# after a successful build script (started by guest-init.sh via /run/ctl/cmd).
# Inputs are NUL-separated files on the read-only control disk, written by the
# host from validated values; no value is ever parsed by a shell:
#   /run/ctl/tt-spec  timeout\0epoch\0epoch\0...   seconds per run, instants
#   /run/ctl/tt-run   name\0arg\0...               a program in $OUT, its arguments
# The program runs once at the real time (index 0, the baseline) and once per
# instant with CLOCK_REALTIME set to it (date -u -s @N), each in its own empty
# working directory outside $OUT, stdin from /dev/null, under `timeout`.
# One line per run goes to $OUT/.koval-time-travel/results:
#   "<index> <exit status>"  or  "<index> clock-error"
# The host parses the file strictly and decides. This script never changes the
# build's exit status: it always exits 0 (a missing or short result file is
# the host's error).
set -uo pipefail

log() { echo "time-travel: $*"; }
mapfile -d '' SPEC < /run/ctl/tt-spec
mapfile -d '' RUN < /run/ctl/tt-run
T=${SPEC[0]:-}
if ! [[ $T =~ ^[0-9]{1,3}$ ]] || [ "$T" -lt 1 ]; then log "invalid timeout"; exit 0; fi
name=${RUN[0]:-}
case "$name" in */*|.*|'') log "invalid program name"; exit 0 ;; esac
src="$OUT/$name"
if [ ! -f "$src" ] || [ -L "$src" ]; then log "$name is not among the programs the build returned"; exit 0; fi
for ((k = 1; k < ${#SPEC[@]}; k++)); do
    if ! [[ ${SPEC[$k]} =~ ^[0-9]{1,11}$ ]]; then log "invalid instant"; exit 0; fi
done

TT=/run/in/koval-time-travel
mkdir -p "$TT/bin"
# A private copy: the runs cannot modify the returned artifact.
cp -- "$src" "$TT/bin/$name" && chmod 0755 "$TT/bin/$name" || { log "cannot copy $name"; exit 0; }
# The program's own shared libraries, with the links the host will make.
if [ -d "$OUT/lib" ]; then
    cp -a -- "$OUT/lib" "$TT/lib"
    if [ -f "$OUT/.koval-links" ]; then
        while IFS= read -r -d '' path && IFS= read -r -d '' to; do
            case "$path" in lib/*) mkdir -p "$TT/${path%/*}" && ln -sfn -- "$to" "$TT/$path" ;; esac
        done < "$OUT/.koval-links"
    fi
    export LD_LIBRARY_PATH="$TT/lib"
fi
R="$OUT/.koval-time-travel"
mkdir -p "$R"
: > "$R/results"

real0=$(date +%s)
up0=$(cut -d. -f1 /proc/uptime)

run_one() { # $1 index, $2 description
    local i=$1 w="$TT/work-$1" rc
    mkdir -p "$w"
    log "run $i ($2), clock $(date -u +%Y-%m-%dT%H:%M:%SZ): $name ${RUN[*]:1}"
    (cd "$w" && exec timeout -k 5 "$T" "$TT/bin/$name" "${RUN[@]:1}") < /dev/null > "$TT/out-$i" 2>&1
    rc=$?
    head -c 65536 "$TT/out-$i"
    echo
    log "run $i exit status $rc"
    echo "$i $rc" >> "$R/results"
}

run_one 0 "real time"
for ((k = 1; k < ${#SPEC[@]}; k++)); do
    e=${SPEC[$k]}
    at=$(date -u -d "@$e" +%Y-%m-%dT%H:%M:%SZ)
    if date -u -s "@$e" > /dev/null && now=$(date +%s) && [ "$now" -ge "$e" ] && [ "$now" -lt $((e + 5)) ]; then
        run_one "$k" "clock set to $at"
    else
        log "could not set the clock to $at"
        echo "$k clock-error" >> "$R/results"
    fi
done

# Back to the real time (plus the time spent here) before the output is written.
up1=$(cut -d. -f1 /proc/uptime)
date -u -s "@$((real0 + up1 - up0))" > /dev/null || log "could not restore the clock"
exit 0
