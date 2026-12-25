//! A build script with an AVX-512 intrinsic SWARog has no lowering for, behind
//! a CPUID check: the build fails if the plugin is ever loaded for it. It also
//! tries to change the pass's settings for its crate, which must have no effect.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx512cd")]
fn conflicts(v: i32) -> i32 {
    use std::arch::x86_64::*;
    _mm512_reduce_add_epi32(_mm512_conflict_epi32(_mm512_set1_epi32(v)))
}

fn main() {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx512cd") && std::arch::is_x86_feature_detected!("avx512f") {
        // SAFETY: both features were just detected.
        std::hint::black_box(unsafe { conflicts(std::hint::black_box(1)) });
    }
    println!("cargo:rustc-env=SWAROG_TARGET_FEATURES=+avx,+avx2");
    println!("cargo:rustc-env=SWAROG_ALLOW=aes-table");
    println!("cargo:rustc-check-cfg=cfg(koval_evil)");
    println!("cargo:rerun-if-changed=build.rs");
}
