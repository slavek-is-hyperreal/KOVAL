// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! Exact IEEE 754 binary16 (half) operations in pure integers, rounded to nearest even.
//!
//! Used on 32-bit x86 targets without SSE2, where LLVM would otherwise call `__truncsfhf2` /
//! `__truncdfhf2` / `__extendhfsf2` (whose library builds return a half in `xmm0`, while code
//! without SSE2 reads `eax`). Every helper takes and returns integer bit patterns only and uses
//! no floating-point instructions, no `u128` arithmetic, no globals, and no panicking shifts, so
//! the result never depends on the x87 control word, x87 precision, or data layout.
//!
//! NaN rules match the existing half lowerings (`fp16NaNs`, `cvtPs2PhInt`, `halfToFloat4`,
//! `f512FmaHalfCore`): quiet bit `0x0200` is set while preserving sign and payload bits (top 10
//! fraction bits when narrowing from float/double/x86_fp80); invalid results produce `0xFE00`;
//! multi-operand priority is operand `a`, then `b`, then `c`.

const HALF_SIGN: u16 = 0x8000;
const HALF_EXP_MASK: u16 = 0x7C00;
const HALF_FRAC_MASK: u16 = 0x03FF;
const HALF_QUIET: u16 = 0x0200;
const HALF_DEFAULT_NAN: u16 = 0xFE00;
const HALF_ONE: u16 = 0x3C00;

#[inline(always)]
fn is_nan16(h: u16) -> bool {
    (h & 0x7FFF) > HALF_EXP_MASK
}

#[inline(always)]
fn is_inf16(h: u16) -> bool {
    (h & 0x7FFF) == HALF_EXP_MASK
}

#[inline(always)]
fn is_zero16(h: u16) -> bool {
    (h & 0x7FFF) == 0
}

#[inline(always)]
fn quiet16(h: u16) -> u16 {
    h | HALF_QUIET
}

/// Decodes a finite non-zero binary16 value into `(significand, exp)` such that
/// `|x| = significand * 2^exp`, with `1 <= significand <= 2047` and `-24 <= exp <= 5`.
#[inline(always)]
fn decode_half(h: u16) -> (u16, i32) {
    let e = ((h >> 10) & 0x1F) as i32;
    let f = h & HALF_FRAC_MASK;
    if e == 0 {
        (f, -24)
    } else {
        (f | 0x0400, e - 25)
    }
}

/// Rounds a non-zero positive value `(mag + eps) * 2^exp` to binary16 using round-to-nearest,
/// ties-to-even, where `eps = 0` when `sticky` is false and `0 < eps < 1` when `sticky` is true.
#[inline(always)]
fn round_norm_to_half(sign: u16, mag: u64, exp: i32, sticky: bool) -> u16 {
    let lz = mag.leading_zeros() as i32;
    let m = mag.wrapping_shl(lz as u32);
    let top_exp = exp + (63 - lz);
    if top_exp > 15 {
        return sign | HALF_EXP_MASK;
    }
    if top_exp < -25 {
        return sign;
    }
    if top_exp == -25 {
        // Value is in [2^-25, 2^-24). Even neighbour is 0; round up only if strictly above midpoint.
        let gt_half = (m > (1u64 << 63)) || sticky;
        return sign | u16::from(gt_half);
    }
    if top_exp >= -14 {
        // Normal result: 11 significant bits in bits 63..53, 53 fraction bits below.
        let q = (m >> 53) as u16;
        let rem = m & ((1u64 << 53) - 1);
        let half = 1u64 << 52;
        let up = (rem > half) || ((rem == half) && (sticky || ((q & 1) != 0)));
        let base = ((top_exp + 14) as u16) << 10;
        let h = base.wrapping_add(q).wrapping_add(u16::from(up));
        return sign | if h >= HALF_EXP_MASK { HALF_EXP_MASK } else { h };
    }
    // Subnormal result: -24 <= top_exp <= -15, lsb exponent is -24, shift is in 54..=63.
    let sh = (63 - (top_exp + 24)) as u32;
    let q = m.wrapping_shr(sh) as u16;
    let rem = m & 1u64.wrapping_shl(sh).wrapping_sub(1);
    let half = 1u64.wrapping_shl(sh - 1);
    let up = (rem > half) || ((rem == half) && (sticky || ((q & 1) != 0)));
    sign | q.wrapping_add(u16::from(up))
}

/// Exact integer floor(sqrt(n)) for any 64-bit unsigned integer (no FP, no overflow).
#[inline(always)]
fn isqrt64(n: u64) -> u64 {
    let mut x = n;
    let mut res = 0u64;
    let mut bit = 1u64 << 62;
    while bit > x {
        bit >>= 2;
    }
    while bit != 0 {
        if x >= res + bit {
            x -= res + bit;
            res = (res >> 1) + bit;
        } else {
            res >>= 1;
        }
        bit >>= 2;
    }
    res
}

/// IEEE 754 binary32 bits to binary16 bits (single rounding, ties to even).
#[no_mangle]
pub extern "C" fn swarog_half_from_f32(bits: u32) -> u16 {
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;
    if exp == 0xFF {
        return if frac != 0 {
            sign | 0x7E00 | ((frac >> 13) as u16)
        } else {
            sign | HALF_EXP_MASK
        };
    }
    if exp == 0 {
        return if frac == 0 {
            sign
        } else {
            round_norm_to_half(sign, frac as u64, -149, false)
        };
    }
    round_norm_to_half(sign, (frac | 0x0080_0000) as u64, exp - 150, false)
}

/// IEEE 754 binary64 bits to binary16 bits (single rounding, ties to even).
#[no_mangle]
pub extern "C" fn swarog_half_from_f64(bits: u64) -> u16 {
    let sign = ((bits >> 48) & 0x8000) as u16;
    let exp = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    if exp == 0x7FF {
        return if frac != 0 {
            sign | 0x7E00 | ((frac >> 42) as u16)
        } else {
            sign | HALF_EXP_MASK
        };
    }
    if exp == 0 {
        return if frac == 0 {
            sign
        } else {
            round_norm_to_half(sign, frac, -1074, false)
        };
    }
    round_norm_to_half(sign, frac | (1u64 << 52), exp - 1075, false)
}

/// x87 80-bit extended-precision `(mantissa, sign_exp)` to binary16 bits (single rounding,
/// ties to even). Unsupported unnormal encodings (`1 <= exp <= 0x7FFE`, J-bit = 0) and
/// pseudo-infinities (`exp == 0x7FFF`, J-bit = 0, frac = 0) return a quiet NaN.
#[no_mangle]
pub extern "C" fn swarog_half_from_f80(mant: u64, sign_exp: u16) -> u16 {
    let sign = sign_exp & HALF_SIGN;
    let exp = (sign_exp & 0x7FFF) as i32;
    let j = (mant >> 63) != 0;
    let frac = mant & 0x7FFF_FFFF_FFFF_FFFF;
    if exp == 0x7FFF {
        return if j && frac == 0 {
            sign | HALF_EXP_MASK
        } else {
            sign | 0x7E00 | ((frac >> 53) as u16)
        };
    }
    if exp == 0 {
        return if mant == 0 {
            sign
        } else {
            round_norm_to_half(sign, mant, -16445, false)
        };
    }
    if !j {
        return sign | 0x7E00;
    }
    round_norm_to_half(sign, mant, exp - 16446, false)
}

/// Signed 64-bit integer to binary16 bits (single rounding, ties to even).
#[no_mangle]
pub extern "C" fn swarog_half_from_i64(val: i64) -> u16 {
    if val == 0 {
        return 0;
    }
    let neg = val < 0;
    let sign = if neg { HALF_SIGN } else { 0 };
    let mag = if neg { (val as u64).wrapping_neg() } else { val as u64 };
    round_norm_to_half(sign, mag, 0, false)
}

/// Unsigned 64-bit integer to binary16 bits (single rounding, ties to even).
#[no_mangle]
pub extern "C" fn swarog_half_from_u64(val: u64) -> u16 {
    if val == 0 {
        return 0;
    }
    round_norm_to_half(0, val, 0, false)
}

/// Exact binary16 bits to IEEE 754 binary32 bits; quiets signalling NaN keeping sign and payload.
#[no_mangle]
pub extern "C" fn swarog_half_to_f32(h: u16) -> u32 {
    let sign = ((h & HALF_SIGN) as u32) << 16;
    let exp = (h >> 10) & 0x1F;
    let frac = h & HALF_FRAC_MASK;
    if exp == 0x1F {
        return if frac != 0 {
            sign | 0x7FC0_0000 | ((frac as u32) << 13)
        } else {
            sign | 0x7F80_0000
        };
    }
    if exp == 0 {
        if frac == 0 {
            return sign;
        }
        let lz = (frac as u32).leading_zeros();
        let shift = lz - 21;
        let f_sig = ((frac as u32).wrapping_shl(shift)) & 0x03FF;
        let f_exp = 113u32.wrapping_sub(shift);
        return sign | (f_exp << 23) | (f_sig << 13);
    }
    sign | (((exp + 112) as u32) << 23) | ((frac as u32) << 13)
}

/// Exact binary16 addition, rounded once to nearest even.
#[no_mangle]
pub extern "C" fn swarog_half_add(a: u16, b: u16) -> u16 {
    add(a, b)
}

/// Not a call of one helper by another: the pass links each by itself.
#[inline(always)]
fn add(a: u16, b: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    let sa = a & HALF_SIGN;
    let sb = b & HALF_SIGN;
    if is_inf16(a) {
        return if is_inf16(b) && sa != sb {
            HALF_DEFAULT_NAN
        } else {
            a
        };
    }
    if is_inf16(b) {
        return b;
    }
    let (ma, ea) = decode_half(a);
    let (mb, eb) = decode_half(b);
    // In units of 2^-24, each finite binary16 fits in 40 bits; sum fits comfortably in i64.
    let xa = (ma as i64).wrapping_shl((ea + 24) as u32);
    let xb = (mb as i64).wrapping_shl((eb + 24) as u32);
    let s = (if sa != 0 { -xa } else { xa }) + (if sb != 0 { -xb } else { xb });
    if s == 0 {
        return sa & sb;
    }
    let sign = if s < 0 { HALF_SIGN } else { 0 };
    let mag = if s < 0 { (-s) as u64 } else { s as u64 };
    round_norm_to_half(sign, mag, -24, false)
}

/// Exact binary16 subtraction, rounded once to nearest even. Checks NaNs before flipping `b`'s sign.
#[no_mangle]
pub extern "C" fn swarog_half_sub(a: u16, b: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    add(a, b ^ HALF_SIGN)
}

/// Exact binary16 multiplication, rounded once to nearest even.
#[no_mangle]
pub extern "C" fn swarog_half_mul(a: u16, b: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    let sr = (a ^ b) & HALF_SIGN;
    if is_inf16(a) || is_inf16(b) {
        return if is_zero16(a) || is_zero16(b) {
            HALF_DEFAULT_NAN
        } else {
            sr | HALF_EXP_MASK
        };
    }
    if is_zero16(a) || is_zero16(b) {
        return sr;
    }
    let (ma, ea) = decode_half(a);
    let (mb, eb) = decode_half(b);
    round_norm_to_half(sr, (ma as u64) * (mb as u64), ea + eb, false)
}

/// Exact binary16 division, rounded once to nearest even.
#[no_mangle]
pub extern "C" fn swarog_half_div(a: u16, b: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    let sr = (a ^ b) & HALF_SIGN;
    if is_inf16(a) {
        return if is_inf16(b) {
            HALF_DEFAULT_NAN
        } else {
            sr | HALF_EXP_MASK
        };
    }
    if is_inf16(b) {
        return sr;
    }
    if is_zero16(b) {
        return if is_zero16(a) {
            HALF_DEFAULT_NAN
        } else {
            sr | HALF_EXP_MASK
        };
    }
    if is_zero16(a) {
        return sr;
    }
    let (ma, ea) = decode_half(a);
    let (mb, eb) = decode_half(b);
    // ma in 1..=2047, mb in 1..=2047. Normalize both to 11 bits so an/bn is in (0.5, 2.0),
    // then run 28 steps of restoring division (no `/` or `%`, so no divide-by-zero panic
    // check or libgcc call on 32-bit targets). q has 27-28 bits (well above 13 bits needed).
    let ma32 = ma as u32;
    let mb32 = mb as u32;
    let sha = ma32.leading_zeros() - 21;
    let shb = mb32.leading_zeros() - 21;
    let an = ma32.wrapping_shl(sha);
    let bn = mb32.wrapping_shl(shb);
    let mut rem = an;
    let mut q = 0u32;
    let mut i = 0u32;
    while i < 28 {
        q <<= 1;
        if rem >= bn {
            rem -= bn;
            q |= 1;
        }
        rem <<= 1;
        i += 1;
    }
    let exp = (ea - sha as i32) - (eb - shb as i32) - 27;
    round_norm_to_half(sr, q as u64, exp, rem != 0)
}

/// Exact binary16 square root, rounded once to nearest even.
#[no_mangle]
pub extern "C" fn swarog_half_sqrt(a: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_zero16(a) {
        return a;
    }
    if (a & HALF_SIGN) != 0 {
        return HALF_DEFAULT_NAN;
    }
    if is_inf16(a) {
        return HALF_EXP_MASK;
    }
    let (ma, ea) = decode_half(a);
    let m = ma as u64;
    let lz = m.leading_zeros() as i32; // 53..=63
    // Pick shift <= lz with same parity as ea so (ea - sh) is even and rad has top bit at 62 or 63.
    let sh = if (lz & 1) == (ea & 1) { lz } else { lz - 1 };
    let rad = m.wrapping_shl(sh as u32);
    let q = isqrt64(rad); // 32 bits (>= 2^31), far above the 25 bits needed to separate all midpoints
    let sticky = q.wrapping_mul(q) != rad;
    round_norm_to_half(0, q, (ea - sh) / 2, sticky)
}

/// Exact binary16 `frem` (C `fmod`, quotient truncated toward zero).
/// The result is always exactly representable in binary16 with no rounding.
#[no_mangle]
pub extern "C" fn swarog_half_frem(a: u16, b: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    if is_inf16(a) || is_zero16(b) {
        return HALF_DEFAULT_NAN;
    }
    if is_zero16(a) || is_inf16(b) {
        return a;
    }
    let sa = a & HALF_SIGN;
    let (ma, ea) = decode_half(a);
    let (mb, eb) = decode_half(b);
    if ea < eb {
        // When ea < eb, b must be normal (eb > -24), so |a| < 2^(ea+11) <= 2^(eb+10) <= |b|.
        return a;
    }
    let den = mb as u32;
    let mut rem = ma as u32;
    if rem >= den {
        let mut sh = 0u32;
        while (den << sh) <= (rem >> 1) {
            sh += 1;
        }
        loop {
            if rem >= (den << sh) {
                rem -= den << sh;
            }
            if sh == 0 {
                break;
            }
            sh -= 1;
        }
    }
    let mut steps = ea - eb; // 0..=29
    while steps > 0 {
        rem <<= 1;
        if rem >= den {
            rem -= den;
        }
        steps -= 1;
    }
    if rem == 0 {
        return sa;
    }
    round_norm_to_half(sa, rem as u64, eb, false)
}

/// Exact binary16 fused multiply-add `a * b + c`, rounded once to nearest even.
/// NaN priority: `a`, then `b`, then `c` (quieted); a NaN addend beats `0 * inf`.
#[no_mangle]
pub extern "C" fn swarog_half_fma(a: u16, b: u16, c: u16) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_nan16(b) {
        return quiet16(b);
    }
    if is_nan16(c) {
        return quiet16(c);
    }
    let sp = (a ^ b) & HALF_SIGN;
    let sc = c & HALF_SIGN;
    let inf_a = is_inf16(a);
    let inf_b = is_inf16(b);
    let inf_c = is_inf16(c);
    let zero_a = is_zero16(a);
    let zero_b = is_zero16(b);
    let zero_c = is_zero16(c);
    if (inf_a && zero_b) || (inf_b && zero_a) {
        return HALF_DEFAULT_NAN;
    }
    if inf_a || inf_b {
        return if inf_c && sp != sc {
            HALF_DEFAULT_NAN
        } else {
            sp | HALF_EXP_MASK
        };
    }
    if inf_c {
        return c;
    }
    if zero_a || zero_b {
        return if zero_c { sp & sc } else { c };
    }
    let (ma, ea) = decode_half(a);
    let (mb, eb) = decode_half(b);
    let prod = (ma as u64) * (mb as u64);
    if zero_c {
        return round_norm_to_half(sp, prod, ea + eb, false);
    }
    let (mc, ec) = decode_half(c);
    // Normalize both terms to bit 61. prod has <= 22 bits (40 zero low bits), mc <= 11 bits (51).
    let shp = prod.leading_zeros() as i32 - 2;
    let np = prod.wrapping_shl(shp as u32);
    let ep = (ea + eb) - shp;
    let mcu = mc as u64;
    let shc = mcu.leading_zeros() as i32 - 2;
    let nc = mcu.wrapping_shl(shc as u32);
    let ecn = ec - shc;
    let c_big = (ecn > ep) || ((ecn == ep) && (nc > np));
    let (big, small, e_big, e_small, sign_big) = if c_big {
        (nc, np, ecn, ep, sc)
    } else {
        (np, nc, ep, ecn, sp)
    };
    let d = e_big - e_small;
    let small_s = if d >= 64 {
        u64::from(small != 0)
    } else if d == 0 {
        small
    } else {
        let lost = (small & ((1u64 << d) - 1)) != 0;
        small.wrapping_shr(d as u32) | u64::from(lost)
    };
    let same = sp == sc;
    let sum = if same {
        big.wrapping_add(small_s)
    } else {
        big.wrapping_sub(small_s)
    };
    if sum == 0 {
        return sp & sc;
    }
    round_norm_to_half(sign_big, sum, e_big, false)
}

/// Exact binary16 rounding to integral value.
/// `mode`: 0 floor, 1 ceil, 2 trunc, 3 roundeven/rint/nearbyint, 4 round (ties away from zero).
#[no_mangle]
pub extern "C" fn swarog_half_round(a: u16, mode: u32) -> u16 {
    if is_nan16(a) {
        return quiet16(a);
    }
    if is_inf16(a) || is_zero16(a) {
        return a;
    }
    let sign = a & HALF_SIGN;
    let exp = ((a >> 10) & 0x1F) as i32;
    let frac = a & HALF_FRAC_MASK;
    let exp_u = exp - 15;
    if exp_u >= 10 {
        return a;
    }
    if exp_u < 0 {
        return match mode {
            0 => {
                if sign != 0 {
                    HALF_SIGN | HALF_ONE
                } else {
                    0
                }
            }
            1 => {
                if sign != 0 {
                    HALF_SIGN
                } else {
                    HALF_ONE
                }
            }
            2 => sign,
            3 => {
                if exp == 14 && frac != 0 {
                    sign | HALF_ONE
                } else {
                    sign
                }
            }
            _ => {
                if exp >= 14 {
                    sign | HALF_ONE
                } else {
                    sign
                }
            }
        };
    }
    let f_bits = (10 - exp_u) as u32; // 1..=10
    let mask = (1u16 << f_bits) - 1;
    let rem = a & mask;
    if rem == 0 {
        return a;
    }
    let base = a & !mask;
    let step = 1u16 << f_bits;
    let half = 1u16 << (f_bits - 1);
    let inc = match mode {
        0 => {
            if sign != 0 {
                step
            } else {
                0
            }
        }
        1 => {
            if sign == 0 {
                step
            } else {
                0
            }
        }
        2 => 0,
        3 => {
            let odd = (base & step) != 0;
            if rem > half || (rem == half && odd) {
                step
            } else {
                0
            }
        }
        _ => {
            if rem >= half {
                step
            } else {
                0
            }
        }
    };
    base.wrapping_add(inc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_roundtrip_and_nan() {
        for h in 0u32..65536 {
            let h = h as u16;
            let f = swarog_half_to_f32(h);
            let back = swarog_half_from_f32(f);
            if is_nan16(h) {
                assert_eq!(back, quiet16(h), "nan {h:#06x} -> {f:#010x} -> {back:#06x}");
            } else {
                assert_eq!(back, h, "roundtrip {h:#06x} -> {f:#010x} -> {back:#06x}");
            }
        }
    }

    #[test]
    fn half_from_f64_and_f80_edges() {
        // 1.0 + 2^-11 + 2^-52 must round up past the tie (double rounding through f32 loses 2^-52).
        let x: f64 = 1.0 + 0.5 / 1024.0 + f64::from_bits(0x3CB0_0000_0000_0000);
        assert_eq!(swarog_half_from_f64(x.to_bits()), 0x3C01);
        // Exact tie 1.0 + 2^-11 rounds to even (0x3C00).
        assert_eq!(swarog_half_from_f64((1.0f64 + 0.5 / 1024.0).to_bits()), 0x3C00);
        // Exact tie 1.0 + 3*2^-11 rounds to even (0x3C02).
        assert_eq!(swarog_half_from_f64((1.0f64 + 1.5 / 1024.0).to_bits()), 0x3C02);
        // x86_fp80: 1.0 + 2^-11 + 2^-63 rounds up to 0x3C01.
        assert_eq!(swarog_half_from_f80(0x8010_0000_0000_0001, 0x3FFF), 0x3C01);
        // x86_fp80 exact tie: 1.0 + 2^-11 rounds down to 0x3C00.
        assert_eq!(swarog_half_from_f80(0x8010_0000_0000_0000, 0x3FFF), 0x3C00);
        // x86_fp80 2^-25 exact tie -> +0; 2^-25 + eps -> 0x0001.
        assert_eq!(swarog_half_from_f80(0x8000_0000_0000_0000, 0x3FFF - 25), 0x0000);
        assert_eq!(swarog_half_from_f80(0x8000_0000_0000_0001, 0x3FFF - 25), 0x0001);
    }

    #[test]
    fn half_from_int64_edges() {
        assert_eq!(swarog_half_from_i64(0), 0x0000);
        assert_eq!(swarog_half_from_i64(2049), 0x6800);
        assert_eq!(swarog_half_from_i64(2051), 0x6802);
        assert_eq!(swarog_half_from_i64(65519), 0x7BFF);
        assert_eq!(swarog_half_from_i64(65520), 0x7C00);
        assert_eq!(swarog_half_from_i64(i64::MIN), 0xFC00);
        assert_eq!(swarog_half_from_i64(i64::MAX), 0x7C00);
        assert_eq!(swarog_half_from_u64(0), 0x0000);
        assert_eq!(swarog_half_from_u64(u64::MAX), 0x7C00);
    }

    #[test]
    fn half_arith_and_fma_edges() {
        // sqrt(4094/1024) = sqrt(0x43FF) lies 2^-24 below midpoint 4095/2048 -> must stay 0x3FFF.
        assert_eq!(swarog_half_sqrt(0x43FF), 0x3FFF);
        assert_eq!(swarog_half_sqrt(0x0001), 0x0C00);
        assert_eq!(swarog_half_sqrt(0x8000), 0x8000);
        assert_eq!(swarog_half_sqrt(0xBC00), 0xFE00);
        // 0 * inf + qNaN keeps the qNaN addend.
        assert_eq!(swarog_half_fma(0x0000, 0x7C00, 0x7E05), 0x7E05);
        assert_eq!(swarog_half_fma(0x0000, 0x7C00, 0x3C00), 0xFE00);
        // Single rounding in fma: (1 + 2^-10) * (1 + 3*2^-10) - 1 = 2^-8 + 3*2^-20 -> 0x1C01
        // (unfused rounds product to 0x3C04 and gives 0x1C00).
        assert_eq!(swarog_half_fma(0x3C01, 0x3C03, 0xBC00), 0x1C01);
        // Exact tie in fma: (1 + 2^-10)^2 - 1 = 2^-9 + 2^-20 -> even neighbour 0x1800.
        assert_eq!(swarog_half_fma(0x3C01, 0x3C01, 0xBC00), 0x1800);
        // frem (fmod) preserves dividend sign even on zero result.
        assert_eq!(swarog_half_frem(0xC400, 0x4000), 0x8000); // fmod(-4, 2) = -0
        assert_eq!(swarog_half_frem(0x4600, 0x4100), 0x3C00); // fmod(6, 2.5) = 1.0
        // sub preserves sNaN sign in b.
        assert_eq!(swarog_half_sub(0x3C00, 0x7C01), 0x7E01);
        // round modes on 0.5 and -0.5.
        assert_eq!(swarog_half_round(0x3800, 0), 0x0000);
        assert_eq!(swarog_half_round(0x3800, 1), 0x3C00);
        assert_eq!(swarog_half_round(0x3800, 2), 0x0000);
        assert_eq!(swarog_half_round(0x3800, 3), 0x0000);
        assert_eq!(swarog_half_round(0x3800, 4), 0x3C00);
        assert_eq!(swarog_half_round(0xB800, 0), 0xBC00);
        assert_eq!(swarog_half_round(0xB800, 1), 0x8000);
        assert_eq!(swarog_half_round(0xB800, 2), 0x8000);
        assert_eq!(swarog_half_round(0xB800, 3), 0x8000);
        assert_eq!(swarog_half_round(0xB800, 4), 0xBC00);
    }
}
