#!/bin/bash
# SWARog Ext, layer link (koval.toml [swarog_ext] link). Runs inside the build
# microVM (started by guest-init.sh via /run/ctl/cmd):
#   prepare  before the build script, before any code of the project runs:
#            compiles each replacement /run/ctl/xl-<i>.c to
#            /run/in/koval-ext/xl-<i>.o (the host already put the object and
#            -Wl,--wrap=<symbol> into LDFLAGS), then builds and runs the oracle
#            driver of every checked symbol and compares its output with the
#            server's reference results. A difference or a driver without a
#            result stops the job here (exit 6), before the build.
#   libs     after a successful build: which shared libraries of the returned
#            programs call a symbol of the rules themselves (those calls are
#            never redirected).
# Inputs are NUL-separated files on the read-only control disk, written by the
# host from validated values; no value is ever parsed by a shell:
#   /run/ctl/xl-rules    i\0...                 indexes of the replacing rules
#   /run/ctl/xl-checks   i\0symbol\0driver\0compare\0... oracle checks
#   /run/ctl/xl-cases-<driver>.expect          reference result of each case
#   /run/ctl/xl-symbols  symbol\0...            symbols of every enabled rule
#   /run/ctl/xl-<i>.c, xl-<i>-oracle.c, xl-cases-<driver>.bin
# Results go to $OUT/.koval-ext/ (never packed). They are claims: the host
# judges the oracle output itself and analyses the returned binaries.
#   oracle-<i>-<symbol>.txt, .status   the driver's output and exit status
#   driver-<i>-<symbol>                the driver (its __wrap_ code must be the binary's)
#   libs                               "<program>\t<library>\t<symbol>" lines
# prepare exits 5 when a replacement does not compile and 6 when an oracle does
# not pass; the server judges the outputs again, both after such a stop (for the
# error message) and after the build. libs always exits 0.
set -uo pipefail

for f in /etc/profile.d/*.sh; do [ -r "$f" ] && . "$f"; done
while IFS= read -r -d '' kv; do export "$kv"; done < /run/ctl/env
log() { echo "swarog-ext: $*"; }
CC=${CC:-gcc}
OBJ=/run/in/koval-ext
R="$OUT/.koval-ext"
mkdir -p "$OBJ" "$R"
sym_ok() { [[ $1 =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; }
idx_ok() { [[ $1 =~ ^[0-9]{1,2}$ ]]; }
# agrees <exact|sign|zero> <reference results> <driver output>: every case has
# two results, the library's and the replacement's, that both agree with the
# reference.
agrees() {
    awk -v mode="$1" '
        function sg(v) { return v > 0 ? 1 : v < 0 ? -1 : 0 }
        function ag(a, b) { return mode == "exact" ? a == b : mode == "sign" ? sg(a) == sg(b) : (a == 0) == (b == 0) }
        NR == FNR { want[FNR] = $1 + 0; n = FNR; next }
        {
            m = FNR
            if (NF != 2 || $1 !~ /^-?[0-9]+$/ || $2 !~ /^-?[0-9]+$/ || !ag(want[FNR], $1 + 0) || !ag(want[FNR], $2 + 0)) { bad = 1; exit }
        }
        END { exit (bad || m != n || n == 0) ? 1 : 0 }
    ' "$2" "$3" 2> /dev/null
}

case "${1:-}" in
prepare)
    mapfile -d '' RULES < /run/ctl/xl-rules
    mapfile -d '' CHECKS < /run/ctl/xl-checks
    for i in "${RULES[@]}"; do
        idx_ok "$i" || { log "invalid rule index"; exit 5; }
        # The project's CFLAGS are not used: the replacement is the rule's
        # code, built the same way for every project.
        if ! "$CC" -O2 -fPIC -fno-builtin -c "/run/ctl/xl-$i.c" -o "$OBJ/xl-$i.o"; then
            log "the replacement of rule $i does not compile with $CC"; exit 5
        fi
        log "rule $i: replacement compiled with $CC"
    done
    failed=0
    for ((k = 0; k + 3 < ${#CHECKS[@]}; k += 4)); do
        i=${CHECKS[k]} s=${CHECKS[k + 1]} d=${CHECKS[k + 2]} cmp=${CHECKS[k + 3]}
        if ! idx_ok "$i" || ! sym_ok "$s" || ! [[ $d =~ ^[a-z0-9]{1,16}$ ]] || ! [[ $cmp =~ ^(exact|sign|zero)$ ]]; then log "invalid check"; exit 5; fi
        st="$R/oracle-$i-$s.status"
        if "$CC" -O1 -fno-builtin -DKOVAL_X="$s" -DKOVAL_Y="__wrap_$s" "/run/ctl/xl-$i-oracle.c" "$OBJ/xl-$i.o" -o "$R/driver-$i-$s"; then
            timeout -k 5 120 "$R/driver-$i-$s" "/run/ctl/xl-cases-$d.bin" > "$R/oracle-$i-$s.txt" 2> /dev/null
            echo $? > "$st"
        else
            echo compile-error > "$st"
        fi
        log "oracle of $s (rule $i, driver $d): status $(cat "$st"), $(wc -l < "$R/oracle-$i-$s.txt" 2> /dev/null || echo 0) results"
        if [ "$(cat "$st")" != 0 ] || ! agrees "$cmp" "/run/ctl/xl-cases-$d.expect" "$R/oracle-$i-$s.txt"; then
            log "the oracle of $s (rule $i) did not pass: the build is not started"
            failed=1
        fi
    done
    [ "$failed" = 0 ] || exit 6
    ;;
libs)
    mapfile -d '' SYMS < /run/ctl/xl-symbols
    : > "$R/libs"
    # Programs and returned shared libraries.
    while IFS= read -r -d '' f; do
        while IFS= read -r lib; do
            [ -f "$lib" ] || continue
            undef=$(nm -D --undefined-only -j "$lib" 2> /dev/null | sed 's/@.*//')
            for s in "${SYMS[@]}"; do
                sym_ok "$s" || continue
                grep -qx -- "$s" <<< "$undef" && printf '%s\t%s\t%s\n' "${f#"$OUT"/}" "${lib##*/}" "$s" >> "$R/libs"
            done
        done < <(ldd "$f" 2> /dev/null | awk '$2 == "=>" && substr($3, 1, 1) == "/" { print $3 }')
    done < <(find "$OUT" -name '.koval*' -prune -o -type f \( -perm -u+x -o -name '*.so' -o -name '*.so.*' \) -print0)
    log "$(wc -l < "$R/libs") library use(s) of the rules' symbols"
    ;;
*)
    log "unknown phase"; exit 5
    ;;
esac
exit 0
