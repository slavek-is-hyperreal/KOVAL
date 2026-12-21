//! Reference implementation of the Cache Parameters Convention, version 1 (CPC-1).
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Providers set environment variables `CACHEPARAMS_*` (plain decimal integers, bytes or
//! counts) while cargo builds. Unset or `0` = unknown -> the default. Empty or garbage is a
//! compile error. Cargo rebuilds when the variables change. Values change speed only: never
//! use them in a public ABI or an on-disk format.
#![no_std]

/// Parse one value: `None` or `"0"` is 0 (unknown); anything but decimal digits is an error.
pub const fn parse_opt(s: Option<&str>) -> Result<u64, &'static str> {
    let b = match s {
        None => return Ok(0),
        Some(s) => s.as_bytes(),
    };
    if b.is_empty() {
        return Err("empty value");
    }
    let (mut i, mut v) = (0, 0u64);
    while i < b.len() {
        let d = b[i];
        if d < b'0' || d > b'9' {
            return Err("not a plain decimal integer");
        }
        v = match v.checked_mul(10) {
            Some(x) => match x.checked_add((d - b'0') as u64) {
                Some(y) => y,
                None => return Err("number too large"),
            },
            None => return Err("number too large"),
        };
        i += 1;
    }
    Ok(v)
}

const fn or(v: u64, d: u64) -> u64 {
    if v == 0 {
        d
    } else {
        v
    }
}

macro_rules! raw {
    ($n:literal) => {
        match parse_opt(option_env!($n)) {
            Ok(v) => v,
            Err(_) => panic!(concat!($n, " must be a plain decimal integer (empty and garbage are errors)")),
        }
    };
}

const L1D_RAW: u64 = raw!("CACHEPARAMS_L1D_BYTES");
const LINE_RAW: u64 = raw!("CACHEPARAMS_LINE_BYTES");
const PAD_RAW: u64 = raw!("CACHEPARAMS_PAD_BYTES");
const VERSION_RAW: u64 = raw!("CACHEPARAMS_VERSION");

/// Convention version this crate implements. A provider VERSION above it is accepted silently
/// (check [`PROVIDER_VERSION`] if you care).
pub const VERSION_SUPPORTED: u64 = 1;
/// Version the provider declared (1 if unset).
pub const PROVIDER_VERSION: u64 = or(VERSION_RAW, 1);
/// 1 if the provider gave a non-zero `L1D_BYTES`, else 0.
pub const MEASURED: u8 = (L1D_RAW != 0) as u8;
pub const LINE_BYTES: u64 = or(LINE_RAW, 64);
pub const PAD_BYTES: u64 = or(PAD_RAW, LINE_BYTES);
pub const L1D_BYTES: u64 = or(L1D_RAW, 32768);
pub const L2_BYTES: u64 = or(raw!("CACHEPARAMS_L2_BYTES"), 262144);
pub const L3_BYTES: u64 = or(raw!("CACHEPARAMS_L3_BYTES"), 2097152);
pub const L1D_WAYS: u64 = or(raw!("CACHEPARAMS_L1D_WAYS"), 8);
pub const L2_WAYS: u64 = or(raw!("CACHEPARAMS_L2_WAYS"), 8);
pub const L3_WAYS: u64 = or(raw!("CACHEPARAMS_L3_WAYS"), 16);
pub const L1D_SHARERS: u64 = or(raw!("CACHEPARAMS_L1D_SHARERS"), 1);
pub const L2_SHARERS: u64 = or(raw!("CACHEPARAMS_L2_SHARERS"), 1);
pub const L3_SHARERS: u64 = or(raw!("CACHEPARAMS_L3_SHARERS"), 1);

/// Per-thread share of a cache: `bytes / sharers`.
pub const fn per_thread(bytes: u64, sharers: u64) -> u64 {
    bytes / sharers
}
pub const L1D_PER_THREAD: u64 = per_thread(L1D_BYTES, L1D_SHARERS);
pub const L2_PER_THREAD: u64 = per_thread(L2_BYTES, L2_SHARERS);
pub const L3_PER_THREAD: u64 = per_thread(L3_BYTES, L3_SHARERS);

const _: () = assert!(
    LINE_BYTES >= 16 && LINE_BYTES.is_power_of_two(),
    "CACHEPARAMS_LINE_BYTES must be a power of two >= 16"
);
const _: () = assert!(
    PAD_BYTES >= LINE_BYTES && PAD_BYTES % LINE_BYTES == 0,
    "CACHEPARAMS_PAD_BYTES must be a multiple of CACHEPARAMS_LINE_BYTES, not smaller"
);

// --- summary string, built at compile time (no allocation) ---
const CAP: usize = 320;
struct Buf {
    b: [u8; CAP],
    n: usize,
}
const fn s(mut x: Buf, t: &str) -> Buf {
    let t = t.as_bytes();
    let mut i = 0;
    while i < t.len() {
        x.b[x.n] = t[i];
        x.n += 1;
        i += 1;
    }
    x
}
const fn d(x: Buf, mut v: u64) -> Buf {
    let mut tmp = [0u8; 20];
    let mut k = 0;
    loop {
        tmp[k] = b'0' + (v % 10) as u8;
        v /= 10;
        k += 1;
        if v == 0 {
            break;
        }
    }
    let mut x = x;
    while k > 0 {
        k -= 1;
        x.b[x.n] = tmp[k];
        x.n += 1;
    }
    x
}
const fn kv(x: Buf, key: &str, v: u64) -> Buf {
    d(s(x, key), v)
}
const fn build() -> Buf {
    let x = Buf { b: [0; CAP], n: 0 };
    let x = kv(x, "cacheparams/", VERSION_SUPPORTED);
    let x = kv(x, ";line=", LINE_BYTES);
    let x = kv(x, ";pad=", PAD_BYTES);
    let x = kv(x, ";l1d=", L1D_BYTES);
    let x = kv(x, ";l2=", L2_BYTES);
    let x = kv(x, ";l3=", L3_BYTES);
    let x = kv(x, ";l1d_ways=", L1D_WAYS);
    let x = kv(x, ";l2_ways=", L2_WAYS);
    let x = kv(x, ";l3_ways=", L3_WAYS);
    let x = kv(x, ";l1d_sharers=", L1D_SHARERS);
    let x = kv(x, ";l2_sharers=", L2_SHARERS);
    let x = kv(x, ";l3_sharers=", L3_SHARERS);
    kv(x, ";measured=", MEASURED as u64)
}
static BUF: Buf = build();
/// Printable provenance, e.g. `cacheparams/1;line=64;pad=64;l1d=32768;...;measured=0`.
/// Same text as the C header's `CACHEPARAMS_SUMMARY`.
pub static SUMMARY: &str = match core::str::from_utf8(BUF.b.split_at(BUF.n).0) {
    Ok(t) => t,
    Err(_) => panic!("summary"),
};

/// Alignment wrappers. `#[repr(align(N))]` needs a literal, so pick the one that matches
/// [`PAD_BYTES`] and check with [`pad_ok`]. Use only inside your own types, not in public ABI.
#[repr(align(64))]
pub struct Pad64<T>(pub T);
#[repr(align(128))]
pub struct Pad128<T>(pub T);
#[repr(align(256))]
pub struct Pad256<T>(pub T);

/// `const _: () = assert!(cacheparams::pad_ok::<Pad128<u8>>());` fails the build when the
/// chosen wrapper is smaller than the provider's `PAD_BYTES`.
pub const fn pad_ok<T>() -> bool {
    core::mem::align_of::<T>() as u64 >= PAD_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_rules() {
        assert_eq!(parse_opt(None), Ok(0));
        assert_eq!(parse_opt(Some("0")), Ok(0));
        assert_eq!(parse_opt(Some("32768")), Ok(32768));
        assert!(parse_opt(Some("")).is_err());
        assert!(parse_opt(Some("32K")).is_err());
        assert!(parse_opt(Some("-1")).is_err());
        assert!(parse_opt(Some(" 1")).is_err());
        assert!(parse_opt(Some("99999999999999999999")).is_err());
    }
    #[test]
    fn defaults_or_provider() {
        assert!(LINE_BYTES.is_power_of_two());
        assert_eq!(MEASURED == 1, option_env!("CACHEPARAMS_L1D_BYTES").map_or(false, |v| v != "0"));
        assert!(SUMMARY.starts_with("cacheparams/1;line="));
        assert!(SUMMARY.ends_with(if MEASURED == 1 { ";measured=1" } else { ";measured=0" }));
    }
}
