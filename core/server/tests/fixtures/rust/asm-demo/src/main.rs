//! The function of `bits.S` in plain Rust, and the three compiled copies compared with it.
extern "C" {
    fn by_cc(x: u32, y: u32) -> u32;
    fn by_gcc(x: u32, y: u32) -> u32;
    fn by_as(x: u32, y: u32) -> u32;
}

fn plain(x: u32, y: u32) -> u32 {
    let (mut packed, mut k) = (0, 0);
    for i in 0..32 {
        if y >> i & 1 == 1 {
            packed |= (x >> i & 1) << k;
            k += 1;
        }
    }
    let first_byte = (y & 0xff) * 0x0101_0101;
    ((x << (y & 31)) ^ packed).wrapping_add(y.leading_zeros()).wrapping_add(first_byte).swap_bytes()
}

fn main() {
    let (mut x, mut y, mut wrong) = (0x1234_5678u32, 0u32, 0);
    for _ in 0..1000 {
        for f in [by_cc, by_gcc, by_as] {
            // SAFETY: the functions take and return plain integers and keep the C ABI.
            wrong += u32::from(unsafe { f(x, y) } != plain(x, y));
        }
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        y = x ^ x >> 13;
    }
    println!("bits={} {}", usize::BITS, if wrong == 0 { "match" } else { "WRONG" });
    std::process::exit(i32::from(wrong != 0));
}
