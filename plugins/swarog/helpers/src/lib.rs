// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! Helper functions of the SWARog pass (`plugins/swarog/docs/helpers.md`).
//!
//! The plugin build compiles this file to LLVM bitcode and embeds it. A rule names the
//! helpers it uses (`"replace": {"function": ..., "helpers": [...]}`); the pass then links
//! them into the program as internal functions, and LLVM compiles them for the target CPU
//! together with the caller.
//!
//! Rules for a helper `x`: `#[no_mangle] pub extern "C" fn swarog_x`, scalar arguments and
//! result, pure integer or floating-point code. No panic, allocation, libc, `asm!`,
//! `core::arch` or `#[target_feature]`: the plugin refuses a helper that calls anything but
//! LLVM's target-independent intrinsics. Shifts by a computed amount use
//! `wrapping_shl`/`wrapping_shr`, which have no panic path.

#![cfg_attr(not(test), no_std)]

mod bf16;
mod clmul;
mod fma;
mod half;
