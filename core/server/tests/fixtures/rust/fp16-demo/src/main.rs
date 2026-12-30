// SPDX-License-Identifier: MIT
//! Half-precision kernels compared with known bits. Prints "match" when every value is right.
use std::arch::x86_64::*;

/// `(a * b + c) / d`, the product and the sum with one rounding, and the square root of that.
#[target_feature(enable = "avx512fp16,avx512bw,avx512vl")]
#[inline(never)]
fn kernel(v: &[[u16; 32]; 4]) -> [[u16; 32]; 2] {
    let load = |x: &[u16; 32]| unsafe { _mm512_castsi512_ph(_mm512_loadu_si512(x.as_ptr().cast())) };
    let q = _mm512_div_ph(_mm512_fmadd_ph(load(&v[0]), load(&v[1]), load(&v[2])), load(&v[3]));
    let mut out = [[0u16; 32]; 2];
    unsafe {
        _mm512_storeu_si512(out[0].as_mut_ptr().cast(), _mm512_castph_si512(q));
        _mm512_storeu_si512(out[1].as_mut_ptr().cast(), _mm512_castph_si512(_mm512_sqrt_ph(q)));
    }
    out
}

fn main() {
    // a, b, c, d, the quotient, its root
    let rows: [[u16; 6]; 5] = [
        [0x4000, 0x4200, 0x4100, 0x3c00, 0x4840, 0x41d5], // 2 * 3 + 2.5 = 8.5, root 2.9155
        [0x3c20, 0x3c10, 0x0001, 0x3c00, 0x3c31, 0x3c18], // two roundings would give 3c30
        [0x4000, 0x4000, 0x0000, 0x4200, 0x3d55, 0x3c9e], // 4 / 3
        [0x7bff, 0x4000, 0x0000, 0x3c00, 0x7c00, 0x7c00], // overflow
        [0x3c00, 0x4000, 0x4000, 0x3c00, 0x4400, 0x4000], // 4, root 2
    ];
    let mut v = [[0u16; 32]; 4];
    for i in 0..32 {
        for k in 0..4 {
            v[k][i] = std::hint::black_box(rows[i % 5][k]);
        }
    }
    let r = unsafe { kernel(&v) };
    let bad = (0..32).filter(|&i| r[0][i] != rows[i % 5][4] || r[1][i] != rows[i % 5][5]).count();
    for i in 0..5 {
        println!("{:04x} {:04x}", r[0][i], r[1][i]);
    }
    println!("{}", if bad == 0 { "match" } else { "MISMATCH" });
    std::process::exit((bad != 0) as i32);
}
