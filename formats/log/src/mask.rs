//! Secrets are masked before a line is written, never when it is read.
//!
//! Two kinds: secrets the server knows ([`Masker::learn`]), found also as
//! base64, percent-coded and broken over lines; and shapes. For strangers'
//! words also long random strings. A match becomes `[masked:token]`, without
//! length or digest. A plugin can still take a secret apart in ways nobody
//! guesses; therefore it is given none.

use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use koval_plugin_format::text::{clean_line, forbidden};
use std::ops::Range;

pub const MASK: &str = "[masked:token]";
/// The most characters one of a stranger's texts keeps.
pub const MAX_FOREIGN: usize = 500;
/// Shorter "secrets" would blank ordinary words.
pub const MIN_SECRET: usize = 8;
/// The most input one call looks at; [`SLACK`] more is masked and then cut
/// off, so that a secret at the edge does not leave its first half.
const MAX_INPUT: usize = 1 << 20;
const SLACK: usize = 8 * 1024;

/// Has no `Debug`: it holds secrets.
#[derive(Default, Clone)]
pub struct Masker {
    needles: Vec<Vec<u8>>,
    /// Hex forms: found in any mix of cases.
    hexes: Vec<Vec<u8>>,
    /// For the pass over a whole finished line: forms without normalisation.
    exact: Vec<String>,
}

struct View {
    text: Vec<u8>,
    /// For each byte of `text`: the range of the original it stands for.
    from: Vec<(usize, usize)>,
}

fn hexval(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// The original without what only breaks a text apart: invisible and control
/// characters (line ends), with `skip_space` all white space, and with
/// `decode` percent codes taken back.
fn view(s: &str, skip_space: bool, decode: bool) -> View {
    let b = s.as_bytes();
    let mut v = View { text: Vec::with_capacity(b.len()), from: Vec::with_capacity(b.len()) };
    let mut i = 0;
    while i < b.len() {
        if decode && b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hexval(b[i + 1]), hexval(b[i + 2])) {
                let c = h * 16 + l;
                if !(skip_space && c.is_ascii_whitespace() || c.is_ascii_control()) {
                    v.text.push(c);
                    v.from.push((i, i + 3));
                }
                i += 3;
                continue;
            }
        }
        let c = s[i..].chars().next().expect("on a boundary");
        let n = c.len_utf8();
        if c == '\t' && !skip_space {
            v.text.push(b' ');
            v.from.push((i, i + 1));
        } else if !(forbidden(c) || skip_space && c.is_whitespace()) {
            for k in 0..n {
                v.text.push(b[i + k]);
                v.from.push((i, i + n));
            }
        }
        i += n;
    }
    v
}

fn find(hay: &[u8], needle: &[u8], at: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let first = needle[0];
    (at..=hay.len() - needle.len()).find(|&i| hay[i] == first && &hay[i..i + needle.len()] == needle)
}

fn find_nocase(hay: &[u8], needle: &[u8], at: usize) -> Option<usize> {
    if hay.len() < needle.len() {
        return None;
    }
    (at..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()].eq_ignore_ascii_case(needle))
}

fn run(t: &[u8], from: usize, ok: impl Fn(u8) -> bool) -> usize {
    t[from.min(t.len())..].iter().position(|&b| !ok(b)).map_or(t.len(), |n| from + n)
}

fn word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn b64url(b: u8) -> bool {
    word(b) || b == b'-'
}

fn b64any(b: u8) -> bool {
    b64url(b) || b == b'+' || b == b'/' || b == b'='
}

/// Shapes a secret has, found in one view. Ranges are of the view.
fn shapes(t: &[u8], out: &mut Vec<Range<usize>>) {
    // Our own tokens (also break-glass) and install passes.
    for prefix in [b"koval_".as_slice(), b"kip_"] {
        let mut at = 0;
        while let Some(i) = find(t, prefix, at) {
            let end = run(t, i + prefix.len(), word);
            let tail = &t[i + prefix.len()..end];
            if tail.len() >= 8 && tail.iter().any(u8::is_ascii_digit) {
                out.push(i..end);
            }
            // A later start inside this word ends at the same place: looking
            // again would take quadratic time on a hostile text.
            at = end;
        }
    }
    // JSON web tokens.
    let mut at = 0;
    while let Some(i) = find(t, b"eyJ", at) {
        let a = run(t, i, b64url);
        if a - i >= 8 && t.get(a) == Some(&b'.') {
            let b = run(t, a + 1, b64url);
            if b - a > 4 && t.get(b) == Some(&b'.') {
                let c = run(t, b + 1, b64url);
                out.push(i..c);
                at = c;
                continue;
            }
        }
        at = a;
    }
    // Private keys in PEM form; without an end, everything after the start.
    let mut at = 0;
    while let Some(i) = find(t, b"-----BEGIN", at) {
        let head = find(t, b"-----", i + 10).map_or(t.len(), |e| e + 5);
        if find(&t[i..head], b"PRIVATE", 0).is_some() {
            let end = find(t, b"-----END", head).map_or(t.len(), |e| find(t, b"-----", e + 8).map_or(t.len(), |f| f + 5));
            out.push(i..end);
            at = end;
        } else {
            // Those dashes may begin the next marker.
            at = head.saturating_sub(5).max(i + 1);
        }
        if at >= t.len() {
            break;
        }
    }
    // `Authorization: scheme value` and bare `Bearer value`.
    for (name, header) in [(b"authorization".as_slice(), true), (b"bearer ", false), (b"basic ", false)] {
        let mut at = 0;
        while let Some(i) = find_nocase(t, name, at) {
            at = i + 1;
            let mut p = i + name.len();
            if !header {
                p = run(t, p, |b| b == b' ');
            }
            if header {
                p = run(t, p, |b| b == b' ' || b == b'"');
                if !matches!(t.get(p), Some(b':' | b'=')) {
                    continue;
                }
                p = run(t, p + 1, |b| b == b' ' || b == b'"');
                for scheme in [b"bearer".as_slice(), b"basic", b"token", b"digest"] {
                    if find_nocase(&t[p..(p + scheme.len()).min(t.len())], scheme, 0) == Some(0) {
                        p = run(t, p + scheme.len(), |b| b == b' ');
                    }
                }
            }
            let end = run(t, p, |b| !b.is_ascii_whitespace() && b != b'"' && b != b',');
            let v = &t[p..end];
            at = end.max(at);
            if !v.is_empty() && (header || v.len() >= 12 && v.iter().any(|b| !b.is_ascii_lowercase())) {
                out.push(p..end);
            }
        }
    }
    // A password in an address.
    let mut at = 0;
    while let Some(i) = find(t, b"://", at) {
        let start = i + 3;
        let end = run(t, start, |b| !b.is_ascii_whitespace() && !matches!(b, b'/' | b'?' | b'#' | b'"'));
        if let Some(a) = t[start..end].iter().rposition(|&b| b == b'@') {
            match t[start..start + a].iter().position(|&b| b == b':') {
                Some(c) => out.push(start + c + 1..start + a),
                None if a >= 8 => out.push(start..start + a),
                None => {}
            }
        }
        at = start;
    }
    // `token=…`, `"password": "…"` and their like.
    for name in ["token", "password", "passwd", "secret", "apikey", "api_key", "api-key", "key", "code", "pass", "hasło", "haslo", "signature", "sig"] {
        let mut at = 0;
        while let Some(i) = find_nocase(t, name.as_bytes(), at) {
            at = i + 1;
            let mut p = i + name.len();
            if matches!(t.get(p), Some(b'"' | b'\'')) {
                p += 1;
            }
            p = run(t, p, |b| b == b' ');
            if !matches!(t.get(p), Some(b'=' | b':')) {
                continue;
            }
            p = run(t, p + 1, |b| b == b' ');
            // A quoted value ends at its quote, a bare one at a space.
            let quote = t.get(p).copied().filter(|b| matches!(b, b'"' | b'\''));
            if quote.is_some() {
                p += 1;
            }
            let near = &t[p..t.len().min(p + 256)];
            let closed = quote.and_then(|q| near.iter().position(|&b| b == q));
            let end = match closed {
                Some(n) => p + n,
                None => run(t, p, |b| !b.is_ascii_whitespace() && !matches!(b, b'&' | b'"' | b'\'' | b',' | b';')),
            };
            at = end.max(at);
            if end - p >= 4 && !t[p..end].starts_with(b"[masked") {
                out.push(p..end);
            }
        }
    }
}

/// A letter of the alphabet of codes, in either case.
fn code_letter(b: u8) -> bool {
    b.is_ascii_alphabetic() && !matches!(b.to_ascii_uppercase(), b'I' | b'O') || matches!(b, b'2'..=b'9')
}

/// `groups` of `size` such letters with `between` from `i`, not inside a longer
/// word. Anything but capitals with dashes must hold a digit, or ordinary
/// names would go.
fn grouped(t: &[u8], i: usize, groups: usize, size: usize, between: Option<u8>) -> Option<usize> {
    let step = size + usize::from(between.is_some());
    let end = i + groups * step - usize::from(between.is_some());
    let s = t.get(i..end)?;
    let fits = s.iter().enumerate().all(|(n, &b)| match between {
        Some(mark) if n % step == size => b == mark,
        _ => code_letter(b),
    });
    let alone = (i == 0 || !b64url(t[i - 1])) && t.get(end).is_none_or(|&b| !b64url(b));
    let plain = between == Some(b'-') && !s.iter().any(u8::is_ascii_lowercase);
    (fits && alone && (plain || s.iter().any(u8::is_ascii_digit))).then_some(end)
}

/// Invitation passwords in capitals with dashes: wherever they stand.
fn passwords(t: &[u8], out: &mut Vec<Range<usize>>) {
    let letter = |b: u8| code_letter(b) && !b.is_ascii_lowercase();
    for i in 0..t.len().saturating_sub(22) {
        if t[i..i + 23].iter().enumerate().all(|(n, &b)| if n % 6 == 5 { b == b'-' } else { letter(b) }) {
            out.push(i..i + 23);
        }
    }
}

/// Pairing codes and invitation passwords as a person may type them. A code of
/// eight without any mark between is left: too many names look like it.
fn codes(t: &[u8], out: &mut Vec<Range<usize>>) {
    for i in 0..t.len() {
        for (groups, size, between) in [(4, 5, Some(b'-')), (4, 5, Some(b' ')), (1, 20, None), (2, 4, Some(b'-')), (2, 4, Some(b' '))] {
            if let Some(end) = grouped(t, i, groups, size, between) {
                out.push(i..end);
            }
        }
    }
}

fn mixed(s: &[u8]) -> bool {
    s.iter().any(u8::is_ascii_digit) && s.iter().any(u8::is_ascii_alphabetic)
}

/// Long random strings: only in strangers' words, where nothing of ours (a
/// digest, an id) is expected.
fn random(t: &[u8], out: &mut Vec<Range<usize>>) {
    let mut i = 0;
    while i < t.len() {
        if !b64any(t[i]) {
            i += 1;
            continue;
        }
        let end = run(t, i, b64any);
        let s = &t[i..end];
        let base64 = s.len() >= 32
            && mixed(s)
            && s.iter().any(u8::is_ascii_uppercase)
            && s.iter().any(u8::is_ascii_lowercase)
            && (!s.contains(&b'/') || s.contains(&b'+') || s.ends_with(b"="));
        if base64 {
            out.push(i..end);
        } else {
            // Parts of a path or of a `name=value`, one by one.
            let mut at = i;
            for part in s.split(|&b| b == b'/' || b == b'=') {
                if part.len() >= 32 && mixed(part) {
                    out.push(at..at + part.len());
                }
                at += part.len() + 1;
            }
        }
        i = end;
    }
}

fn replace(s: &str, mut ranges: Vec<Range<usize>>) -> String {
    if ranges.is_empty() {
        return s.to_string();
    }
    ranges.sort_by_key(|r| r.start);
    let mut out = String::with_capacity(s.len());
    let (mut done, mut i) = (0, 0);
    while i < ranges.len() {
        let start = ranges[i].start;
        let mut end = ranges[i].end;
        while i < ranges.len() && ranges[i].start <= end {
            end = end.max(ranges[i].end);
            i += 1;
        }
        out.push_str(&s[done..start]);
        out.push_str(MASK);
        done = end;
    }
    out.push_str(&s[done..]);
    out
}

/// The base64 characters that depend only on `secret`, wherever it stands in
/// the bytes that were encoded.
fn base64_forms(secret: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for offset in 0..3 {
        let mut bytes = vec![0u8; offset];
        bytes.extend_from_slice(secret);
        for engine in [&STANDARD_NO_PAD, &URL_SAFE_NO_PAD] {
            let enc = engine.encode(&bytes);
            let form = enc.as_bytes()[(offset * 8).div_ceil(6)..bytes.len() * 8 / 6].to_vec();
            if form.len() >= MIN_SECRET && !out.contains(&form) {
                out.push(form);
            }
        }
    }
    out
}

impl Masker {
    pub fn new() -> Masker {
        Masker::default()
    }

    /// A secret the server knows. Shorter than [`MIN_SECRET`]: ignored.
    pub fn learn(&mut self, secret: &str) {
        let squeezed = view(secret, true, false).text;
        if squeezed.len() < MIN_SECRET || self.needles.contains(&squeezed) {
            return;
        }
        let mut forms = base64_forms(secret.as_bytes());
        self.hexes.push(crate::hex(secret.as_bytes()).into_bytes());
        self.exact.push(crate::hex(secret.as_bytes()));
        self.exact.push(crate::hex(secret.as_bytes()).to_ascii_uppercase());
        for f in &forms {
            self.exact.push(String::from_utf8_lossy(f).into_owned());
        }
        self.exact.push(secret.to_string());
        forms.push(squeezed);
        self.needles.extend(forms);
    }

    fn ranges(&self, s: &str, stranger: bool) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        for (skip_space, decode) in [(true, false), (true, true), (false, false), (false, true)] {
            let v = view(s, skip_space, decode);
            let mut found: Vec<Range<usize>> = Vec::new();
            if skip_space {
                for n in &self.hexes {
                    let mut at = 0;
                    while let Some(i) = find_nocase(&v.text, n, at) {
                        found.push(i..i + n.len());
                        at = i + n.len();
                    }
                }
                for n in &self.needles {
                    let mut at = 0;
                    while let Some(i) = find(&v.text, n, at) {
                        // A base64 form has mixed characters at both edges.
                        let mut a = i;
                        let mut b = i + n.len();
                        if n.iter().all(|&c| b64any(c)) {
                            a = (i.saturating_sub(3)..i).rev().take_while(|&k| b64any(v.text[k])).last().unwrap_or(i);
                            b = run(&v.text, b, b64any).min(b + 3);
                        }
                        found.push(a..b);
                        at = i + 1;
                    }
                }
            } else {
                shapes(&v.text, &mut found);
                passwords(&v.text, &mut found);
                if stranger {
                    codes(&v.text, &mut found);
                    random(&v.text, &mut found);
                }
            }
            for r in found {
                if r.start < r.end {
                    out.push(v.from[r.start].0..v.from[r.end - 1].1);
                }
            }
        }
        // Line by line too: joining lines can glue a word to a shape.
        out
    }

    fn masked(&self, s: &str, stranger: bool) -> String {
        let mut cut = s.len().min(MAX_INPUT + SLACK);
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        let mut out = replace(&s[..cut], self.ranges(&s[..cut], stranger));
        if s.len() > MAX_INPUT {
            let mut end = MAX_INPUT.min(out.len());
            while !out.is_char_boundary(end) {
                end -= 1;
            }
            out.truncate(end);
        }
        out
    }

    /// Known secrets and shapes: for the messages and the job's log. Keeps
    /// line ends.
    pub fn text(&self, s: &str) -> String {
        self.masked(s, false)
    }

    /// Whether `s` holds nothing this would mask. For the core's own names.
    pub fn is_clean(&self, s: &str) -> bool {
        self.ranges(s, false).is_empty()
    }

    fn finish(&self, block: &str) -> String {
        // Only the start is kept, so only the start is looked at again; the
        // slack keeps a secret at the edge whole.
        let cleaned = clean_line(block, MAX_FOREIGN + SLACK);
        // Cleaning may join what was apart (runs of spaces).
        let again = self.masked(&cleaned, true);
        again.chars().take(MAX_FOREIGN).collect()
    }

    /// One text of a stranger: masked, made one clean line, cut.
    pub fn foreign(&self, s: &str) -> String {
        self.finish(&self.masked(s, true))
    }

    /// A stranger's whole output: masked as one, then cut into lines, so that
    /// a secret broken over lines does not get through. At most `max` lines;
    /// the second value counts those left out.
    pub fn foreign_lines(&self, s: &str, max: usize) -> (Vec<String>, u64) {
        let masked = self.masked(s, true);
        let mut lines = masked.lines().filter(|l| !l.trim().is_empty());
        let out: Vec<String> = lines.by_ref().take(max).map(|l| self.finish(l)).collect();
        (out, lines.count() as u64)
    }

    /// The last guard over one value of a line: known secrets as they are.
    pub fn line(&self, value: &str) -> String {
        let mut out = value.to_string();
        for e in &self.exact {
            if out.contains(e.as_str()) {
                out = out.replace(e.as_str(), MASK);
            }
        }
        out
    }
}
