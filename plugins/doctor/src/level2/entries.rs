//! What is proven at the entry of every function, for the first proof.
//!
//! The flow analysis and the references (`Solver::incoming`) show the calls and
//! jumps that are instructions. A test counts only when nothing else leads
//! past it, so here the file is asked for every other way in, with the means
//! of the second proof (`origin`): what runs into a function, handlers of
//! exceptions, words and offsets in data, slots of the GOT, names that other
//! modules can look up, bytes that are not decoded for certain. And for every
//! other way to write a flag that is followed.

use super::origin::{keep, Computed, Holds, Incomplete, No, Refusal, Way, Word};
use super::*;

pub(super) struct Entries {
    pub(super) incoming: Incoming,
    pub(super) selected: Selected,
    /// Why nothing is proven at the entry of a unit.
    pub(super) open: HashMap<usize, Option<Reason>>,
    /// What is proven there.
    pub(super) entry: HashMap<usize, Facts>,
    refused: HashMap<usize, Refusal>,
    /// Flags that something unseen could write: (object, what).
    flags: Vec<(u64, u64)>,
}

/// What holds at the entry of every unit: start from "everything", and weaken.
fn solve(entry: &mut HashMap<usize, Facts>, incoming: &Incoming) {
    let none = Vec::new();
    loop {
        let mut changed = false;
        let keys: Vec<usize> = entry.keys().copied().collect();
        for u in keys {
            if entry[&u] == 0 {
                continue;
            }
            let n = incoming.get(&u).unwrap_or(&none).iter().fold(
                IMPOSSIBLE,
                // A call the analysis never reached proves nothing.
                |a, (g, _, p)| a & p.map_or(0, |p| p | entry.get(g).copied().unwrap_or(0)),
            );
            if n != entry[&u] {
                entry.insert(u, n);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // A group of functions only reached from itself.
    for x in entry.values_mut() {
        if cpu::impossible(*x) {
            *x = 0;
        }
    }
}

impl Solver<'_> {
    /// Entry facts for the functions of `needs` and all that call them.
    pub(super) fn entries(&self, needs: &[Need]) -> Result<Entries, Incomplete> {
        let f = &self.file;
        let holds: Rc<Holds> = self.holds();
        let words: &[Word] = holds.words.as_ref().map_err(|e| *e)?;
        let computed: &Computed = holds.computed.as_ref().map_err(|e| *e)?;
        let unwound = holds.unwound.as_ref().map_err(|e| *e)?;
        let outside = self.outside(&unwound.entered);
        if let Some(at) = self.seen.here.or(computed.lost) {
            return Err(Incomplete::Computed(at));
        }
        let taken = self.taken();
        let (mut incoming, selected) = self.incoming();
        let mut refused: HashMap<usize, Refusal> = self.middles();
        let mut ask = |u: usize, incoming: &mut Incoming| {
            let (edges, no) = self.ways(u, words, &unwound.pads, computed, &outside);
            // The other edges are in `incoming`, or followed as values.
            let more = edges.iter().filter(|e| matches!(e.way, Way::Runs | Way::Pad));
            incoming.entry(u).or_default().extend(more.map(|e| (e.from, e.ip, Some(e.facts))));
            let mut old = refused.remove(&u);
            if let Some(no) = no {
                keep(&mut old, no);
            }
            refused.extend(old.map(|r| (u, r)));
            old
        };
        let mut open: HashMap<usize, Option<Reason>> = HashMap::new();
        let mut entry: HashMap<usize, Facts> = HashMap::new();
        let mut todo: Vec<usize> = needs.iter().filter_map(|n| n.function.map(|i| f.unit_of[i])).collect();
        while let Some(u) = todo.pop() {
            if entry.contains_key(&u) {
                continue;
            }
            let no = ask(u, &mut incoming);
            let why = self.open(u, &taken).or_else(|| no.map(|r| self.refusal(&r)));
            let calls = &incoming[&u];
            let start = if why.is_some() || calls.is_empty() {
                0
            } else {
                todo.extend(calls.iter().map(|c| c.0));
                IMPOSSIBLE
            };
            entry.insert(u, start);
            open.insert(u, why);
        }
        // What a flag says is worth what the code that sets it is worth, and
        // a selection what its resolver is.
        let others: BTreeSet<usize> = self.setters().into_iter().chain(f.resolvers.iter().copied()).collect();
        for u in others.iter().filter(|u| !entry.contains_key(u)) {
            ask(*u, &mut incoming);
        }
        solve(&mut entry, &incoming);
        // The bytes of the whole file, only for what would count.
        let tests = |u: &usize| self.results.get(u).is_some_and(|o| {
            o.segments.values().map(|s| s.1).chain(o.out.values().copied()).any(|p| cpu::features(p) != 0)
        });
        let used: BTreeSet<usize> = entry
            .iter()
            .filter(|(u, p)| **p != 0 || tests(u))
            .map(|(u, _)| *u)
            .chain(others)
            .filter(|u| !refused.get(u).is_some_and(|r| r.inside))
            .collect();
        if !used.is_empty() {
            self.hidden(&used, words, computed, &mut refused, false)?;
            for (u, no) in &refused {
                if let Some(why) = open.get_mut(u) {
                    why.get_or_insert_with(|| self.refusal(no));
                    entry.insert(*u, 0);
                }
            }
            solve(&mut entry, &incoming);
        }
        Ok(Entries { incoming, selected, open, entry, refused, flags: self.flags_open(words, computed) })
    }

    /// Units whose code is entered behind a start by an address that the flow
    /// analysis followed, or lost sight of.
    fn middles(&self) -> HashMap<usize, Refusal> {
        let f = &self.file;
        let mut v = HashMap::new();
        let called = self.results.values().flat_map(|o| o.out.keys().copied());
        let lost = self.escapes.iter().chain(self.passed.iter().map(|x| &x.1)).map(|a| (*a, *a));
        for (at, to) in called.chain(lost) {
            if let Some(m) = f.func_at(to).filter(|m| f.fs[*m].start != to && f.derived.borrow().contains(&to)) {
                v.entry(f.unit_of[m]).or_insert(Refusal { why: No::Inner, function: m, at, inside: true });
            }
        }
        v
    }

    fn refusal(&self, r: &Refusal) -> Reason {
        let Reason { text, .. } = r.why.reason(&self.file.name(r.function), r.at, &self.file);
        let code = if r.why == No::Outside { "exported" } else { "address_taken" };
        Reason { code, text }
    }

    /// Takes back what the results rest on and `e` shows to be open. True when
    /// there was something: then everything is analysed again.
    pub(super) fn doubts(&mut self, e: &Entries) -> bool {
        let mut any = false;
        for (u, r) in e.refused.iter().filter(|(_, r)| r.inside) {
            if self.results.get(u).is_some_and(|o| o.fail.is_none()) {
                let Reason { text, .. } = r.why.reason(&self.file.name(r.function), r.at, &self.file);
                any |= self.inside.insert(*u, text).is_none();
            }
        }
        for (lo, at) in &e.flags {
            let cells: Vec<u64> = self.cells.iter().filter(|(_, (_, o))| o.lo <= *lo && *lo < o.hi).map(|(a, _)| *a).collect();
            for a in cells {
                let (_, o) = self.cells.remove(&a).expect("just listed");
                self.banned.push((o.lo, o.hi));
                self.rejected.insert(a, format!("what is at {at:#x} could write it, in a way that is not followed"));
                any = true;
            }
        }
        any
    }
}
