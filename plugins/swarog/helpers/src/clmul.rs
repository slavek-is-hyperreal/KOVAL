// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//! Carry-less 64 x 64 -> 128 bit multiply (`pclmulqdq`) in constant time, without a loop or a
//! table.
//!
//! Method of T. Pornin (BearSSL, `ghash_ctmul64.c` and `ghash_ctmul.c`, MIT; see
//! THIRD_PARTY_NOTICES): an ordinary integer multiply of two operands that keep only every 4th
//! bit ("holes") sums the partial products of one bit position in its column; a column of at
//! most 15 terms never carries into the next kept bit, so bit `k` of the column is the XOR of its
//! terms. Each operand is split into 4 such parts (bits `i mod 4`); the product bits `k mod 4`
//! come from the 4 part pairs whose classes add up to `k mod 4`.
//!
//! - `clmul_ct64` (64-bit targets): 64 x 64 -> 64 integer multiplies give the low half; a low
//!   column has at most 15 terms. The high half is the low half of the product of the reversed
//!   operands, reversed and shifted by one. 32 multiplies.
//! - `clmul_ct32` (32-bit targets, where a 64-bit multiply is a library routine or three
//!   multiplies): 32 x 32 -> 64 multiplies (one `mul`), a column has at most 8 terms, so the
//!   whole product is exact; the 64 x 64 product by Karatsuba from 3 such products. 48
//!   multiplies.
//!
//! Constant time if the integer multiply is: true for `mul`/`imul` on Intel x86 since the
//! Pentium (BearSSL, "Constant-Time Mul").

const M0: u64 = 0x1111_1111_1111_1111;

/// Holey product: the operands split into the bits `i mod 4` (`x0..x3`, `y0..y3`, of type `$t`),
/// multiplied as `u64`; bits `k mod 4` of the result come from the pairs with `i + j = k mod 4`.
macro_rules! holey {
    ($x:expr, $y:expr, $t:ty) => {{
        let m = M0 as $t;
        let (x0, x1, x2, x3) = (($x & m) as u64, ($x & m << 1) as u64, ($x & m << 2) as u64, ($x & m << 3) as u64);
        let (y0, y1, y2, y3) = (($y & m) as u64, ($y & m << 1) as u64, ($y & m << 2) as u64, ($y & m << 3) as u64);
        let p = |a: u64, b: u64| a.wrapping_mul(b);
        let z0 = p(x0, y0) ^ p(x1, y3) ^ p(x2, y2) ^ p(x3, y1);
        let z1 = p(x0, y1) ^ p(x1, y0) ^ p(x2, y3) ^ p(x3, y2);
        let z2 = p(x0, y2) ^ p(x1, y1) ^ p(x2, y0) ^ p(x3, y3);
        let z3 = p(x0, y3) ^ p(x1, y2) ^ p(x2, y1) ^ p(x3, y0);
        z0 & M0 | z1 & M0 << 1 | z2 & M0 << 2 | z3 & M0 << 3
    }};
}

/// Low 64 bits of the carry-less product of `x` and `y` (a column has at most 15 terms).
#[inline(always)]
fn low64(x: u64, y: u64) -> u64 {
    holey!(x, y, u64)
}

/// The 64-bit carry-less product of two 32-bit values (a column has at most 8 terms).
#[inline(always)]
fn mul32(x: u32, y: u32) -> u64 {
    holey!(x, y, u32)
}

#[no_mangle]
#[allow(improper_ctypes_definitions)] // u128: an LLVM i128, used only inside the plugin
pub extern "C" fn swarog_clmul_ct64(x: u64, y: u64) -> u128 {
    let hi = low64(x.reverse_bits(), y.reverse_bits()).reverse_bits() >> 1;
    (hi as u128) << 64 | low64(x, y) as u128
}

#[no_mangle]
#[allow(improper_ctypes_definitions)] // u128: an LLVM i128, used only inside the plugin
pub extern "C" fn swarog_clmul_ct32(x: u64, y: u64) -> u128 {
    let (x0, x1, y0, y1) = (x as u32, (x >> 32) as u32, y as u32, (y >> 32) as u32);
    let lo = mul32(x0, y0);
    let hi = mul32(x1, y1);
    let mid = mul32(x0 ^ x1, y0 ^ y1) ^ lo ^ hi;
    (hi as u128) << 64 ^ (mid as u128) << 32 ^ lo as u128
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(x: u64, y: u64) -> u128 {
        (0..64).filter(|i| y >> i & 1 != 0).fold(0, |r, i| r ^ (x as u128) << i)
    }

    fn check(x: u64, y: u64) {
        let want = model(x, y);
        assert_eq!(swarog_clmul_ct64(x, y), want, "ct64 {x:#x} {y:#x}");
        assert_eq!(swarog_clmul_ct32(x, y), want, "ct32 {x:#x} {y:#x}");
    }

    #[test]
    fn edge_values() {
        let mut v = vec![0, !0, M0, M0 << 3, 0x5555_5555_5555_5555, !0 >> 1];
        for i in 0..64 {
            v.push(1 << i);
            v.push(!(1u64 << i));
            v.push((1u64 << i).wrapping_sub(1));
        }
        for &x in &v {
            for &y in &v {
                check(x, y);
            }
        }
    }

    #[test]
    fn random() {
        // SWAROG_CLMUL_N: number of pairs (default 10^6)
        let n: u64 = std::env::var("SWAROG_CLMUL_N").ok().and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            s.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        for t in 0..n {
            let (mut x, mut y) = (next(), next());
            if t % 4 == 1 {
                x &= next() & next(); // sparse
                y |= next() | next(); // dense
            }
            check(x, y);
        }
    }
}
