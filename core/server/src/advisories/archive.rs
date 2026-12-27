//! Reads the zip export of an ecosystem: `<id>.json` files, nothing else. The
//! file is foreign. Only the central directory is believed about where a file
//! stands, and the local header must agree with it; names with folders, links,
//! encryption and unknown methods are refused, and what comes out is counted.

use super::inflate::inflate;
use koval_plugin_format::zip::Crc32;

/// Bounds of one archive.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub files: usize,
    pub file_bytes: usize,
    pub total_bytes: u64,
}

#[derive(Debug)]
struct Entry<'a> {
    name: &'a str,
    method: u16,
    crc: u32,
    packed: usize,
    size: usize,
    local: usize,
}

fn part(data: &[u8], at: usize, n: usize) -> Result<&[u8], String> {
    at.checked_add(n).and_then(|end| data.get(at..end)).ok_or_else(|| "the zip file ends early".to_string())
}

fn u16_at(data: &[u8], at: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(part(data, at, 2)?.try_into().expect("two bytes")))
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(part(data, at, 4)?.try_into().expect("four bytes")))
}

fn u64_at(data: &[u8], at: usize) -> Result<usize, String> {
    let n = u64::from_le_bytes(part(data, at, 8)?.try_into().expect("eight bytes"));
    usize::try_from(n).map_err(|_| "a number in the zip file is too large".to_string())
}

const FULL_16: usize = 0xFFFF;
const FULL_32: usize = 0xFFFF_FFFF;

/// (number of entries, start of the central directory)
fn directory(data: &[u8]) -> Result<(usize, usize), String> {
    const END: usize = 22;
    let from = data.len().checked_sub(END).ok_or("not a zip file")?;
    let at = (from.saturating_sub(FULL_16)..=from)
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06") && u16_at(data, i + 20).is_ok_and(|n| i + END + usize::from(n) == data.len()))
        .ok_or("not a zip file")?;
    let count = usize::from(u16_at(data, at + 10)?);
    let start = u32_at(data, at + 16)? as usize;
    if count != FULL_16 && start != FULL_32 {
        return Ok((count, start));
    }
    // ZIP64: more than 65535 files, or 4 GiB. Its locator stands before.
    let locator = at.checked_sub(20).ok_or("a zip file without its ZIP64 end")?;
    if part(data, locator, 4)? != b"PK\x06\x07" {
        return if count == FULL_16 { Ok((count, start)) } else { Err("a zip file without its ZIP64 end".to_string()) };
    }
    let end = u64_at(data, locator + 8)?;
    if part(data, end, 4)? != b"PK\x06\x06" {
        return Err("a zip file without its ZIP64 end".to_string());
    }
    Ok((u64_at(data, end.saturating_add(32))?, u64_at(data, end.saturating_add(48))?))
}

fn entry(data: &[u8], at: usize) -> Result<(Entry<'_>, usize), String> {
    if part(data, at, 4)? != b"PK\x01\x02" {
        return Err("a wrong record in the list of the zip file".to_string());
    }
    let flags = u16_at(data, at + 8)?;
    let method = u16_at(data, at + 10)?;
    let (names, extras, comment) = (usize::from(u16_at(data, at + 28)?), usize::from(u16_at(data, at + 30)?), usize::from(u16_at(data, at + 32)?));
    let name = std::str::from_utf8(part(data, at + 46, names)?).map_err(|_| "a file name that is not text")?;
    let shown = super::database::clean(name, 64);
    let id = name.strip_suffix(".json").filter(|id| super::database::file_id_ok(id)).ok_or_else(|| format!("{shown:?} is not the name of an entry"))?;
    // Bit 0 and 6: encrypted. Unix links would carry a mode of 0o12xxxx.
    if flags & 0x41 != 0 || !matches!(method, 0 | 8) || u32_at(data, at + 38)? >> 28 == 0xA {
        return Err(format!("{shown:?}: encrypted, a link, or packed in a way that is not read"));
    }
    let mut sizes = [u32_at(data, at + 24)? as usize, u32_at(data, at + 20)? as usize, u32_at(data, at + 42)? as usize];
    if sizes.contains(&FULL_32) {
        let extra = part(data, at + 46 + names, extras)?;
        let mut i = 0;
        while i + 4 <= extra.len() {
            let (tag, length) = (u16_at(extra, i)?, usize::from(u16_at(extra, i + 2)?));
            let body = part(extra, i + 4, length)?;
            if tag == 1 {
                let mut next = 0;
                for s in sizes.iter_mut().filter(|s| **s == FULL_32) {
                    *s = u64_at(body, next)?;
                    next += 8;
                }
                break;
            }
            i += 4 + length;
        }
    }
    let [size, packed, local] = sizes;
    Ok((Entry { name: id, method, crc: u32_at(data, at + 16)?, packed, size, local }, at + 46 + names + extras + comment))
}

/// Calls `take(id, content)` for every file of the archive.
pub fn each<'a>(data: &'a [u8], bounds: &Bounds, mut take: impl FnMut(&'a str, Vec<u8>) -> Result<(), String>) -> Result<usize, String> {
    let (count, mut at) = directory(data)?;
    if count > bounds.files {
        return Err(format!("more than {} files in the zip file", bounds.files));
    }
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    let mut packed_total = 0usize;
    for _ in 0..count {
        let (e, next) = entry(data, at)?;
        at = next;
        if !seen.insert(e.name) {
            return Err(format!("{}: twice in the zip file", e.name));
        }
        if part(data, e.local, 4)? != b"PK\x03\x04" {
            return Err(format!("{}: not where the zip file says", e.name));
        }
        let (names, extras) = (usize::from(u16_at(data, e.local + 26)?), usize::from(u16_at(data, e.local + 28)?));
        if part(data, e.local + 30, names)?.strip_suffix(b".json") != Some(e.name.as_bytes()) {
            return Err(format!("{}: two names in the zip file", e.name));
        }
        if e.size > bounds.file_bytes {
            return Err(format!("{}: larger than {} bytes", e.name, bounds.file_bytes));
        }
        total += e.size as u64;
        if total > bounds.total_bytes {
            return Err(format!("more than {} bytes in the zip file", bounds.total_bytes));
        }
        // Each byte of the archive is unpacked once: files that share their
        // bytes would make endless work of a short archive.
        packed_total = packed_total.saturating_add(e.packed);
        if packed_total > data.len() {
            return Err("the files of the zip file are larger than itself".to_string());
        }
        if e.method == 0 && e.packed != e.size {
            return Err(format!("{}: the content is not what the zip file says", e.name));
        }
        let packed = part(data, e.local + 30 + names + extras, e.packed)?;
        let content = match e.method {
            0 => packed.to_vec(),
            _ => inflate(packed, e.size).map_err(|why| format!("{}: {why}", e.name))?,
        };
        let mut crc = Crc32::default();
        crc.update(&content);
        if content.len() != e.size || crc.finish() != e.crc {
            return Err(format!("{}: the content is not what the zip file says", e.name));
        }
        take(e.name, content)?;
    }
    Ok(count)
}
