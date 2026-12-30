#!/bin/bash
# Runs inside the build microVM (started by guest-init.sh via /run/ctl/cmd, or
# as /koval/build.sh by the plugin's own program, which puts the same files into
# the folder KOVAL_CTL).
# All inputs are NUL-separated files, by default on the read-only control disk,
# so no value is ever parsed by a shell:
#   /run/ctl/env      KEY=VALUE\0...   environment for cargo
#   /run/ctl/args     arg\0...         cargo arguments
#   /run/ctl/collect  mode\0name\0target\0   which artifacts to return
# The project is at /run/in/src, vendored dependencies at /run/in/vendor and
# server-provided files (hardware.json, merged.profdata) at /run/in/meta.
# Artifacts are copied to $OUT, the only data that leaves the VM.
# With KOVAL_SWAROG=1 (set by the host, never by koval.toml) cargo runs the
# image's RUSTC_WRAPPER, which loads the SWARog plugin for target crates and
# reads its settings from /run/ctl/env itself. The pass writes one JSON report
# per module; they are returned in $OUT/.koval-swarog/ (not part of the
# artifact; the host treats them as claims and scans the binaries itself).
# An "as" that replaces missing instructions is then first on PATH: gcc finds
# it there when a build script compiles .s, .S or C files (the cc crate does).
set -euo pipefail

CTL=${KOVAL_CTL:-/run/ctl}
for f in /etc/profile.d/*.sh; do [ -r "$f" ] && . "$f"; done
while IFS= read -r -d '' kv; do export "$kv"; done < "$CTL/env"
mapfile -d '' ARGS < "$CTL/args"
mapfile -d '' COLLECT < "$CTL/collect"

export CARGO_HOME=/run/in/cargo-home
mkdir -p "$CARGO_HOME"
if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    SW=/usr/lib/koval/swarog
    for w in "$SW/bin/swarog-rustc" "$SW/SWARogLower-rustc.so"; do
        [ -e "$w" ] || { echo "swarog: $w is missing from the build image" >&2; exit 4; }
    done
    # These variables take precedence over every .cargo/config.toml of the
    # project (build.rustc, build.rustc-wrapper, build.rustc-workspace-wrapper);
    # the wrapper refuses to run anything but the image's rustc.
    RUSTC=$(command -v rustc)
    export RUSTC RUSTC_WRAPPER="$SW/bin/swarog-rustc" RUSTC_WORKSPACE_WRAPPER=
    # The pass's settings are not part of rustc's incremental hash.
    export CARGO_INCREMENTAL=0
    if [ -e "$SW/as/as" ]; then
        export PATH="$SW/as:$PATH"
    else
        echo "swarog: this build image has no swarog-as: assembly files are not changed" >&2
    fi
    mkdir -p /run/in/swarog-report
    echo "koval: building with SWARog, target ${SWAROG_TARGET_CPU:-} ${SWAROG_TARGET_FEATURES:-}, allow '${SWAROG_ALLOW:-}'"
fi
cd /run/in/src
cargo "${ARGS[@]}"

mode=${COLLECT[0]:-}
name=${COLLECT[1]:-}
target=${COLLECT[2]:-}
rel=target/release
[ -n "$target" ] && rel="target/$target/release"

case "$mode" in
single)
    f="$rel/$name"
    if [ "$target" = wasm32-unknown-unknown ] && [ -f "$rel/$name.wasm" ]; then f="$rel/$name.wasm"; fi
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "binary not found: $f" >&2; exit 3; }
    cp -- "$f" "$OUT/"
    ;;
multi)
    n=0
    for f in "$rel"/*; do
        [ -f "$f" ] && [ ! -L "$f" ] || continue
        b=$(basename -- "$f")
        case "$b" in .*|build) continue ;; esac
        if [ "$target" = wasm32-unknown-unknown ]; then
            case "$b" in *.wasm|*.js|*.wgsl) cp -- "$f" "$OUT/"; n=$((n + 1)); continue ;; esac
        fi
        case "$b" in *.*) continue ;; esac
        if [ -x "$f" ]; then cp -- "$f" "$OUT/"; n=$((n + 1)); fi
    done
    [ "$n" -gt 0 ] || { echo "build succeeded but no executable binaries found in $rel" >&2; exit 3; }
    ;;
*)
    echo "unknown collect mode: $mode" >&2; exit 2
    ;;
esac

if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    mkdir -p "$OUT/.koval-swarog"
    n=0
    for f in /run/in/swarog-report/*.json; do
        [ -f "$f" ] || continue
        cp -- "$f" "$OUT/.koval-swarog/"; n=$((n + 1))
    done
    echo "koval: $n SWARog module report(s)"
fi
