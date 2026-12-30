// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The AMX intrinsics of core::arch (tile numbers and the tile type) against Intel SDE. Prints one hash per
// family.
#![feature(x86_amx_intrinsics)]
use std::arch::x86_64::*;

extern "C" {
    fn syscall(n: i64, ...) -> i64;
}

struct Rng(u64);
impl Rng {
    fn fill(&mut self, p: &mut [u8]) {
        for b in p {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *b = (self.0 >> 56) as u8;
        }
    }
}
fn hash(h: u64, p: &[u8]) -> u64 {
    p.iter().fold(h, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

#[repr(C, align(64))]
struct Buf([u8; 1024]);

#[target_feature(enable = "amx-tile,amx-int8")]
unsafe fn numbers(cfg: &[u8; 64], a: &Buf, b: &Buf, c: &Buf, out: &mut Buf, second: &mut Buf, image: &mut [u8; 64]) {
    _tile_loadconfig(cfg.as_ptr());
    _tile_loadd::<0>(c.0.as_ptr(), 64);
    _tile_loadd::<1>(a.0.as_ptr(), 64);
    _tile_stream_loadd::<2>(b.0.as_ptr(), 64);
    _tile_zero::<3>();
    _tile_dpbssd::<0, 1, 2>();
    _tile_dpbsud::<0, 1, 2>();
    _tile_dpbusd::<0, 1, 2>();
    _tile_dpbuud::<0, 1, 2>();
    _tile_dpbusd::<3, 1, 2>();
    _tile_stored::<0>(out.0.as_mut_ptr(), 64);
    _tile_storeconfig(image.as_mut_ptr());
    _tile_stored::<3>(second.0.as_mut_ptr(), 64);
    _tile_release();
}

#[target_feature(enable = "amx-tile,amx-int8")]
unsafe fn values(m: u16, k: u16, n: u16, form: u32, a: &Buf, b: &Buf, c: &Buf, out: &mut Buf) {
    let shaped = |rows: u16, colsb: u16| {
        let mut t: __tile1024i = unsafe { std::mem::zeroed() };
        t.rows = rows;
        t.colsb = colsb;
        t
    };
    let mut x = shaped(m, 4 * k);
    let mut y = shaped(k, 4 * n);
    let mut z = shaped(m, 4 * n);
    __tile_loadd(&mut x, a.0.as_ptr(), 64);
    __tile_stream_loadd(&mut y, b.0.as_ptr(), 64);
    if form & 4 == 0 {
        __tile_loadd(&mut z, c.0.as_ptr(), 64);
    } else {
        __tile_zero(&mut z);
    }
    match form & 3 {
        0 => __tile_dpbssd(&mut z, x, y),
        1 => __tile_dpbsud(&mut z, x, y),
        2 => __tile_dpbusd(&mut z, x, y),
        _ => __tile_dpbuud(&mut z, x, y),
    }
    __tile_stored(out.0.as_mut_ptr(), 64, z);
}

fn main() {
    unsafe { syscall(158, 0x1023i64, 18i64) }; // ask for tile data; a lowered program is told no
    let mut r = Rng(1);
    let (mut a, mut b, mut c) = (Buf([0; 1024]), Buf([0; 1024]), Buf([0; 1024]));
    let (mut h1, mut h2) = (0u64, 0u64);
    for i in 0..300u32 {
        r.fill(&mut a.0);
        r.fill(&mut b.0);
        r.fill(&mut c.0);
        let mut pick = [0u8; 3];
        r.fill(&mut pick);
        let (m, k, n) = (1 + pick[0] as u16 % 16, 1 + pick[1] as u16 % 16, 1 + pick[2] as u16 % 16);
        let mut cfg = [0u8; 64];
        cfg[0] = 1;
        for (t, (rows, cols)) in [(m, n), (m, k), (k, n), (m, n)].into_iter().enumerate() {
            cfg[48 + t] = rows as u8;
            cfg[16 + 2 * t] = 4 * cols as u8;
        }
        let mut out = Buf([0xee; 1024]);
        let mut image = [0u8; 64];
        let mut second = Buf([0xee; 1024]);
        unsafe { numbers(&cfg, &a, &b, &c, &mut out, &mut second, &mut image) };
        h1 = hash(hash(hash(h1, &out.0), &second.0), &image);
        let mut out = Buf([0xee; 1024]);
        unsafe { values(m, k, n, i % 8, &a, &b, &c, &mut out) };
        h2 = hash(h2, &out.0);
    }
    println!("numbers {h1:016x}\nvalues {h2:016x}");
}
