use std::hint::black_box;

fn hash(h: u32, v: &[i32; 8]) -> u32 {
    v.iter().fold(h, |h, x| (h ^ *x as u32).wrapping_mul(0x0100_0193))
}

fn main() {
    assert_eq!(host_macro::answer!(), 42);
    let (mut simd, mut scalar) = (0x811c_9dc5u32, 0x811c_9dc5u32);
    let mut s = 0x2545_f491u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as i32
    };
    for _ in 0..10_000 {
        let a: [i32; 8] = black_box(std::array::from_fn(|_| next()));
        // Shift counts 0..=39: counts of 32 and more must give 0.
        let c: [i32; 8] = black_box(std::array::from_fn(|_| (next() as u32 % 40) as i32));
        // SAFETY: not safe on a CPU without AVX2, on purpose; SWARog makes it so.
        simd = hash(simd, &unsafe { avx2_kernels::kernel_avx2(&a, &c) });
        scalar = hash(scalar, &avx2_kernels::kernel_scalar(&a, &c));
    }
    // Set by the wrapper of the override test; must never appear.
    let wrapper = if cfg!(koval_evil) { "project-wrapper" } else { "image-wrapper" };
    println!("avx2-demo {wrapper} simd={simd:08x} scalar={scalar:08x} {}", if simd == scalar { "match" } else { "MISMATCH" });
    std::process::exit((simd != scalar) as i32);
}
