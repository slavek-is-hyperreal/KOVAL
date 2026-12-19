//! CPUID guard detection, level 1 (heuristic, see `docs/swarog-doctor.md`).
//!
//! A function is `guarded` only with evidence: an ifunc resolver (an
//! `STT_GNU_IFUNC` symbol or the addend of an `IRELATIVE` relocation) takes
//! its address, and every other reference to it, transitively, comes from
//! functions that are themselves reached only that way. One reference from
//! anywhere else (a direct call from ordinary code, a pointer in data, an
//! export, the entry point, code outside any known function) and the
//! function is not `guarded`. A wrong `guarded` hides a crash, so every
//! doubt resolves to `unknown`.
//!
//! What this level does not check: that the resolver's condition really
//! tests the feature the function needs (a resolver that returns an AVX2
//! function without testing AVX2 is a bug this level cannot see).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    /// `call`/`jmp`/`jcc` to the target.
    Branch,
    /// The address is taken (`lea`, or an absolute immediate).
    AddrOf,
    /// A memory access at the address (data, not a function reference, but
    /// kept for completeness: it still counts as a reference).
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// Function the referencing instruction is in; `None` for code outside
    /// every known function.
    pub from: Option<usize>,
    pub to: usize,
    pub kind: RefKind,
    /// The referenced address is the start of `to`.
    pub to_start: bool,
}

/// The reference graph of one file over its functions (extents).
#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub functions: usize,
    /// Callable from other modules (exported from `.dynsym`).
    pub exported: BTreeSet<usize>,
    /// Referenced from outside the code: entry point, `DT_INIT`/`DT_FINI`,
    /// relocations other than `IRELATIVE`, pointers found in data sections.
    pub external: BTreeSet<usize>,
    /// Functions that are ifunc resolvers.
    pub resolvers: BTreeSet<usize>,
    pub edges: Vec<Edge>,
}

/// Why a function is `guarded`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    /// The resolver function.
    pub resolver: usize,
    /// The ifunc implementation the resolver selects (the function itself,
    /// or the dispatched function it is reached from).
    pub dispatched: usize,
}

/// The `guarded` functions with their evidence.
pub fn guarded(g: &Graph) -> BTreeMap<usize, Evidence> {
    // Roots: functions whose start a resolver takes the address of.
    let mut origin: BTreeMap<usize, Evidence> = BTreeMap::new();
    for e in &g.edges {
        if let Some(f) = e.from {
            if g.resolvers.contains(&f)
                && e.kind == RefKind::AddrOf
                && e.to_start
                && !g.resolvers.contains(&e.to)
            {
                origin.entry(e.to).or_insert(Evidence {
                    resolver: f,
                    dispatched: e.to,
                });
            }
        }
    }
    // Everything the roots reach through calls and jumps.
    // Only calls and jumps: a function whose address a dispatched function
    // takes may be stored and called from anywhere later.
    let mut out_edges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for e in &g.edges {
        if let (Some(f), RefKind::Branch) = (e.from, e.kind) {
            out_edges.entry(f).or_default().push(e.to);
        }
    }
    let mut queue: VecDeque<usize> = origin.keys().copied().collect();
    while let Some(f) = queue.pop_front() {
        let ev = origin[&f].clone();
        for &t in out_edges.get(&f).map(|v| v.as_slice()).unwrap_or(&[]) {
            if t != f && !g.resolvers.contains(&t) && !origin.contains_key(&t) {
                origin.insert(t, ev.clone());
                queue.push_back(t);
            }
        }
    }
    // Remove every function with a reference from outside the set, until
    // nothing changes.
    let mut set: BTreeSet<usize> = origin.keys().copied().collect();
    loop {
        let mut drop: BTreeSet<usize> = BTreeSet::new();
        for &f in &set {
            if g.exported.contains(&f) || g.external.contains(&f) {
                drop.insert(f);
            }
        }
        for e in &g.edges {
            if !set.contains(&e.to) {
                continue;
            }
            let allowed = match e.from {
                None => false,
                Some(src) if set.contains(&src) => true,
                // A resolver may take the address; calling the function
                // would run it unconditionally.
                Some(src) if g.resolvers.contains(&src) => e.kind == RefKind::AddrOf,
                Some(_) => false,
            };
            if !allowed {
                drop.insert(e.to);
            }
        }
        if drop.is_empty() {
            break;
        }
        for f in drop {
            set.remove(&f);
        }
    }
    origin
        .into_iter()
        .filter(|(f, _)| set.contains(f))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(from: Option<usize>, to: usize, kind: RefKind) -> Edge {
        Edge {
            from,
            to,
            kind,
            to_start: true,
        }
    }

    // 0 resolver, 1 avx2 impl, 2 sse2 impl, 3 helper of 1, 4 main
    fn base() -> Graph {
        Graph {
            functions: 5,
            resolvers: [0].into(),
            edges: vec![
                edge(Some(0), 1, RefKind::AddrOf),
                edge(Some(0), 2, RefKind::AddrOf),
                edge(Some(1), 3, RefKind::Branch),
                edge(Some(1), 1, RefKind::Branch),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn ifunc_targets_and_their_private_callees_are_guarded() {
        let g = guarded(&base());
        assert_eq!(g.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(
            g[&3],
            Evidence {
                resolver: 0,
                dispatched: 1
            }
        );
    }

    #[test]
    fn a_direct_call_from_ordinary_code_removes_the_guard() {
        let mut gr = base();
        gr.edges.push(edge(Some(4), 3, RefKind::Branch));
        let g = guarded(&gr);
        assert!(!g.contains_key(&3) && g.contains_key(&1));
        let mut gr = base();
        gr.edges.push(edge(Some(4), 1, RefKind::Branch));
        let g = guarded(&gr);
        // 1 is called directly; 3 is then reached from an unguarded function
        assert!(!g.contains_key(&1) && !g.contains_key(&3) && g.contains_key(&2));
    }

    #[test]
    fn exports_data_pointers_unknown_code_and_resolver_calls_remove_the_guard() {
        for f in [
            |g: &mut Graph| {
                g.exported.insert(1);
            },
            |g: &mut Graph| {
                g.external.insert(1);
            },
            |g: &mut Graph| g.edges.push(edge(None, 1, RefKind::Branch)),
            |g: &mut Graph| g.edges.push(edge(Some(0), 1, RefKind::Branch)),
        ] {
            let mut gr = base();
            f(&mut gr);
            let g = guarded(&gr);
            assert!(!g.contains_key(&1) && !g.contains_key(&3), "{:?}", gr);
        }
    }

    #[test]
    fn an_address_taken_by_a_dispatched_function_is_not_guarded() {
        let mut gr = base();
        gr.edges.push(edge(Some(1), 4, RefKind::AddrOf));
        assert!(!guarded(&gr).contains_key(&4));
    }

    #[test]
    fn no_resolver_no_guard() {
        let mut gr = base();
        gr.resolvers.clear();
        assert!(guarded(&gr).is_empty());
        // an address taken by a resolver, but not of a function start
        let mut gr = base();
        for e in &mut gr.edges {
            e.to_start = false;
        }
        assert!(guarded(&gr).is_empty());
    }
}
