#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# dpps-nan-order.sh <work directory>: exit 0 if vdpps returns its NaNs in the order the lowering follows (Ivy Bridge),
# 1 if this processor has another one, 2 if it cannot be asked. Env: CLANG; SDE (optional; SDE passes vdpps on to the
# processor, so the answer is the processor's in both cases).
set -u
$CLANG -O2 -mavx "$(dirname "$0")/dpps_nan_order.c" -o "$1/dpps_nan_order" 2> /dev/null || exit 2
if [ -n "${SDE:-}" ]; then got=$("$SDE" -hsw -- "$1/dpps_nan_order" 2> /dev/null); else got=$("$1/dpps_nan_order" 2> /dev/null); fi
[ -n "$got" ] || exit 2
[ "$got" = "${DPPS_NAN_ORDER:-221111111111222222222211}" ]
