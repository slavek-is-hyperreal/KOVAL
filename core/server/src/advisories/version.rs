//! Version order of each ecosystem. A version that cannot be read gives
//! `None`: the caller reports "undecided", never "not affected". Numbers are
//! compared as digit strings, so no length overflows.

use std::cmp::Ordering;

/// Longest version string that is read.
pub const MAX_VERSION_BYTES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    /// Semantic Versioning 2.0.0 (crates.io).
    Semver,
    /// `[epoch:]upstream[-revision]`, ordered as `dpkg` does.
    Debian,
}

pub fn compare(scheme: Scheme, a: &str, b: &str) -> Option<Ordering> {
    match scheme {
        Scheme::Semver => semver_cmp(&semver(a)?, &semver(b)?),
        Scheme::Debian => {
            let (a, b) = (debian(a)?, debian(b)?);
            Some(digits(a.epoch, b.epoch).then_with(|| deb_part(a.upstream, b.upstream)).then_with(|| deb_part(a.revision, b.revision)))
        }
    }
}

/// Whether `v` can be ordered in this scheme.
pub fn readable(scheme: Scheme, v: &str) -> bool {
    compare(scheme, v, v).is_some()
}

/// The version that comes right after `v`.
pub fn after(scheme: Scheme, v: &str) -> String {
    let Some(SemVer { core: [major, minor, patch], pre }) = (scheme == Scheme::Semver).then(|| semver(v)).flatten() else { return format!("{v}+~") };
    if !pre.is_empty() {
        return format!("{major}.{minor}.{patch}-{}.0", pre.join("."));
    }
    match patch.parse::<u64>().ok().and_then(|p| p.checked_add(1)) {
        Some(p) => format!("{major}.{minor}.{p}-0"),
        None => v.to_string(),
    }
}

/// Two runs of ASCII digits as numbers.
fn digits(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn numeric(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

struct SemVer<'a> {
    core: [&'a str; 3],
    pre: Vec<&'a str>,
}

fn semver(v: &str) -> Option<SemVer<'_>> {
    if v.len() > MAX_VERSION_BYTES {
        return None;
    }
    let ident = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
    let number = |s: &str| numeric(s) && (s.len() == 1 || !s.starts_with('0'));
    let (v, build) = match v.split_once('+') {
        Some((v, b)) => (v, Some(b)),
        None => (v, None),
    };
    if build.is_some_and(|b| !b.split('.').all(ident)) {
        return None;
    }
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, p.split('.').collect()),
        None => (v, Vec::new()),
    };
    if !pre.iter().all(|p: &&str| ident(p) && (!numeric(p) || number(p))) {
        return None;
    }
    let core: Vec<&str> = core.split('.').collect();
    let core: [&str; 3] = core.try_into().ok()?;
    core.iter().all(|c| number(c)).then_some(SemVer { core, pre })
}

/// Build metadata takes no part in the order.
fn semver_cmp(a: &SemVer, b: &SemVer) -> Option<Ordering> {
    let core = a.core.iter().zip(&b.core).map(|(a, b)| digits(a, b)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal);
    Some(core.then_with(|| match (a.pre.is_empty(), b.pre.is_empty()) {
        (true, true) => Ordering::Equal,
        // A release is above its pre-releases.
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a
            .pre
            .iter()
            .zip(&b.pre)
            .map(|(a, b)| match (numeric(a), numeric(b)) {
                (true, true) => digits(a, b),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => a.cmp(b),
            })
            .find(|o| o.is_ne())
            .unwrap_or_else(|| a.pre.len().cmp(&b.pre.len())),
    }))
}

struct Debian<'a> {
    epoch: &'a str,
    upstream: &'a str,
    revision: &'a str,
}

fn debian(v: &str) -> Option<Debian<'_>> {
    if v.is_empty() || v.len() > MAX_VERSION_BYTES || !v.bytes().all(|c| c.is_ascii_alphanumeric() || b".+-~:".contains(&c)) {
        return None;
    }
    let (epoch, rest) = match v.split_once(':') {
        Some((e, r)) if numeric(e) => (e, r),
        Some(_) => return None,
        None => ("0", v),
    };
    // The revision follows the last '-'.
    let (upstream, revision) = rest.rsplit_once('-').unwrap_or((rest, ""));
    (!upstream.is_empty()).then_some(Debian { epoch, upstream, revision })
}

/// `verrevcmp` of dpkg: alternating runs of non-digits and digits. In a
/// non-digit run `~` sorts before the end, then letters, then the rest.
fn deb_part(a: &str, b: &str) -> Ordering {
    fn weight(c: Option<&u8>) -> i32 {
        match c {
            Some(b'~') => -1,
            Some(c) if c.is_ascii_alphabetic() => i32::from(*c),
            Some(c) if !c.is_ascii_digit() => i32::from(*c) + 256,
            _ => 0,
        }
    }
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    let other = |s: &[u8]| s.first().is_some_and(|c| !c.is_ascii_digit());
    let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
    while !a.is_empty() || !b.is_empty() {
        while other(a) || other(b) {
            let o = weight(a.first()).cmp(&weight(b.first()));
            if o.is_ne() {
                return o;
            }
            (a, b) = (&a[a.len().min(1)..], &b[b.len().min(1)..]);
        }
        let (x, y) = (run(a), run(b));
        // ASCII digits, so both slices are valid text.
        let o = digits(std::str::from_utf8(&a[..x]).unwrap_or(""), std::str::from_utf8(&b[..y]).unwrap_or(""));
        if o.is_ne() {
            return o;
        }
        (a, b) = (&a[x..], &b[y..]);
    }
    Ordering::Equal
}
