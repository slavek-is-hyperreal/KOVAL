#!/bin/bash
# Runs inside the build microVM (started by guest-init.sh via /run/ctl/cmd).
# All inputs come from the read-only control disk as NUL-separated files, so
# no value is ever parsed by a shell:
#   /run/ctl/env      KEY=VALUE\0...   environment for cargo
#   /run/ctl/args     arg\0...         cargo arguments
#   /run/ctl/collect  mode\0name\0target\0   which artifacts to return
# The project is at /run/in/src, vendored dependencies at /run/in/vendor and
# server-provided files (hardware.json, merged.profdata) at /run/in/meta.
# Artifacts are copied to $OUT, the only data that leaves the VM.
set -euo pipefail

for f in /etc/profile.d/*.sh; do [ -r "$f" ] && . "$f"; done
while IFS= read -r -d '' kv; do export "$kv"; done < /run/ctl/env
mapfile -d '' ARGS < /run/ctl/args
mapfile -d '' COLLECT < /run/ctl/collect

export CARGO_HOME=/run/in/cargo-home
mkdir -p "$CARGO_HOME"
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
