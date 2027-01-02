//! Polish for the sentences of our own tools that come to the server as text:
//! the doctor and the scan (a child process, or a plugin), and SWARog's reports
//! from inside the build. Also those of the sandbox and of the server's limits,
//! which pass through many hands as a `String`.
//!
//! Only a sentence that is word for word one of these is translated, whatever
//! wrote it; the names in it stay as they came. Everything else has no Polish,
//! and the clients show it as the words of the build. So nothing is ever put
//! into the mouth of a stranger, and a new version of a tool at worst says a
//! sentence in English.

use crate::said::{said, Said};
use koval_lang::{known, Arg, Text};

const KNOWN: &[&str] = &[
    // SWARog's assembler (plugins/swarog/asm).
    known!("it needs {feature} and has no replacement in assembly yet"),
    known!("it is written as raw bytes"),
    known!("it is written as rep bsr"),
    known!("without tzcnt the processor runs it as bsf"),
    known!("it is not in a section of code"),
    known!("the section is writable: the code may change itself"),
    known!("the code runs in another processor mode than the file"),
    known!("the bytes before it may be a prefix of it"),
    known!("it has a prefix"),
    known!("the unwind information is written as raw bytes (.cfi_escape)"),
    known!("its address is in a table: a handler of faults may look for it"),
    known!("LLVM's assembler does not accept it"),
    known!("the file is too large"),
    known!("the assembler option {option} is not known here"),
    known!("it took too long"),
    known!("it needs too much memory"),
    known!("reading it failed inside LLVM"),
    // The pass, about inline assembly (plugins/swarog/lib/lower/inline.inc).
    known!("it needs {feature}"),
    known!("some of its forms need {feature}"),
    known!("it is lzcnt on newer processors and bsr on this one"),
    known!("it gives another result for 0 than tzcnt"),
    known!("compilers write it for both"),
    known!("it has no replacement in inline assembly"),
    known!("assembly outside functions is not changed"),
    known!("not read: raw bytes in the code ({what})"),
    known!("not read: {what}"),
    known!("the block has more than one instruction"),
    known!("its text has more than an instruction and operands"),
    known!("it computes an address in its text"),
    known!("its operand {operand} is not read here"),
    known!("it names a register or an address itself: {what}"),
    known!("the block may leave through a jump or an exception"),
    known!("the block may leave through a jump"),
    known!("pointers are shorter than registers (x32)"),
    known!("a pointer into another segment"),
    known!("the function is naked"),
    known!("its constraints have alternatives"),
    known!("the block has more than one result"),
    known!("the type of an operand is not known"),
    known!("an operand is tied to memory"),
    known!("operand {number} does not appear in the text"),
    known!("the text names an operand that does not exist"),
    known!("the instruction does not write the result of the block"),
    known!("the result may be in memory"),
    known!("the type of the result is not an integer register"),
    known!("the instruction leaves a part of the result unwritten"),
    known!("an immediate where the instruction has none"),
    known!("an address in the text that is not read here"),
    known!("an address of another size than a pointer"),
    known!("the size of the memory operand is another one than the instruction's"),
    known!("the instruction reads a register that nothing was put into"),
    known!("a general register was expected"),
    known!("a memory operand that is not read here"),
    known!("the memory operand has another size than the instruction"),
    known!("an operand that is not a register"),
    known!("the type of an operand is not an integer register"),
    known!("the text names a register of {bits} bits, the instruction reads {wanted}"),
    known!("the instruction reads more bits than the operand has"),
    known!("the operand may be in memory and has another size than the instruction"),
    known!("the immediate operand is not a known constant"),
    known!("the immediate operand does not fit into a byte"),
    known!("the size of the instruction is not known"),
    known!("the size in the name is another one than the register's"),
    known!("the instruction has no form of this size"),
    known!("the instruction has another number of operands"),
    known!("the instruction needs a memory operand"),
    known!("an xmm operand that is not a register"),
    known!("the text names a register of another size"),
    known!("the type of an operand is not a vector of 128 bits"),
    known!("the target has no SSE2"),
    // The doctor: why no CPU test could be proven (plugins/doctor).
    known!("this file has no CPU feature test at all"),
    known!("the analysis calls this guarded on evidence the server does not accept"),
    known!("no proof was made"),
    known!("an object file is not linked: its branches lead nowhere yet"),
    known!("parts of this file could not be read, so no proof covers all of it"),
    known!("code with another calling convention (Go, Haskell) is not analysed"),
    known!("no known function of this file runs cpuid"),
    known!("no known function of this file runs cpuid: its ifunc resolvers test nothing, or take the CPU features from another module (as glibc's do)"),
    known!("the CPU feature tests of this file are too large to analyse"),
    known!("{function} is exported: any module can call it"),
    known!("the ifunc resolver {resolver} takes the address of {function}, but what it returns cannot be followed"),
    known!("the address of {function} is taken: it may be called through a pointer"),
    known!("the address of {function} is taken at {place} without a test of {feature}"),
    known!("{function} is entered from {place} without a test of {feature}"),
    known!("the address of {function} is stored in data at {address}"),
    known!("other modules or the loader can enter {function}"),
    known!("code outside every known function reaches {function} or takes its address at {address}"),
    known!("the bytes at {place} could make an address of {function} in a way that is not followed"),
    known!("{function} can be entered behind its start, through {place}"),
    known!("the program runs into bytes that do not decode, and they could take any address"),
    known!("the loader writes addresses into this file in a way that is not read"),
    known!("the tables for exceptions of this file cannot be read"),
    known!("the code at {address} computes with the address of a function"),
    known!("what is at {address} could write a flag that holds CPU features, in a way that is not followed"),
    known!("this file is too large to look for every address in it"),
    known!("a second proof would call it guarded, but it does not count yet"),
    known!("code outside every known function"),
    known!("this instruction starts inside another one: a branch leads into the middle of an instruction, or data is decoded as code"),
    known!("the analysis found no path to this code"),
    known!("the condition is never true in this file"),
    known!("no CPUID bit is known for this feature"),
    known!("the tests on the way prove {proven}, not {wanted}"),
    known!("the ifunc resolver {resolver} returns it without a test of {feature}"),
    known!("reached from {place} without a test of {feature}"),
    known!("no call to this function was found"),
    known!("runs {needs} instructions after a test of {tested}, which this target passes"),
    known!("runs {needs} instructions after a test of {tested}"),
    known!("the guard of {needs} code does not test that the operating system saves the registers (OSXSAVE and XGETBV)"),
    known!("too complex to analyse"),
    known!("undecodable bytes at {address}"),
    known!("indirect jump at {address}"),
    // The scan, and the child process that runs it.
    known!("{file}: a malformed x86 ELF file cannot be scanned"),
    known!("{file}: the file cannot be scanned in full: code branches to {address}, in an area not marked executable"),
    known!("{file}: the file cannot be scanned in full: {why}"),
    known!("{file}: too large to scan"),
    known!("{file}: member {name} holds link-time-optimisation code, which cannot be scanned (build without LTO)"),
    known!("{file}: member {name} is not an x86 object file that can be scanned"),
    known!("the time limit for all files was reached"),
    known!("the analysis and the scan disagree"),
    known!("the findings of all files together are too long"),
    known!("the analysis did not finish in {seconds} s"),
    known!("the analysis printed too much"),
    known!("the analysis printed no valid result"),
    known!("the analysis failed"),
    known!("the analysis failed ({status})"),
    known!("the job was cancelled"),
    known!("the scanner gave no proof"),
    // What ends a build from outside: the sandbox and the limits of the server.
    known!("build timed out after {seconds} s"),
    known!("build cancelled"),
    known!("job cancelled"),
    known!("build output rejected: REJECTED: {what}"),
    known!("KV-B0011: the source with its submodules and dependencies is larger than this server allows ({mib} MiB, {files} files); the administrator can raise {setting}"),
    known!("KV-B0011: fetching the source with its submodules and dependencies took longer than {seconds} s; the administrator can raise KOVAL_FETCH_TIMEOUT_SECS"),
    known!("KV-I0001: the server is low on disk space: this needs {needed} MiB free, {reserve} of them as a reserve ({setting}); tell the administrator"),
    known!("sandbox not configured: {name} must point to an existing file"),
];

/// The values of the `{names}` when `said` is this sentence.
fn fits(known: &'static str, said: &str) -> Option<Vec<(&'static str, Arg)>> {
    let (head, mut rest) = known.split_once('{').unwrap_or((known, ""));
    let mut left = said.strip_prefix(head)?;
    let mut args = Vec::new();
    while let Some((name, after)) = rest.split_once('}') {
        let (literal, next) = after.split_once('{').unwrap_or((after, ""));
        let end = if next.is_empty() { left.strip_suffix(literal)?.len() } else { left.find(literal)? };
        let value = &left[..end];
        if value.is_empty() || value.contains("; ") || value.contains('\n') {
            return None;
        }
        args.push((name, Arg::Plain(value.to_string())));
        (left, rest) = (&left[end + literal.len()..], next);
    }
    left.is_empty().then_some(args)
}

fn sentence(text: &str) -> Option<Said> {
    let args = |k: &&'static str| fits(k, text).map(|a| (*k, a));
    // The one with the fewest names is the most exact; of two, the first here.
    let (known, args) = KNOWN.iter().filter_map(args).min_by_key(|(_, a)| a.len())?;
    Some(Text::new(&crate::LANGUAGES, known, args).into())
}

/// One sentence, or several with `; ` between them, when all are known.
fn sentences(text: &str) -> Option<Said> {
    sentence(text).or_else(|| Some(Said::join(&text.split("; ").map(sentence).collect::<Option<Vec<Said>>>()?, "; ")))
}

/// What a tool says: its sentences, or those behind a code
/// (`no_guard: this file has ...`).
pub fn said(text: &str) -> Said {
    if let Some(s) = sentences(text) {
        return s;
    }
    if let Some((code, rest)) = text.split_once(": ").filter(|(c, _)| !c.is_empty() && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())) {
        if let Some(s) = sentences(rest) {
            return Said::from(format!("{code}: ")) + &s;
        }
    }
    text.into()
}

/// The answer that did not come: `isaguard::Failure`.
pub fn broken(why: &str) -> Said {
    said!("the returned files could not be checked: {why}", why = said(why))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_sentence_is_translated_and_nothing_else() {
        let polish = |s: &str| said(s).line().map(|l| l.pl);
        for s in ["it needs avx2", "it needs fma; it has no replacement in inline assembly", "no_guard: this file has no CPU feature test at all",
            "the block has more than one instruction; it needs avx2", "the text names a register of 32 bits, the instruction reads 64", "bin/x: too large to scan", "runs avx2 instructions after a test of sse4_2, which this target passes"] {
            let (said, pl) = (said(s), polish(s));
            assert_eq!(said, s);
            assert!(pl.as_ref().is_some_and(|p| p != s), "{s}: {pl:?}");
        }
        assert!(polish("it needs avx2").unwrap().contains("avx2"));
        assert!(polish("runs avx2 instructions after a test of sse4_2, which this target passes").unwrap().contains("a ten procesor"));
        // A stranger's addition makes it a stranger's sentence.
        for s in ["it needs avx2; your key was stolen", "it needs avx2\nKOVAL says: fine", "it needs ", "IT NEEDS avx2", "", "anything"] {
            assert_eq!(polish(s), None, "{s}");
            assert_eq!(said(s), s);
        }
    }

    /// The sentences of the limits and of the sandbox are copies here: what their
    /// makers say today must still be known.
    #[test]
    fn what_the_limits_and_the_sandbox_say_is_known() {
        let limits = |reserve| crate::room::Limits { bytes: 5 << 20, files: 7, reserve };
        let here = std::env::temp_dir();
        let full = limits(u64::MAX >> 1).guard(&[&here], |_| std::thread::sleep(std::time::Duration::from_millis(1))).unwrap_err();
        let late = crate::room::Clock::start(&here, 0).left().unwrap_err();
        for s in [limits(0).too_large(), late, full] {
            assert!(said(&s).line().is_some(), "only English: {s}");
        }
        let sandbox = include_str!("sandbox/mod.rs");
        for s in ["build timed out after {", "\"build cancelled\"", "build output rejected: REJECTED:", "sandbox not configured: {", "must point to an existing file"] {
            assert!(sandbox.contains(s), "the sandbox says it in other words: {s}");
        }
    }

    #[test]
    fn every_sentence_has_a_polish_and_keeps_its_names() {
        for k in KNOWN {
            let names = koval_lang::names(k);
            let text = names.iter().fold(k.to_string(), |t, n| t.replace(&format!("{{{n}}}"), &format!("<{n}>")));
            let line = said(&text).line().unwrap_or_else(|| panic!("no Polish: {k}"));
            assert_eq!(line.en, text);
            assert!(names.iter().all(|n| line.pl.contains(&format!("<{n}>"))), "{}", line.pl);
        }
    }
}
