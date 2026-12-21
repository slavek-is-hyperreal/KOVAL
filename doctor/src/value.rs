//! Abstract values for guard detection, level 2. The question a value
//! answers is "if this bit (or this number) is seen, which CPU facts are
//! proven?", so a feature bit can be masked, shifted, inverted, combined and
//! stored, and a later test of it still proves the same facts.

use crate::cpu::{self, Facts, IMPOSSIBLE};
use std::rc::Rc;

/// At most this many open bits are enumerated as alternatives.
const ENUM_BITS: usize = 3;
/// At most this many alternatives in `V::Set`.
const SET_MAX: usize = 10;

/// What a bit proves: (when it is 1, when it is 0). A constant 0 is
/// (`IMPOSSIBLE`, 0).
pub type BitFacts = (Facts, Facts);
pub type Bits = [BitFacts; 64];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum V {
    /// Bits known to be 0 and bits known to be 1; no facts. All bits known:
    /// a constant. None known: an unknown value.
    Known {
        z: u64,
        o: u64,
    },
    /// One of these numbers; seeing it proves the facts.
    Set(Rc<Vec<(u64, Facts)>>),
    Bits(Rc<Bits>),
    /// An address in the stack frame, relative to `base` (0: the stack
    /// pointer at entry, else the instruction that aligned it).
    Frame {
        base: u64,
        off: i64,
    },
    /// An entry of the jump table at this address (size 4 or 8).
    Table(u64, u8),
    /// Table address plus entry: a jump target.
    Target(u64),
}

pub const UNK: V = V::Known { z: 0, o: 0 };

/// Code or data addresses (and whether a frame address) that a computation
/// dropped: from here on they may be used anywhere.
#[derive(Debug, Default)]
pub struct Loss {
    pub addrs: Vec<u64>,
    pub frame: bool,
}

impl Loss {
    pub fn lose(&mut self, v: &V) {
        match v {
            V::Frame { .. } => self.frame = true,
            V::Known { .. } => self.addrs.extend(v.as_const()),
            V::Set(s) => self.addrs.extend(s.iter().map(|x| x.0)),
            _ => {}
        }
    }
}

pub fn mask(w: u32) -> u64 {
    if w >= 64 {
        !0
    } else {
        (1 << w) - 1
    }
}

const ZERO: BitFacts = (IMPOSSIBLE, 0);
const ONE: BitFacts = (0, IMPOSSIBLE);

impl V {
    pub fn c(x: u64) -> V {
        V::Known { z: !x, o: x }
    }

    /// Unknown value of `w` bits, zero-extended.
    pub fn unk(w: u32) -> V {
        V::Known { z: !mask(w), o: 0 }
    }

    pub fn as_const(&self) -> Option<u64> {
        match self {
            V::Known { z, o } if z | o == !0 => Some(*o),
            V::Set(s) if s.len() == 1 => Some(s[0].0),
            _ => None,
        }
    }

    /// The alternatives, when the value is one of a few numbers.
    pub fn alts(&self) -> Option<Vec<(u64, Facts)>> {
        match self {
            V::Set(s) => Some(s.to_vec()),
            V::Known { .. } | V::Bits(_) => {
                if let Some(c) = self.as_const() {
                    return Some(vec![(c, 0)]);
                }
                // A few open bits (a flag that starts at 0xff and becomes a
                // feature bit): every combination, each proving what its
                // bits prove.
                let b = self.bits();
                let mut base = 0u64;
                let mut open = Vec::new();
                for (i, x) in b.iter().enumerate() {
                    if *x == ONE {
                        base |= 1 << i;
                    } else if *x != ZERO {
                        open.push(i);
                    }
                }
                if open.len() > ENUM_BITS {
                    return None;
                }
                Some(
                    (0..1u64 << open.len())
                        .map(|k| {
                            open.iter().enumerate().fold((base, 0), |(v, f), (j, i)| {
                                if k >> j & 1 == 1 {
                                    (v | 1 << i, f | b[*i].0)
                                } else {
                                    (v, f | b[*i].1)
                                }
                            })
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }

    pub fn from_alts(a: Vec<(u64, Facts)>) -> V {
        let mut v: Vec<(u64, Facts)> = Vec::with_capacity(a.len());
        for (c, f) in a {
            match v.iter_mut().find(|x| x.0 == c) {
                Some(x) => x.1 &= f,
                None => v.push((c, f)),
            }
        }
        v.sort();
        match v.as_slice() {
            [] => UNK,
            [(c, 0)] => V::c(*c),
            _ if v.len() <= SET_MAX => V::Set(Rc::new(v)),
            _ => V::from_bits(&bits_of_alts(&v)),
        }
    }

    pub fn bits(&self) -> Bits {
        match self {
            V::Known { z, o } => std::array::from_fn(|i| {
                if z >> i & 1 == 1 {
                    ZERO
                } else if o >> i & 1 == 1 {
                    ONE
                } else {
                    (0, 0)
                }
            }),
            V::Set(s) => bits_of_alts(s),
            V::Bits(b) => **b,
            _ => [(0, 0); 64],
        }
    }

    pub fn from_bits(b: &Bits) -> V {
        let (mut z, mut o, mut facts) = (0, 0, false);
        for (i, x) in b.iter().enumerate() {
            if *x == ZERO {
                z |= 1 << i;
            } else if *x == ONE {
                o |= 1 << i;
            } else if *x != (0, 0) {
                facts = true;
            }
        }
        if facts {
            V::Bits(Rc::new(*b))
        } else {
            V::Known { z, o }
        }
    }

    /// Seeing some value of this proves something about the CPU.
    pub fn informative(&self) -> bool {
        match self {
            V::Set(s) => s.iter().any(|x| cpu::informative(x.1)),
            V::Bits(b) => b
                .iter()
                .any(|x| cpu::informative(x.0) || cpu::informative(x.1)),
            _ => false,
        }
    }

    /// Every fact some value of this can prove (for reports).
    pub fn all_facts(&self) -> Facts {
        let real = |f: Facts| if cpu::impossible(f) { 0 } else { f };
        match self {
            V::Set(s) => s.iter().fold(0, |a, x| a | real(x.1)),
            V::Bits(b) => b.iter().fold(0, |a, x| a | real(x.0) | real(x.1)),
            _ => 0,
        }
    }

    /// The value as seen on a path where `p` holds.
    pub fn strengthen(&self, p: Facts) -> V {
        if p == 0 {
            return self.clone();
        }
        match self {
            V::Frame { .. } | V::Table(..) | V::Target(_) => self.clone(),
            _ => match self.alts() {
                Some(a) => V::from_alts(a.into_iter().map(|(c, f)| (c, f | p)).collect()),
                None => V::from_bits(&self.bits().map(|(a, b)| (a | p, b | p))),
            },
        }
    }

    /// Either value, each seen on a path with its facts.
    pub fn join(&self, pa: Facts, o: &V, pb: Facts, l: &mut Loss) -> V {
        if self == o {
            return self.clone();
        }
        // Facts of both paths hold after the join anyway.
        let (a, b) = (self.strengthen(pa & !pb), o.strengthen(pb & !pa));
        if let (Some(x), Some(y)) = (a.alts(), b.alts()) {
            let n = x.len() + y.len();
            let mut all = x;
            all.extend(y);
            let r = V::from_alts(all);
            if n > SET_MAX && !matches!(r, V::Set(_)) {
                l.lose(&a);
                l.lose(&b);
            }
            return r;
        }
        l.lose(&a);
        l.lose(&b);
        let (x, y) = (a.bits(), b.bits());
        V::from_bits(&std::array::from_fn(|i| (x[i].0 & y[i].0, x[i].1 & y[i].1)))
    }

    /// The low `w` bits, zero-extended.
    pub fn trunc(&self, w: u32) -> V {
        if w >= 64 {
            return self.clone();
        }
        match self {
            V::Frame { .. } | V::Target(_) => V::unk(w),
            V::Table(..) => self.clone(),
            _ => self.and(&V::c(mask(w))),
        }
    }

    /// Applies `f` to the numbers, or `g` to the bits.
    fn map(&self, f: impl Fn(u64) -> u64, g: impl Fn(&Bits) -> Bits) -> V {
        match self.alts() {
            Some(a) => V::from_alts(a.into_iter().map(|(c, x)| (f(c), x)).collect()),
            None => V::from_bits(&g(&self.bits())),
        }
    }

    fn zip(
        &self,
        o: &V,
        f: impl Fn(u64, u64) -> u64,
        g: impl Fn(BitFacts, BitFacts) -> BitFacts,
    ) -> V {
        if let (Some(a), Some(b)) = (self.alts(), o.alts()) {
            return V::from_alts(pairs(&a, &b).map(|(x, y, p)| (f(x, y), p)).collect());
        }
        let (a, b) = (self.bits(), o.bits());
        V::from_bits(&std::array::from_fn(|i| g(a[i], b[i])))
    }

    pub fn and(&self, o: &V) -> V {
        self.zip(o, |a, b| a & b, |a, b| (a.0 | b.0, a.1 & b.1))
    }

    pub fn or(&self, o: &V) -> V {
        self.zip(o, |a, b| a | b, |a, b| (a.0 & b.0, a.1 | b.1))
    }

    pub fn xor(&self, o: &V) -> V {
        self.zip(
            o,
            |a, b| a ^ b,
            |a, b| ((a.0 | b.1) & (a.1 | b.0), (a.0 | b.0) & (a.1 | b.1)),
        )
    }

    pub fn not(&self, w: u32) -> V {
        self.map(
            |c| !c & mask(w),
            |b| {
                std::array::from_fn(|i| {
                    if (i as u32) < w {
                        (b[i].1, b[i].0)
                    } else {
                        ZERO
                    }
                })
            },
        )
    }

    pub fn shl(&self, n: u32, w: u32) -> V {
        self.map(
            |c| c.checked_shl(n).unwrap_or(0) & mask(w),
            |b| {
                std::array::from_fn(|i| {
                    if (i as u32) < n || i as u32 >= w {
                        ZERO
                    } else {
                        b[i - n as usize]
                    }
                })
            },
        )
    }

    pub fn shr(&self, n: u32, w: u32) -> V {
        self.trunc(w).map(
            |c| c.checked_shr(n).unwrap_or(0),
            |b| std::array::from_fn(|i| b.get(i + n as usize).copied().unwrap_or(ZERO)),
        )
    }

    /// Sign extension from `from` bits to `to` bits.
    pub fn sext(&self, from: u32, to: u32) -> V {
        if let V::Table(..) = self {
            return self.clone();
        }
        let s = 64 - from;
        self.map(
            |c| ((c << s) as i64 >> s) as u64 & mask(to),
            |b| {
                std::array::from_fn(|i| {
                    if i as u32 >= to {
                        ZERO
                    } else {
                        b[i.min(from as usize - 1)]
                    }
                })
            },
        )
    }

    pub fn sar(&self, n: u32, w: u32) -> V {
        self.sext(w, 64).map(
            |c| ((c as i64) >> n.min(63)) as u64 & mask(w),
            |b| {
                std::array::from_fn(|i| {
                    if i as u32 >= w {
                        ZERO
                    } else {
                        b[(i + n as usize).min(63)]
                    }
                })
            },
        )
    }

    /// Sum. Bits are kept as long as at most one side can have each bit set
    /// (no carry): compilers add instead of or-ing disjoint bits.
    pub fn add(&self, o: &V, w: u32) -> V {
        if o.as_const() == Some(0) {
            return self.trunc(w);
        }
        match (self, o) {
            (V::Frame { base, off }, x) | (x, V::Frame { base, off }) if w == 64 => {
                return match x.as_const() {
                    Some(c) => V::Frame {
                        base: *base,
                        off: off.wrapping_add(c as i64),
                    },
                    None => UNK,
                }
            }
            (V::Table(t, _), x) | (x, V::Table(t, _)) => {
                return if x.as_const() == Some(*t) {
                    V::Target(*t)
                } else {
                    UNK
                }
            }
            _ => {}
        }
        if let (Some(a), Some(b)) = (self.alts(), o.alts()) {
            return V::from_alts(
                pairs(&a, &b)
                    .map(|(x, y, p)| (x.wrapping_add(y) & mask(w), p))
                    .collect(),
            );
        }
        let (a, b) = (self.bits(), o.bits());
        let mut carry = false;
        V::from_bits(&std::array::from_fn(|i| {
            if i as u32 >= w {
                return ZERO;
            }
            carry |= a[i].0 != IMPOSSIBLE && b[i].0 != IMPOSSIBLE;
            if carry {
                (0, 0)
            } else {
                (a[i].0 & b[i].0, a[i].1 | b[i].1)
            }
        }))
    }

    pub fn sub(&self, o: &V, w: u32) -> V {
        if let (Some(a), Some(b)) = (self.alts(), o.alts()) {
            return V::from_alts(
                pairs(&a, &b)
                    .map(|(x, y, p)| (x.wrapping_sub(y) & mask(w), p))
                    .collect(),
            );
        }
        match (self, o.as_const()) {
            (V::Frame { base, off }, Some(c)) if w == 64 => V::Frame {
                base: *base,
                off: off.wrapping_sub(c as i64),
            },
            _ => V::unk(w),
        }
    }

    /// `w` copies of one bit (`sbb r, r`; `neg` of a 0/1 value).
    pub fn spread(b: BitFacts, w: u32) -> V {
        V::from_alts(
            vec![(mask(w), b.0), (0, b.1)]
                .into_iter()
                .filter(|x| x.1 != IMPOSSIBLE)
                .collect(),
        )
    }

    /// A 0/1 value from what each outcome proves.
    pub fn flag(t: Facts, f: Facts) -> V {
        V::spread((t, f), 1)
    }

    /// Bits `lo..lo+w` as a number.
    pub fn extract(&self, lo: u32, w: u32) -> V {
        self.shr(lo, 64).trunc(w)
    }

    /// This value with bits `lo..lo+w` replaced by `x`.
    pub fn insert(&self, lo: u32, w: u32, x: &V) -> V {
        let hole = !(mask(w).checked_shl(lo).unwrap_or(0));
        self.and(&V::c(hole)).or(&x.trunc(w).shl(lo, 64))
    }

    /// (facts when bit `i` is 1, facts when 0).
    pub fn bit(&self, i: u32) -> BitFacts {
        self.bits()[i as usize & 63]
    }

    /// (facts when equal to `c`, facts when not), on `w` bits.
    pub fn eq(&self, c: u64, w: u32) -> BitFacts {
        self.test(
            w,
            |x| x == c & mask(w),
            |b| {
                let (mut t, mut f) = (0, IMPOSSIBLE);
                for (i, x) in b.iter().enumerate().take(w as usize) {
                    let (same, other) = if c >> i & 1 == 1 { *x } else { (x.1, x.0) };
                    t |= same;
                    f &= other;
                }
                (t, f)
            },
        )
    }

    /// (facts when below `c`, facts when not), unsigned, on `w` bits.
    pub fn below(&self, c: u64, w: u32) -> BitFacts {
        let c = c & mask(w);
        self.test(
            w,
            |x| x < c,
            |b| {
                if c == 0 {
                    return (IMPOSSIBLE, 0);
                }
                // x < c: every bit of weight >= c is 0.
                // x >= c: some bit from c's top bit up is 1.
                let top = 63 - c.leading_zeros();
                let (mut t, mut f) = (0, IMPOSSIBLE);
                for (i, x) in b.iter().enumerate().take(w as usize) {
                    if 1u64 << i >= c {
                        t |= x.1;
                    }
                    if i as u32 >= top {
                        f &= x.0;
                    }
                }
                (t, f)
            },
        )
    }

    /// Facts of a test: exact for a few numbers, else from the bits.
    pub fn test(
        &self,
        w: u32,
        pred: impl Fn(u64) -> bool,
        bits: impl Fn(&Bits) -> BitFacts,
    ) -> BitFacts {
        match self.alts() {
            Some(a) => a.iter().fold((IMPOSSIBLE, IMPOSSIBLE), |(t, f), (x, p)| {
                if pred(x & mask(w)) {
                    (t & p, f)
                } else {
                    (t, f & p)
                }
            }),
            None => bits(&self.bits()),
        }
    }

    /// The value where a test on its low `w` bits had the outcome `want`.
    pub fn filter(&self, w: u32, want: bool, pred: impl Fn(u64) -> bool) -> V {
        match self {
            V::Set(s) => {
                let k: Vec<_> = s
                    .iter()
                    .filter(|x| pred(x.0 & mask(w)) == want)
                    .copied()
                    .collect();
                if k.is_empty() {
                    self.clone()
                } else {
                    V::from_alts(k)
                }
            }
            _ => self.clone(),
        }
    }
}

fn bits_of_alts(s: &[(u64, Facts)]) -> Bits {
    std::array::from_fn(|i| {
        s.iter().fold((IMPOSSIBLE, IMPOSSIBLE), |(o, z), (c, f)| {
            if c >> i & 1 == 1 {
                (o & f, z)
            } else {
                (o, z & f)
            }
        })
    })
}

fn pairs<'a>(
    a: &'a [(u64, Facts)],
    b: &'a [(u64, Facts)],
) -> impl Iterator<Item = (u64, u64, Facts)> + 'a {
    a.iter()
        .flat_map(move |x| b.iter().map(move |y| (x.0, y.0, x.1 | y.1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Facts = 1;
    const B: Facts = 2;

    /// Bit 5 proves A, bit 3 proves B, the rest of the 32 bits is unknown.
    fn reg() -> V {
        let mut b = V::unk(32).bits();
        b[5] = (A, 0);
        b[3] = (B, 0);
        V::from_bits(&b)
    }

    #[test]
    fn a_feature_bit_survives_the_ways_compilers_move_it() {
        let one = |v: V| assert_eq!(v.eq(0, 32), (0, A), "{v:?}");
        one(reg().and(&V::c(0x20)));
        one(reg().shr(5, 32).and(&V::c(1)));
        one(reg().and(&V::c(0x20)).shl(7, 32));
        one(reg().not(32).and(&V::c(0x20)).xor(&V::c(0x20)));
        assert_eq!(reg().shl(26, 32).bit(31), (A, 0));
        assert_eq!(reg().and(&V::c(0x28)).eq(0x28, 32), (A | B, 0));
        // One of two bits proves neither.
        assert_eq!(reg().and(&V::c(0x28)).eq(0, 32), (0, 0));
        // "all of these are missing from the inverse"
        assert_eq!(reg().not(32).and(&V::c(0x28)).eq(0, 32).0, A | B);
        let sum = reg()
            .and(&V::c(0x20))
            .add(&reg().and(&V::c(8)).shl(6, 32), 32);
        assert_eq!((sum.bit(5).0, sum.bit(9).0), (A, B));
    }

    #[test]
    fn joins_keep_only_what_both_paths_prove() {
        let mut l = Loss::default();
        // if (A) x = 1; else x = 0;
        let x = V::c(1).join(A, &V::c(0), 0, &mut l);
        assert_eq!(x.eq(0, 32), (0, A));
        // if (A || whatever) x = 1
        let y = x.join(0, &V::c(1), 0, &mut l);
        assert_eq!(y.eq(1, 32), (0, 0));
        assert_eq!(reg().join(0, &UNK, 0, &mut l).bit(5), (0, 0));
        assert_eq!(reg().join(0, &V::c(0), 0, &mut l).bit(5), (A, 0));
    }

    #[test]
    fn levels_and_tristate_flags() {
        // cpufeatures: 0xff until initialised, then 0 or 1.
        let v = V::from_alts(vec![(0xff, 0), (0, 0), (1, A)]);
        assert_eq!(v.eq(1, 8), (A, 0));
        assert_eq!(v.eq(0, 8), (0, 0));
        assert_eq!(v.filter(8, false, |x| x == 0xff).eq(0, 8), (0, A));
        // level 3 needs A and B, level 2 needs B
        let l = V::from_alts(vec![(0, 0), (2, B), (3, A | B)]);
        assert_eq!(l.below(2, 32), (0, B));
        assert_eq!(l.below(3, 32), (0, A | B));
    }

    #[test]
    fn an_initial_value_does_not_hide_a_later_feature_bit() {
        let mut l = Loss::default();
        let mut bit = V::c(0).bits();
        bit[0] = (A, 0);
        let v = V::c(0xff).join(0, &V::from_bits(&bit), 0, &mut l);
        assert_eq!(v.eq(1, 8), (A, 0));
        assert_eq!(v.eq(0xff, 8).0, 0);
    }

    #[test]
    fn unsigned_compare_on_bits() {
        let top = reg().shl(26, 32); // bit 31 proves A
        assert_eq!(top.below(1 << 31, 32), (0, A));
        assert_eq!(top.below(5, 32).1, 0);
        assert_eq!(V::unk(32).below(0, 32), (IMPOSSIBLE, 0));
    }

    #[test]
    fn dropped_addresses_are_reported() {
        let mut l = Loss::default();
        let _ = V::c(0x1000).join(0, &V::c(0x2000), 0, &mut l);
        assert!(l.addrs.is_empty());
        let _ = V::c(0x1000).join(0, &UNK, 0, &mut l);
        assert_eq!(l.addrs, [0x1000]);
        let _ = UNK.join(0, &V::Frame { base: 0, off: 8 }, 0, &mut l);
        assert!(l.frame);
    }
}
