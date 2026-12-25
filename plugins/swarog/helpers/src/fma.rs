// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! Exact fused multiply-add in integers, rounded to nearest even.
//!
//! No libm (`fma`/`fmaf` would be missing in a freestanding build) and no dependence on the
//! x87 precision. A finite input is `m * 2^e` with an integer `m`, so the product is exact in
//! 106 bits. Both terms are normalized to bit 125 and the smaller one is shifted right with a
//! sticky bit: its 20 or more zero low bits and the 70 or more guard bits below the 53 bits of
//! the result make one sticky bit enough. The sum is normalized to bit 127 and rounded once
//! (denormal results: extra right shift; overflow: infinity).
//!
//! With an infinite or NaN input the result is that of the plain operations. The caller
//! replaces every NaN according to the rules of the instruction.

macro_rules! soft_fma {
    ($name:ident, $core:ident, $float:ty, $uint:ty, $mantissa:literal) => {
        #[no_mangle]
        pub extern "C" fn $name(a: $float, b: $float, c: $float) -> $float {
            $core(a, b, c, 0)
        }

        #[inline(always)]
        fn $core(a: $float, b: $float, c: $float, ctl: u32) -> $float {
            const WIDTH: u32 = <$uint>::BITS;
            const PRECISION: i32 = $mantissa + 1;
            const E_MAX: i32 = (1 << (WIDTH - PRECISION as u32)) - 1;
            const BIAS: i32 = E_MAX >> 1;

            struct Parts {
                negative: bool,
                m: u128,
                e: i32,
                finite: bool,
            }
            #[inline(always)]
            fn decode(x: $float) -> Parts {
                let bits = x.to_bits();
                let e = (bits >> $mantissa) as i32 & E_MAX;
                let fraction = bits & ((1 << $mantissa) - 1);
                Parts {
                    negative: bits >> (WIDTH - 1) != 0,
                    m: (if e == 0 { fraction } else { fraction | 1 << $mantissa }) as u128,
                    e: (if e == 0 { 1 } else { e }) - (BIAS + $mantissa),
                    finite: e != E_MAX,
                }
            }
            // to bit 125; zero stays zero
            #[inline(always)]
            fn normalize(m: u128, e: i32) -> (u128, i32) {
                let shift = if m == 0 { 0 } else { m.leading_zeros() as i32 - 2 };
                (m.wrapping_shl(shift as u32), e - shift)
            }

            let rc = ctl & 3;
            // DAZ: a denormal operand is a zero of its sign
            #[inline(always)]
            fn daz(x: $float, on: bool) -> $float {
                let bits = x.to_bits();
                let denormal = (bits >> $mantissa) as i32 & E_MAX == 0;
                <$float>::from_bits(if on & denormal { bits & (1 << (WIDTH - 1)) } else { bits })
            }
            let (a, b, c) = (daz(a, ctl & 4 != 0), daz(b, ctl & 4 != 0), daz(c, ctl & 4 != 0));
            // is the magnitude rounded up? `guard`: the rest against half of the last place
            #[inline(always)]
            fn round_up(rc: u32, negative: bool, inexact: bool, nearest: bool) -> bool {
                match rc {
                    0 => nearest,
                    1 => negative & inexact,
                    2 => !negative & inexact,
                    _ => false,
                }
            }

            let (pa, pb, pc) = (decode(a), decode(b), decode(c));
            let sign_p = pa.negative ^ pb.negative;
            let product = pa.m.wrapping_mul(pb.m);
            let (np, ep) = normalize(product, pa.e + pb.e);
            let (nc, ec) = normalize(pc.m, pc.e);
            // a zero term gets an exponent far below the other one
            let ep = if product == 0 { ec - 400 } else { ep };
            let ec = if pc.m == 0 { ep - 400 } else { ec };

            let p_big = ep >= ec;
            let (big, small) = if p_big { (np, nc) } else { (nc, np) };
            let (sign_big, sign_small) = if p_big { (sign_p, pc.negative) } else { (pc.negative, sign_p) };
            let (e_big, e_small) = if p_big { (ep, ec) } else { (ec, ep) };
            let distance = e_big - e_small;
            let far = distance >= 127;
            let shift = if far { 127 } else { distance as u32 };
            let lost = small & 1u128.wrapping_shl(shift).wrapping_sub(1) != 0;
            let small = if far { (small != 0) as u128 } else { small.wrapping_shr(shift) | lost as u128 };

            let same = sign_big == sign_small;
            let big_wins = big >= small;
            let sum = if same {
                big.wrapping_add(small)
            } else if big_wins {
                big.wrapping_sub(small)
            } else {
                small.wrapping_sub(big)
            };
            let zero = sum == 0;
            // x - x is +0 (-0 when rounding down), and (-0) + (-0) is -0
            let negative = if zero {
                if rc == 1 {
                    sign_p | pc.negative
                } else {
                    sign_p & pc.negative
                }
            } else if same | big_wins {
                sign_big
            } else {
                sign_small
            };

            // leading bit to 127; `e` is the biased exponent of the result
            let lz = if zero { 0 } else { sum.leading_zeros() as i32 };
            let sum = sum.wrapping_shl(lz as u32);
            let e = e_big - lz + (127 + BIAS);
            let denormal = e < 1;
            // FTZ: tiny unless rounding at full precision carries up to the smallest normal
            let flush = (ctl & 8 != 0) & denormal & !zero && {
                let s = 128 - PRECISION;
                let kept = sum >> s;
                let rest = sum & ((1u128 << s) - 1);
                let half = 1u128 << (s - 1);
                let nearest = (rest > half) | ((rest == half) & (kept & 1 != 0));
                !((e == 0) & (kept == (1u128 << PRECISION) - 1) & round_up(rc, negative, rest != 0, nearest))
            };
            let shift = 128 - PRECISION + if denormal { 1 - e } else { 0 };
            let e = if denormal { 1 } else { e };
            let below = shift > 127; // less than one bit is left
            let s = if below { 127 } else { shift as u32 };
            let kept = if below { 0 } else { sum.wrapping_shr(s) };
            let rest = sum & 1u128.wrapping_shl(s).wrapping_sub(1);
            let half = 1u128.wrapping_shl(s.wrapping_sub(1));
            let nearest = if below {
                (shift == 128) & (sum > 1 << 127)
            } else {
                (rest > half) | ((rest == half) & (kept & 1 != 0))
            };
            // (below: all of the sum is lost, `rest` does not hold its top bit)
            let inexact = if below { !zero } else { rest != 0 };
            let up = round_up(rc, negative, inexact, nearest);
            // a carry out of the fraction moves into the exponent
            let magnitude = if zero | flush {
                0
            } else if e >= E_MAX {
                // infinity, or the largest finite value where the mode rounds towards zero
                let infinity = (E_MAX as $uint) << $mantissa;
                if round_up(rc, negative, true, true) { infinity } else { infinity - 1 }
            } else {
                (((e - 1) as $uint) << $mantissa).wrapping_add(kept as $uint).wrapping_add(up as $uint)
            };
            if pa.finite & pb.finite & pc.finite {
                <$float>::from_bits(magnitude | (negative as $uint) << (WIDTH - 1))
            } else if pa.finite & pb.finite {
                c // also when the product overflows
            } else {
                a * b + c
            }
        }
    };
}

soft_fma!(swarog_fma_f32, fma_core_f32, f32, u32, 23);
soft_fma!(swarog_fma_f64, fma_core_f64, f64, u64, 52);

/// With embedded rounding: `ctl` bits 0-1 are MXCSR.RC (nearest even, down, up, zero),
/// bit 2 is DAZ, bit 3 is FTZ (tiny after rounding with an unbounded exponent).
/// (One macro call per helper: the rule checker reads the names from these lines.)
macro_rules! soft_fma_rc {
    ($name:ident, $core:ident, $float:ty) => {
        #[no_mangle]
        pub extern "C" fn $name(a: $float, b: $float, c: $float, ctl: u32) -> $float {
            $core(a, b, c, ctl)
        }
    };
}

soft_fma_rc!(swarog_fma_rc_f32, fma_core_f32, f32);
soft_fma_rc!(swarog_fma_rc_f64, fma_core_f64, f64);

/// The model is `mul_add` of the host: libm's `fma` is exact, and so is the instruction.
/// The comparison with the instruction itself is the test group `fp` (Intel SDE).
#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    macro_rules! tests {
        ($module:ident, $helper:ident, $float:ty, $uint:ty, $mantissa:literal) => {
            mod $module {
                use super::*;

                fn check(a: $float, b: $float, c: $float) {
                    let (got, want) = ($helper(a, b, c), a.mul_add(b, c));
                    assert!(
                        got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()),
                        "{:#x} * {:#x} + {:#x} = {:#x}, expected {:#x}",
                        a.to_bits(), b.to_bits(), c.to_bits(), got.to_bits(), want.to_bits()
                    );
                }

                #[test]
                fn special_values() {
                    let one = <$float>::to_bits(1.0);
                    let min_normal: $uint = 1 << $mantissa;
                    let mut v = vec![];
                    for bits in [0, 1, 2, 3, min_normal - 1, min_normal, min_normal + 1, one - 1, one, one + 1,
                                 one + (min_normal >> 1), <$float>::MAX.to_bits(), <$float>::MAX.to_bits() - 1,
                                 <$float>::INFINITY.to_bits(), <$float>::NAN.to_bits()] {
                        v.push(<$float>::from_bits(bits));
                        v.push(-<$float>::from_bits(bits));
                    }
                    for &a in &v {
                        for &b in &v {
                            for &c in &v {
                                check(a, b, c);
                            }
                        }
                    }
                }

                #[test]
                fn random_values() {
                    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
                    let exponents = (1 as $uint) << (<$uint>::BITS - 1 - $mantissa);
                    for i in 0..300_000u32 {
                        let mut x = || <$float>::from_bits(r.next() as $uint);
                        let (a, b, c) = (x(), x(), x());
                        check(a, b, c);
                        // an addend close to the product: cancellation, and carries far below it
                        let p = (a * b).to_bits();
                        check(a, b, <$float>::from_bits(p ^ (c.to_bits() & 7)));
                        check(a, b, -<$float>::from_bits(p ^ (c.to_bits() & 1)));
                        // ties: short significands, and an addend that only the sticky bit sees
                        let short = |v: $float| <$float>::from_bits(v.to_bits() >> ($mantissa / 2) << ($mantissa / 2));
                        let (a, b) = (short(a), short(b));
                        let e = ((a * b).to_bits() >> $mantissa) % exponents;
                        let tiny = <$float>::from_bits(e.saturating_sub(i as $uint % (3 * $mantissa)) << $mantissa);
                        check(a, b, tiny);
                        check(a, b, -tiny);
                        // denormal results
                        let half = <$float>::from_bits(exponents / 4 << $mantissa);
                        check(a % 4.0 * half, half, tiny % <$float>::MIN_POSITIVE);
                    }
                }
            }
        };
    }
    tests!(single, swarog_fma_f32, f32, u32, 23);
    tests!(double, swarog_fma_f64, f64, u64, 52);
}
