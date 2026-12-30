// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! Exact bfloat16 conversions in pure integers, rounded to nearest even.
//!
//! Used on 32-bit x86 targets without SSE2, where LLVM would otherwise call `__truncsfbf2` /
//! `__truncdfbf2` / `__truncxfbf2` (whose library builds return `__bf16` in `xmm0`, while code
//! without SSE2 reads `eax`). Matches IEEE 754 round-to-nearest-even (and compiler-rt's
//! `__trunc*bf2`): denormals are preserved, NOT flushed to zero (unlike AVX-512 `vcvtneps2bf16`),
//! and NaNs keep their sign and top 7 payload bits with quiet bit `0x0040` set.

const BF16_SIGN: u16 = 0x8000;
const BF16_EXP_MASK: u16 = 0x7F80;
const BF16_QUIET: u16 = 0x0040;

#[inline(always)]
fn round_norm_to_bf16(sign: u16, mag: u64, exp: i32, sticky: bool) -> u16 {
    let lz = mag.leading_zeros() as i32;
    let m = mag.wrapping_shl(lz as u32);
    let top_exp = exp + (63 - lz);
    if top_exp > 127 {
        return sign | BF16_EXP_MASK;
    }
    if top_exp < -134 {
        return sign;
    }
    if top_exp == -134 {
        let gt_half = (m > (1u64 << 63)) || sticky;
        return sign | u16::from(gt_half);
    }
    if top_exp >= -126 {
        // Normal result: 8 significant bits in bits 63..56, 56 fraction bits below.
        let q = (m >> 56) as u16;
        let rem = m & ((1u64 << 56) - 1);
        let half = 1u64 << 55;
        let up = (rem > half) || ((rem == half) && (sticky || ((q & 1) != 0)));
        let base = ((top_exp + 126) as u16) << 7;
        let r = base.wrapping_add(q).wrapping_add(u16::from(up));
        return sign | if r >= BF16_EXP_MASK { BF16_EXP_MASK } else { r };
    }
    // Subnormal result: -133 <= top_exp <= -127, lsb exponent is -133, shift is in 57..=63.
    let sh = (63 - (top_exp + 133)) as u32;
    let q = m.wrapping_shr(sh) as u16;
    let rem = m & 1u64.wrapping_shl(sh).wrapping_sub(1);
    let half = 1u64.wrapping_shl(sh - 1);
    let up = (rem > half) || ((rem == half) && (sticky || ((q & 1) != 0)));
    sign | q.wrapping_add(u16::from(up))
}

/// IEEE 754 binary32 bits to bfloat16 bits (single rounding, ties to even, preserves denormals).
#[no_mangle]
pub extern "C" fn swarog_bf16_from_f32(bits: u32) -> u16 {
    let exp = (bits >> 23) & 0xFF;
    let frac = bits & 0x007F_FFFF;
    let top = (bits >> 16) as u16;
    if exp == 0xFF {
        return if frac != 0 { top | BF16_QUIET } else { top };
    }
    let lsb = (top & 1) as u32;
    bits.wrapping_add(0x7FFF + lsb).wrapping_shr(16) as u16
}

/// IEEE 754 binary64 bits to bfloat16 bits (single rounding, ties to even, preserves denormals).
#[no_mangle]
pub extern "C" fn swarog_bf16_from_f64(bits: u64) -> u16 {
    let sign = ((bits >> 48) & 0x8000) as u16;
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    if exp == 0x7FF {
        return if frac != 0 {
            sign | 0x7FC0 | ((frac >> 45) as u16)
        } else {
            sign | BF16_EXP_MASK
        };
    }
    if exp == 0 {
        return if frac == 0 {
            sign
        } else {
            round_norm_to_bf16(sign, frac, -1074, false)
        };
    }
    round_norm_to_bf16(sign, frac | (1u64 << 52), exp - 1075, false)
}

/// x87 80-bit extended-precision `(mantissa, sign_exp)` to bfloat16 bits (single rounding,
/// ties to even, preserves denormals).
#[no_mangle]
pub extern "C" fn swarog_bf16_from_f80(mant: u64, sign_exp: u16) -> u16 {
    let sign = sign_exp & BF16_SIGN;
    let exp = (sign_exp & 0x7FFF) as i32;
    let j = (mant >> 63) != 0;
    let frac = mant & 0x7FFF_FFFF_FFFF_FFFF;
    if exp == 0x7FFF {
        return if j && frac == 0 {
            sign | BF16_EXP_MASK
        } else {
            sign | 0x7FC0 | ((frac >> 56) as u16)
        };
    }
    if exp == 0 {
        return if mant == 0 {
            sign
        } else {
            round_norm_to_bf16(sign, mant, -16445, false)
        };
    }
    if !j {
        return sign | 0x7FC0;
    }
    round_norm_to_bf16(sign, mant, exp - 16446, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bf16_edges() {
        assert_eq!(swarog_bf16_from_f32(0x0000_0000), 0x0000);
        assert_eq!(swarog_bf16_from_f32(0x8000_0000), 0x8000);
        assert_eq!(swarog_bf16_from_f32(0x0000_8000), 0x0000);
        assert_eq!(swarog_bf16_from_f32(0x0000_8001), 0x0001);
        assert_eq!(swarog_bf16_from_f32(0x0001_8000), 0x0002);
        assert_eq!(swarog_bf16_from_f32(0x7F7F_FFFF), 0x7F80);
        assert_eq!(swarog_bf16_from_f32(0x7F80_0001), 0x7FC0);
        // Double rounding check: 1.0 + 2^-8 + 2^-52 -> 0x3F81.
        let x: f64 = 1.0 + 1.0 / 256.0 + f64::from_bits(0x3CB0_0000_0000_0000);
        assert_eq!(swarog_bf16_from_f64(x.to_bits()), 0x3F81);
        assert_eq!(swarog_bf16_from_f64((1.0f64 + 1.0 / 256.0).to_bits()), 0x3F80);
        assert_eq!(swarog_bf16_from_f80(0x8080_0000_0000_0001, 0x3FFF), 0x3F81);
        assert_eq!(swarog_bf16_from_f80(0x8080_0000_0000_0000, 0x3FFF), 0x3F80);
    }
}
