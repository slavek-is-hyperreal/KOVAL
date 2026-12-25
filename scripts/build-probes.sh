#!/usr/bin/env bash
# Builds the four probe binaries that the server hands out (core/server/src/assets/probe_*) and records what they
# were built from in core/server/src/assets/probes.json. Static musl builds, linked with the linker that comes with
# Rust: no C cross compiler, no root, no container. Needs rustup and network access the first time.
#
# Environment (all optional):
#   RUST_VERSION       toolchain (default 1.101.0, the one of .github/workflows/rust.yml)
#   PROBE_WORK         directory for the toolchain and the build (default <repo>/build/probes)
#   PROBE_RUSTUP_HOME  where the toolchain is installed (default $PROBE_WORK/rustup)
set -euo pipefail
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
RUST_VERSION=${RUST_VERSION:-1.101.0}
WORK=${PROBE_WORK:-$REPO/build/probes}
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export RUSTUP_HOME=${PROBE_RUSTUP_HOME:-$WORK/rustup}
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}

# name in core/server/src/assets : Rust target
BUILDS="x86_64:x86_64-unknown-linux-musl i686:i686-unknown-linux-musl
        aarch64:aarch64-unknown-linux-musl armv6:arm-unknown-linux-musleabihf"

# The recorded commit must be the source that is built.
python3 -I "$REPO/scripts/check-probes.py" --require-committed

targets=()
for b in $BUILDS; do targets+=(-t "${b#*:}"); done
rustup toolchain install "$RUST_VERSION" --profile minimal --no-self-update "${targets[@]}"

# No paths of this machine in the binaries, and the same source gives the same bytes.
export RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static \
--remap-path-prefix=$REPO=/koval --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$RUSTUP_HOME=/rustup"
export CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_INCREMENTAL=0

built=()
for b in $BUILDS; do
    name=${b%%:*} target=${b#*:}
    cargo "+$RUST_VERSION" build --locked --release -p probe --target "$target" \
        --manifest-path "$REPO/Cargo.toml" --target-dir "$WORK/target"
    install -m 755 "$WORK/target/$target/release/probe" "$REPO/core/server/src/assets/probe_$name"
    built+=("$name")
done

python3 -I "$REPO/scripts/check-probes.py" --record "$(cargo "+$RUST_VERSION" --version)" "${built[@]}"
