# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Mutations for half and bfloat on 32-bit targets without SSE2 (pentium3, -m32).
# Mutations 301-308 edit helpers/src/{half,bf16}.rs via build_mutant; 309-312 use
# -swarog-debug-half-nosse2-mutation. Sourced by run-mutation.sh.
if ! { $CLANG -m32 -c "$HERE/start32.s" -o hn.start32.o 2> /dev/null && [ -f /usr/lib32/libc.so.6 ]; }; then
  echo "== mutations 301-312 SKIPPED (no 32-bit C library)"
else
  hn_run() { # <plugin> [extra -mllvm flags...]
    local p=$1; shift
    SWAROG_TARGET_CPU=pentium3 $CLANG -m32 -DSWAROG_NOLIBC -w -O2 -fno-math-errno -mf16c -DDIRECT_HALF -Xclang -ffloat16-excess-precision=none \
      -fpass-plugin="$p" -Xclang -load -Xclang "$p" "$@" -c "$HERE/half_nosse2_ref.c" -o hn.o 2> hn.err || return 2
    ld -m elf_i386 -dynamic-linker /lib32/ld-linux.so.2 hn.o hn.start32.o \
      /usr/lib32/libc.so.6 /usr/lib32/libm.so.6 /usr/lib32/libgcc_s.so.1 -o hn.x 2>> hn.err || return 2
    timeout 120 ./hn.x quick > hn.out 2>&1
  }
  hn_said() { # right after hn_run: only a wrong result detects a mutation, not a build that failed
    case $? in 1) echo "detected ($1): $(head -1 hn.out)" ;; 0) echo "MUTATION NOT DETECTED ($1)"; fail=1 ;;
      *) echo "mutation $1 FAILED to build or run: $(head -c 200 hn.err)"; fail=1 ;; esac
  }
  hn_helper_mut() { # <id> <file> <sed expr> <desc>
    echo "== mutation $1: $4"
    if ! hn_run "$PLUGIN"; then echo "control FAILED"; tail -5 hn.err hn.out; fail=1; return; fi
    if build_mutant "hn$1" "$2" "$3"; then
      hn_run "$MUTANT"; hn_said "$1"
    fi
  }
  hn_ir_mut() { # <id> <desc>
    echo "== mutation $1: $2"
    if ! hn_run "$PLUGIN"; then echo "control FAILED"; tail -5 hn.err hn.out; fail=1; return; fi
    hn_run "$PLUGIN" -mllvm "-swarog-debug-half-nosse2-mutation=$1"; hn_said "$1"
  }
  # Rust helper mutations (helpers/src/half.rs and helpers/src/bf16.rs)
  hn_helper_mut 301 helpers/src/half.rs 's/let up = (rem > half) || ((rem == half) && (sticky || ((q & 1) != 0)));/let up = rem >= half;/' \
    "half rounding: ties away from zero instead of ties to even"
  hn_helper_mut 302 helpers/src/half.rs 's/let gt_half = (m > (1u64 << 63)) || sticky;/let gt_half = m >= (1u64 << 63);/' \
    "half subnormal boundary 2^-25 rounds exact tie up"
  hn_helper_mut 303 helpers/src/half.rs 's/let sh = if (lz & 1) == (ea & 1) { lz } else { lz - 1 };/let sh = lz;/' \
    "half sqrt ignores exponent parity"
  hn_helper_mut 304 helpers/src/half.rs 's/sign | 0x7E00 | ((frac >> 42) as u16)/sign | 0x7C00 | ((frac >> 42) as u16)/' \
    "double to half does not quiet signalling NaN"
  hn_helper_mut 305 helpers/src/half.rs 's/if inf_c && sp != sc {/if inf_c \&\& sp == sc {/' \
    "half fma inf-inf invalid condition inverted"
  hn_helper_mut 306 helpers/src/half.rs 's/return sa & sb;/return 0;/' \
    "half add exact zero loses -0 + -0 sign"
  hn_helper_mut 307 helpers/src/half.rs 's/if exp == 14 && frac != 0 {/if exp == 14 {/' \
    "half roundeven rounds 0.5 up to 1.0"
  hn_helper_mut 308 helpers/src/bf16.rs 's/bits.wrapping_add(0x7FFF + lsb)/bits.wrapping_add(0x8000)/' \
    "bfloat from f32 rounds ties away from zero"
  # C++ IR lowering mutations (lib/lower/half_nosse2.inc)
  hn_ir_mut 309 "sign ops (fneg/fabs/copysign) quieten signalling NaN"
  hn_ir_mut 310 "minimum/maximum drop NaN instead of propagating"
  hn_ir_mut 311 "min/max treat -0.0 and +0.0 as equal"
  hn_ir_mut 312 "sub flips sign of NaN operand b before checking NaN"
fi
