#!/bin/bash
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
#
# Stands in for the 32-bit Intel SDE (SDE32), which does not run on AMD processors: the program runs on the processor
# itself. That it holds only instructions of its target is what check-isa proves.
while [ $# -gt 0 ] && [ "$1" != -- ]; do shift; done
shift
exec "$@"
