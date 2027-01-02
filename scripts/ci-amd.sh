#!/bin/bash
# One part of the tests on a real AMD processor (the caller has already seen AuthenticAMD): ci-amd.sh PART
#   swarog18 | swarog23   build the plugin, ctest without SDE (the processor itself is the oracle)
#   mutations             the SWARog mutation groups on AMD without SDE, one after another
#   rust                  cargo test --workspace
#   vm                    KVM on AMD (SVM): two VM test groups
set -euo pipefail
cd "$(dirname "$0")/.."
SWAROG=plugins/swarog
grep -q AuthenticAMD /proc/cpuinfo || { echo "this is not an AMD processor" >&2; exit 1; }

plugin() {   # plugin 18|23
    sudo apt-get update -q
    sudo apt-get install -y -q --no-install-recommends cmake g++ make python3 binutils zstd xz-utils gcc-multilib
    local rust llvm_dir
    if [ "$1" = 18 ]; then
        sudo apt-get install -y -q --no-install-recommends llvm-18-dev clang-18 llvm-18-tools
        llvm_dir=/usr/lib/llvm-18/lib/cmake/llvm; rust=1.81.0
    else
        # the same pin as the matrix of swarog.yml
        local url=https://github.com/llvm/llvm-project/releases/download/llvmorg-23.1.8/LLVM-23.1.8-Linux-X64.tar.zst
        curl -fsSL --retry 3 -o "$RUNNER_TEMP/llvm.tar" "$url"
        echo "d14d3b1a4aa77813d489e79ea27c9dd8f9d560f6be416ece307dffaf8e3a4c0b  $RUNNER_TEMP/llvm.tar" | sha256sum -c -
        mkdir "$RUNNER_TEMP/llvm"
        zstd -dc --long=31 "$RUNNER_TEMP/llvm.tar" | tar -x -f - -C "$RUNNER_TEMP/llvm" --strip-components=1
        rm "$RUNNER_TEMP/llvm.tar"
        llvm_dir=$RUNNER_TEMP/llvm/lib/cmake/llvm; rust=1.101.0
    fi
    rustup toolchain install "$rust" --profile minimal
    cmake -S "$SWAROG" -B "$SWAROG/build" -DCMAKE_BUILD_TYPE=Release -DLLVM_DIR="$llvm_dir" \
        -DSWAROG_HELPER_RUSTC="$(rustup which --toolchain "$rust" rustc)"
    cmake --build "$SWAROG/build" -j"$(nproc)"
    export PLUGIN=$PWD/$SWAROG/build/SWARogLower-llvm$1.so LLVM_BIN=${llvm_dir%/lib/cmake/llvm}/bin LLVM_MAJOR=$1
}

case ${1:?usage: ci-amd.sh PART} in
    swarog18 | swarog23)
        plugin "${1#swarog}"
        SDE="" ctest --test-dir "$SWAROG/build" --output-on-failure -j2 ;;
    mutations)
        plugin 23
        unset SDE; export TMPDIR=$RUNNER_TEMP WORK=$RUNNER_TEMP/m; ran=0; failed=0
        for g in sse3avx wide512 intext float512 mem512 bf16 fp16a fp16b amx asm inline badactor; do
            [ -f "$SWAROG/test/groups/$g-mutation.sh" ] || continue
            ran=$((ran + 1))
            out=$( HERE=$PWD/$SWAROG/test ROOT=$PWD/$SWAROG bash -c 'set -u; . "$HERE/llvm-env.sh"; llvm_env_check || exit 2
                    mkdir -p "$WORK/$1"; cd "$WORK/$1"; fail=0; . "$HERE/groups/$1-mutation.sh"; echo "$1 fail=$fail"' _ "$g" 2>&1 ) || failed=1
            printf '%s\n' "$out" | grep -E "fail=|FAILED|NOT DETECTED|control|^note" || true
            printf '%s\n' "$out" | grep -qx "$g fail=0" || failed=1
        done
        [ "$ran" -gt 0 ] && [ "$failed" = 0 ] ;;
    rust)
        sudo apt-get update -q; sudo apt-get install -y -q --no-install-recommends bubblewrap
        sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0
        rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal -c llvm-tools
        cargo test --workspace --locked --no-fail-fast ;;
    vm)
        rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal -c llvm-tools
        python3 -I scripts/ci-vm-tests.py run sandbox
        python3 -I scripts/ci-vm-tests.py run c ;;
    *) echo "unknown part $1" >&2; exit 2 ;;
esac
