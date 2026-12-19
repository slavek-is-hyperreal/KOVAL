#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
# See scan-asm.py. Usage: scan-asm.sh src <path>... | bin <file> --cpu <cpu>|--chip <CHIP>
exec python3 -I "$(dirname "$(readlink -f "$0")")/scan-asm.py" "$@"
