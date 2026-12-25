//! The strict zip: stored entries only, sorted as the file list, with fixed
//! values everywhere. One list has one possible zip, so there is no second
//! reading; a reader computes the bytes and compares.

const VERSION_NEEDED: u16 = 10;
/// 1980-01-01, the first day a zip can name.
const DATE: u16 = 0x0021;
/// Made on Unix, version 1.0 of the format.
const MADE_BY: u16 = 0x030A;
/// A plain file with mode 0644.
const ATTRIBUTES: u32 = 0x81A4_0000;

pub const LOCAL_LEN: usize = 30;
pub const CENTRAL_LEN: usize = 46;
pub const END_LEN: usize = 22;
/// Where the CRC-32 stands in a local header.
pub const LOCAL_CRC: std::ops::Range<usize> = 14..18;

fn put16(v: &mut Vec<u8>, n: u16) {
    v.extend_from_slice(&n.to_le_bytes());
}

fn put32(v: &mut Vec<u8>, n: u32) {
    v.extend_from_slice(&n.to_le_bytes());
}

/// The values that the local header and the central record share. Names are
/// at most 8 parts of 64 characters and sizes below 2 GiB: both fit.
fn common(v: &mut Vec<u8>, name: &str, size: u32, crc: u32) {
    for n in [VERSION_NEEDED, 0, 0, 0, DATE] {
        put16(v, n);
    }
    put32(v, crc);
    put32(v, size);
    put32(v, size);
    put16(v, name.len() as u16);
    put16(v, 0);
}

pub fn local_header(name: &str, size: u32, crc: u32) -> Vec<u8> {
    let mut v = b"PK\x03\x04".to_vec();
    common(&mut v, name, size, crc);
    v.extend_from_slice(name.as_bytes());
    v
}

pub fn central_record(name: &str, size: u32, crc: u32, offset: u32) -> Vec<u8> {
    let mut v = b"PK\x01\x02".to_vec();
    put16(&mut v, MADE_BY);
    common(&mut v, name, size, crc);
    // comment length, disk, internal attributes
    for n in [0, 0, 0] {
        put16(&mut v, n);
    }
    put32(&mut v, ATTRIBUTES);
    put32(&mut v, offset);
    v.extend_from_slice(name.as_bytes());
    v
}

pub fn end_record(count: u16, size: u32, offset: u32) -> Vec<u8> {
    let mut v = b"PK\x05\x06".to_vec();
    for n in [0, 0, count, count] {
        put16(&mut v, n);
    }
    put32(&mut v, size);
    put32(&mut v, offset);
    put16(&mut v, 0);
    v
}

/// The length of the zip of `files` (name, size). Saturates, so that any
/// input gives a number that a limit can refuse.
pub fn length<'a>(files: impl Iterator<Item = (&'a str, u64)>) -> u64 {
    files.fold(END_LEN as u64, |n, (name, size)| n.saturating_add((LOCAL_LEN + CENTRAL_LEN + 2 * name.len()) as u64).saturating_add(size))
}

/// CRC-32 as zip uses it (IEEE 802.3, reflected).
#[derive(Debug, Clone, Copy)]
pub struct Crc32(u32);

const TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

impl Default for Crc32 {
    fn default() -> Self {
        Crc32(!0)
    }
}

impl Crc32 {
    pub fn update(&mut self, data: &[u8]) {
        for b in data {
            self.0 = TABLE[usize::from(self.0 as u8 ^ b)] ^ (self.0 >> 8);
        }
    }

    pub fn finish(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check value of CRC-32/ISO-HDLC.
    #[test]
    fn crc32_check_value() {
        let mut c = Crc32::default();
        c.update(b"1234");
        c.update(b"56789");
        assert_eq!(c.finish(), 0xCBF4_3926);
    }
}
