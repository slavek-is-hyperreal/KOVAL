//! A static library with instructions the target cannot execute is left out
//! of the result instead of failing a job whose programs pass on their own.
//!
//! An `.a` is not linked, so no CPUID guard can be proven in it; what was
//! linked from it into a program or a shared library is scanned there. The job
//! still fails when the project or the request names the library, or when
//! nothing else would be returned.

use serde::Serialize;

use crate::said::{said, Said};

use crate::swarog::ScanResult;

/// A static library that is not in the result (job metadata and provenance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub file: String,
    /// Instructions outside the target; 0 when the library could not be
    /// scanned at all.
    pub instructions: u64,
    /// Why the first of them is not accepted, or why it cannot be scanned.
    pub reason: Said,
}

impl LeftOut {
    pub fn warning(&self) -> Said {
        let what = if self.instructions == 0 {
            said!("it cannot be scanned")
        } else {
            said!("{instructions} instruction(s) the target cannot execute, with no provable guard", instructions = self.instructions)
        };
        said!("{file} is not in the result: {what} (first: {reason}). Programs and shared libraries linked with it are checked on their own; \
             pkg-config or CMake files of the project may still name it", file = self.file, what, reason = self.reason)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    /// Only static libraries are in the way, and they can be left out.
    LeaveOut(Vec<LeftOut>),
    Dirty,
}

/// `remaining`: the scan after proofs and exceptions. `unreadable`: static
/// libraries that could not be scanned, with the reason. `files`: everything
/// the build returned. `named`: whether the project or the request asks for
/// this file.
pub fn verdict(remaining: &[ScanResult], unreadable: &[(String, Said)], files: &[String], named: &dyn Fn(&str) -> bool) -> Verdict {
    let outside = remaining.iter().filter(|r| r.outside > 0).map(|r| {
        let reason = r.violations.first().map_or_else(Said::default, |v| {
            said!("{instruction} needs {needs}: {reason}", instruction = v.instruction, needs = v.needs.join("+"), reason = v.reason.as_deref().map_or_else(|| said!("no proof"), crate::tool_words::said))
        });
        LeftOut { file: r.file.clone(), instructions: r.outside, reason }
    });
    let unread = unreadable.iter().map(|(file, why)| LeftOut { file: file.clone(), instructions: 0, reason: why.clone() });
    let bad: Vec<LeftOut> = outside.chain(unread).collect();
    if bad.is_empty() {
        return Verdict::Clean;
    }
    let is_bad = |f: &str| bad.iter().any(|b| b.file == f);
    // Programs are at the top; libraries under lib/ or lib64/.
    let is_result = |f: &str| {
        (!f.contains('/') && f != "koval-swarog.json") || (f.starts_with("lib") && (f.ends_with(".a") || f.contains(".so")))
    };
    let can = bad.iter().all(|b| b.file.ends_with(".a") && !named(&b.file)) && files.iter().any(|f| is_result(f) && !is_bad(f));
    if can {
        Verdict::LeaveOut(bad)
    } else {
        Verdict::Dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(file: &str) -> ScanResult {
        ScanResult { file: file.to_string(), outside: 3, ..Default::default() }
    }

    fn files(f: &[&str]) -> Vec<String> {
        f.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_unnamed_static_libraries_with_something_left_can_go() {
        let all = files(&["prog", "lib/liba.a", "lib/pkgconfig/a.pc", "include/a.h"]);
        let no = |_: &str| false;
        assert_eq!(verdict(&[], &[], &all, &no), Verdict::Clean);
        assert!(matches!(verdict(&[found("lib/liba.a")], &[], &all, &no), Verdict::LeaveOut(l) if l[0].instructions == 3));
        assert!(matches!(verdict(&[], &[("lib/liba.a".into(), "LTO".into())], &all, &no), Verdict::LeaveOut(_)));
        // A program or a shared library is never left out.
        assert_eq!(verdict(&[found("prog")], &[], &all, &no), Verdict::Dirty);
        assert_eq!(verdict(&[found("lib/liba.a"), found("prog")], &[], &all, &no), Verdict::Dirty);
        assert_eq!(verdict(&[found("lib/liba.so.1")], &[], &all, &no), Verdict::Dirty);
        // Named by the project or the request.
        assert_eq!(verdict(&[found("lib/liba.a")], &[], &all, &|f| f == "lib/liba.a"), Verdict::Dirty);
        // Nothing but headers and metadata would be left.
        let bare = files(&["lib/liba.a", "lib/pkgconfig/a.pc", "include/a.h", "koval-swarog.json"]);
        assert_eq!(verdict(&[found("lib/liba.a")], &[], &bare, &no), Verdict::Dirty);
        let two = files(&["lib/liba.a", "lib/libb.a"]);
        assert!(matches!(verdict(&[found("lib/liba.a")], &[], &two, &no), Verdict::LeaveOut(_)));
    }
}
