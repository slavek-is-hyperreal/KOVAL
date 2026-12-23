#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# dpps-nan-order.sh <work directory>: exit 0 if vdpps of this processor returns the NaNs the lowering follows (Ivy
# Bridge), 1 if it returns others, 2 if it cannot be asked. Intel does not document which NaN comes back and processors
# differ, some only for a part of the immediates or with several NaNs, so this compares every case of the test
# (dp_ps256_nan of sse3avx_equiv.c: all 256 immediates, 7 MXCSR modes) with the value an Ivy Bridge returns.
# Env: CLANG; SDE (optional; it passes vdpps on to the processor, so the answer is the processor's in both cases);
# DPPS_NAN_REFERENCE (another expected value, to try the other path on a processor that matches).
set -u
$CLANG -O2 -mavx "$(dirname "$0")/sse3avx_equiv.c" -o "$1/dpps_nan_order" 2> /dev/null || exit 2
if [ -n "${SDE:-}" ]; then got=$("$SDE" -hsw -- "$1/dpps_nan_order" 2> /dev/null); else got=$("$1/dpps_nan_order" 2> /dev/null); fi
got=$(sed -n 's/^dp_ps256_nan //p' <<<"$got")
[ -n "$got" ] || exit 2
[ "$got" = "${DPPS_NAN_REFERENCE:-11bcfc60e1758468}" ]
