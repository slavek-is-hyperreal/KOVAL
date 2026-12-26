//! Reads DEFLATE data (RFC 1951). The advisory exports are zip files, and
//! nothing in the server's dependencies unpacks them. The input is foreign:
//! every index is checked, and the output has a limit set by the caller.

const MAX_BITS: usize = 15;
const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DISTANCE_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DISTANCE_EXTRA: [u32; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

type Res<T> = Result<T, &'static str>;
const ENDS: &str = "the compressed data ends early";

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Res<u32> {
        while self.count < n {
            let byte = *self.data.get(self.at).ok_or(ENDS)?;
            self.at += 1;
            self.held |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let out = self.held & ((1 << n) - 1);
        self.held >>= n;
        self.count -= n;
        Ok(out)
    }
}

/// A canonical Huffman code: how many codes each length has, and the symbols
/// in the order of their codes.
struct Code {
    count: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
}

impl Code {
    /// `lengths`: the code length of each symbol, 0 for a symbol not used.
    fn new(lengths: &[u8]) -> Res<Code> {
        let mut count = [0u16; MAX_BITS + 1];
        for l in lengths {
            count[usize::from(*l)] += 1;
        }
        count[0] = 0;
        let mut left = 1i32;
        for n in &count[1..] {
            left = left * 2 - i32::from(*n);
            if left < 0 {
                return Err("a code with too many symbols");
            }
        }
        // RFC 1951 allows an unfinished code only as a single code of one bit.
        let used: u16 = count.iter().sum();
        if left > 0 && !(used == 0 || (used == 1 && count[1] == 1)) {
            return Err("an unfinished code");
        }
        let mut offsets = [0usize; MAX_BITS + 2];
        for i in 1..=MAX_BITS {
            offsets[i + 1] = offsets[i] + usize::from(count[i]);
        }
        let mut symbols = vec![0u16; usize::from(used)];
        for (symbol, l) in lengths.iter().enumerate().filter(|(_, l)| **l != 0) {
            symbols[offsets[usize::from(*l)]] = symbol as u16;
            offsets[usize::from(*l)] += 1;
        }
        Ok(Code { count, symbols })
    }

    fn read(&self, bits: &mut Bits) -> Res<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for n in &self.count[1..] {
            code |= bits.take(1)? as i32;
            let n = i32::from(*n);
            if code - n < first {
                return self.symbols.get((index + code - first) as usize).copied().ok_or("a code without a symbol");
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        Err("a code without a symbol")
    }
}

fn block(bits: &mut Bits, out: &mut Vec<u8>, max: usize, lengths: &Code, distances: &Code) -> Res<()> {
    loop {
        let symbol = usize::from(lengths.read(bits)?);
        match symbol {
            0..=255 => {
                if out.len() >= max {
                    return Err("more data than the limit");
                }
                out.push(symbol as u8);
            }
            256 => return Ok(()),
            _ => {
                let i = symbol - 257;
                let length = usize::from(*LENGTH_BASE.get(i).ok_or("a length that does not exist")?) + bits.take(LENGTH_EXTRA[i])? as usize;
                let i = usize::from(distances.read(bits)?);
                let distance = usize::from(*DISTANCE_BASE.get(i).ok_or("a distance that does not exist")?) + bits.take(DISTANCE_EXTRA[i])? as usize;
                let from = out.len().checked_sub(distance).ok_or("a distance before the start")?;
                if out.len() + length > max {
                    return Err("more data than the limit");
                }
                for k in from..from + length {
                    out.push(out[k]);
                }
            }
        }
    }
}

fn dynamic(bits: &mut Bits) -> Res<(Code, Code)> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let literals = bits.take(5)? as usize + 257;
    let distances = bits.take(5)? as usize + 1;
    let given = bits.take(4)? as usize + 4;
    if literals > 286 || distances > 30 {
        return Err("too many codes");
    }
    let mut lengths = [0u8; 19];
    for at in &ORDER[..given] {
        lengths[*at] = bits.take(3)? as u8;
    }
    let code = Code::new(&lengths)?;
    let mut all: Vec<u8> = Vec::with_capacity(literals + distances);
    while all.len() < literals + distances {
        let (value, times) = match code.read(bits)? {
            16 => (*all.last().ok_or("a repeat without a first")?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            l => (l as u8, 1),
        };
        all.extend(std::iter::repeat_n(value, times as usize));
    }
    if all.len() > literals + distances || all[256] == 0 {
        return Err("wrong code lengths");
    }
    Ok((Code::new(&all[..literals])?, Code::new(&all[literals..])?))
}

/// Blocks without any content; an honest file has one or two, to fill a byte.
const MAX_EMPTY: usize = 1024;

/// The unpacked data, at most `max` bytes.
pub fn inflate(data: &[u8], max: usize) -> Res<Vec<u8>> {
    let mut bits = Bits { data, at: 0, held: 0, count: 0 };
    let mut out = Vec::new();
    let mut fixed = None;
    let mut empty = 0;
    loop {
        let before = out.len();
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                (bits.held, bits.count) = (0, 0);
                let head = data.get(bits.at..bits.at + 4).ok_or(ENDS)?;
                let length = u16::from_le_bytes([head[0], head[1]]);
                if length != !u16::from_le_bytes([head[2], head[3]]) {
                    return Err("a stored block with a wrong length");
                }
                let from = bits.at + 4;
                let stored = data.get(from..from + usize::from(length)).ok_or(ENDS)?;
                if out.len() + stored.len() > max {
                    return Err("more data than the limit");
                }
                out.extend_from_slice(stored);
                bits.at = from + stored.len();
            }
            1 => {
                if fixed.is_none() {
                    let mut lengths = [8u8; 288];
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    fixed = Some((Code::new(&lengths)?, Code::new(&[5; 32])?));
                }
                let (literals, distances) = fixed.as_ref().expect("just made");
                block(&mut bits, &mut out, max, literals, distances)?;
            }
            2 => {
                let (literals, distances) = dynamic(&mut bits)?;
                block(&mut bits, &mut out, max, &literals, &distances)?;
            }
            _ => return Err("a block of an unknown kind"),
        }
        if last {
            return Ok(out);
        }
        empty += usize::from(out.len() == before);
        if empty > MAX_EMPTY {
            return Err("too many empty blocks");
        }
    }
}
