//! One AVX2 kernel and the same computation in scalar code.
#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

/// Bytes of each 128-bit lane reversed in pairs, then lanes permuted across
/// the register, then per-element shifts.
const SHUF: [u8; 16] = [1, 0, 3, 2, 5, 4, 7, 6, 9, 8, 11, 10, 13, 12, 15, 14];
const PERM: [i32; 8] = [7, 2, 5, 0, 3, 6, 1, 4];

/// # Safety
/// The CPU must have AVX2 (or the code must be built with SWARog).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
pub unsafe fn kernel_avx2(a: &[i32; 8], count: &[i32; 8]) -> [i32; 8] {
    unsafe {
        let x = _mm256_loadu_si256(a.as_ptr().cast());
        let shuf = _mm256_broadcastsi128_si256(_mm_loadu_si128(SHUF.as_ptr().cast()));
        let x = _mm256_shuffle_epi8(x, shuf);
        let x = _mm256_permutevar8x32_epi32(x, _mm256_loadu_si256(PERM.as_ptr().cast()));
        let x = _mm256_sllv_epi32(x, _mm256_loadu_si256(count.as_ptr().cast()));
        let x = _mm256_add_epi32(x, _mm256_set1_epi32(0x1234_5678));
        let x = _mm256_max_epi32(x, _mm256_srai_epi32::<3>(x));
        let mut out = [0; 8];
        _mm256_storeu_si256(out.as_mut_ptr().cast(), x);
        out
    }
}

pub fn kernel_scalar(a: &[i32; 8], count: &[i32; 8]) -> [i32; 8] {
    let swapped = a.map(|v| {
        let b = v.to_le_bytes();
        i32::from_le_bytes([b[1], b[0], b[3], b[2]])
    });
    std::array::from_fn(|i| {
        let x = swapped[PERM[i] as usize];
        let c = count[i] as u32;
        let x = if c < 32 { x << c } else { 0 };
        let x = x.wrapping_add(0x1234_5678);
        x.max(x >> 3)
    })
}
