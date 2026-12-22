#!/bin/bash
# Runs inside the build microVM for the C/C++ backend (started by
# guest-init.sh via /run/ctl/cmd). Same contract as guest-build-rust.sh: every
# input is a NUL-separated file on the read-only control disk, no value is
# ever parsed by a shell (no eval, no word splitting of inputs):
#   /run/ctl/env      KEY=VALUE\0...   environment (CC, CXX, CFLAGS, CXXFLAGS, LDFLAGS, ...)
#   /run/ctl/args     system\0arg\0... system is one of: cmake, autotools, make;
#                     the args are extra -D definitions for the cmake configure
#                     step only (the host refuses them for other systems)
#   /run/ctl/collect  mode\0name\0...  mode "single" (installed bin/<name>) or "multi"
# The project is at /run/in/src (read-write copy), server files at /run/in/meta.
# The build tree is /run/in/build, the install staging tree /run/in/stage.
# There is no network and no fetch phase: dependencies must be in the source.
# Only executables from <stage>/usr/bin are copied to $OUT.
# With KOVAL_SWAROG=1 (set by the host, never by koval.toml) CC/CXX are the
# image's SWARog wrappers; the pass writes one JSON report per module, and
# the reports are returned in $OUT/.koval-swarog/ (not part of the artifact;
# the host treats them as claims and scans the binaries itself).
set -euo pipefail

for f in /etc/profile.d/*.sh; do [ -r "$f" ] && . "$f"; done
while IFS= read -r -d '' kv; do export "$kv"; done < /run/ctl/env
mapfile -d '' ARGS < /run/ctl/args
mapfile -d '' COLLECT < /run/ctl/collect

system=${ARGS[0]:-}
if [ "$system" != cmake ] && [ "${#ARGS[@]}" -gt 1 ]; then
    echo "extra arguments are only supported for cmake" >&2; exit 2
fi
mode=${COLLECT[0]:-}
name=${COLLECT[1]:-}

SRC=/run/in/src
BUILD=/run/in/build
STAGE=/run/in/stage
PREFIX=/usr
export CC=${CC:-gcc} CXX=${CXX:-g++}
JOBS=$(nproc)
mkdir -p "$BUILD" "$STAGE"
if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    for w in /usr/lib/koval/swarog/bin/cc /usr/lib/koval/swarog/bin/c++ /usr/lib/koval/swarog/SWARogLower-llvm19.so; do
        [ -e "$w" ] || { echo "swarog: $w is missing from the build image" >&2; exit 4; }
    done
    export SWAROG_REPORT=/run/in/swarog-report
    mkdir -p "$SWAROG_REPORT"
    echo "swarog: building with $CC / $CXX, target ${SWAROG_TARGET_CPU:-} ${SWAROG_TARGET_FEATURES:-}, allow '${SWAROG_ALLOW:-}'"
fi
: > /run/in/.koval-start

case "$system" in
cmake)
    gen="Unix Makefiles"
    command -v ninja >/dev/null 2>&1 && gen=Ninja
    # Koval's own definitions come first; the validated extra ones are passed
    # as separate words and never contain CMAKE_* variables.
    cmake -S "$SRC" -B "$BUILD" -G "$gen" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX" "${ARGS[@]:1}"
    cmake --build "$BUILD" --parallel "$JOBS"
    DESTDIR="$STAGE" cmake --install "$BUILD"
    ;;
autotools)
    # The configure script is untrusted code; the prefix and the build
    # directory are ours, not the project's.
    cd "$BUILD"
    "$SRC/configure" --prefix="$PREFIX"
    make -j "$JOBS"
    make install DESTDIR="$STAGE"
    ;;
make)
    # Plain Makefiles build in the (disposable) source copy. In SWARog mode the
    # compilers are also given on the command line, where they override a
    # Makefile's own `CC = gcc` (the environment would not).
    cd "$SRC"
    MAKEVARS=()
    [ "${KOVAL_SWAROG:-}" = 1 ] && MAKEVARS=("CC=$CC" "CXX=$CXX")
    # Koval's own link flags (rules, link layer, PGO) must reach the link even
    # when the Makefile assigns LDFLAGS, so they are given on the command line.
    # That replaces the Makefile's value, so the value is read first (with no
    # LDFLAGS in the environment) and kept in front of Koval's flags.
    if [ -n "${KOVAL_LDFLAGS:-}" ]; then
        P=/run/in/.koval-ldflags
        rm -f "$P".origin "$P".flavor "$P".value
        ldflags=${KOVAL_LDFLAGS//\$/\$\$}
        # Single quotes: the functions are make's, not the shell's.
        probe='koval-ldflags-probe: ; @: $(file >'$P'.origin,$(origin LDFLAGS))$(file >'$P'.flavor,$(flavor LDFLAGS))$(file >'$P'.value,$(value LDFLAGS))'
        if env -u LDFLAGS make -s --no-print-directory "${MAKEVARS[@]}" --eval="$probe" koval-ldflags-probe >/dev/null && [ -f "$P".value ]; then
            project=$(<"$P".value)
            project=${project//$'\n'/ }
            # A simple (:=) value is already expanded: keep its dollar signs.
            [ "$(<"$P".flavor)" = simple ] && project=${project//\$/\$\$}
            # `override LDFLAGS += ...` appends to the command line by itself.
            [ "$(<"$P".origin)" = override ] && project=
            MAKEVARS+=("LDFLAGS=${project:+$project }$ldflags")
        else
            echo "koval: warning: cannot read the Makefile's LDFLAGS; Koval's link flags are only in the environment"
        fi
    fi
    make -j "$JOBS" "${MAKEVARS[@]}"
    if make -n install "${MAKEVARS[@]}" >/dev/null 2>&1; then
        make install DESTDIR="$STAGE" prefix="$PREFIX" PREFIX="$PREFIX" "${MAKEVARS[@]}"
    else
        # No install target: take executables the build just produced in the root.
        mkdir -p "$STAGE$PREFIX/bin"
        n=0
        for f in "$SRC"/*; do
            [ -f "$f" ] && [ ! -L "$f" ] && [ -x "$f" ] && [ "$f" -nt /run/in/.koval-start ] || continue
            cp -- "$f" "$STAGE$PREFIX/bin/"; n=$((n + 1))
        done
        [ "$n" -gt 0 ] || { echo "make built nothing executable and has no install target" >&2; exit 3; }
    fi
    ;;
*)
    echo "unknown build system: $system" >&2; exit 2
    ;;
esac

bindir="$STAGE$PREFIX/bin"
case "$mode" in
single)
    case "$name" in */*|.*|'') echo "invalid binary name" >&2; exit 2 ;; esac
    f="$bindir/$name"
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "binary not found: bin/$name" >&2; exit 3; }
    cp -- "$f" "$OUT/"
    ;;
multi)
    n=0
    for f in "$bindir"/*; do
        [ -f "$f" ] && [ ! -L "$f" ] && [ -x "$f" ] || continue
        cp -- "$f" "$OUT/"; n=$((n + 1))
    done
    [ "$n" -gt 0 ] || { echo "build succeeded but no executables were installed to bin/" >&2; exit 3; }
    ;;
*)
    echo "unknown collect mode: $mode" >&2; exit 2
    ;;
esac

if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    mkdir -p "$OUT/.koval-swarog"
    n=0
    for f in "$SWAROG_REPORT"/*.json; do
        [ -f "$f" ] || continue
        cp -- "$f" "$OUT/.koval-swarog/"; n=$((n + 1))
    done
    echo "swarog: $n module report(s)"
fi
