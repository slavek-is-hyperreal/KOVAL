//! What the log of a failed build says: its first real error, and the packages
//! that the build looked for and did not find.
//!
//! The log is the project's own text. Nothing here is believed beyond "the build
//! wrote this": what is taken out is one line, cleaned and cut, and it is shown
//! as the build's own words. Only the forms in which compilers, linkers, make,
//! ninja, CMake, Meson, autoconf and cargo say that they stop are known. When none is
//! there, nothing is said: a wrong line is worse than none.

use crate::live::clean_line;

/// Longest line that is shown, in characters.
const LINE_MAX: usize = 200;
/// Two lines of one error are at most this many lines apart. What one job of a
/// parallel build writes stands among the lines of the others.
const NEAR: usize = 40;
/// Most packages that are named, and the longest name.
const MAX_MISSING: usize = 4;
/// Tools that a block of the server can bring (`[image] blocks`): of these it is
/// not true that no option adds them.
const IN_BLOCKS: &[&str] = &["meson", "ninja", "nasm"];
const NAME_MAX: usize = 64;

fn lines_of(log: &str) -> Vec<String> {
    log.lines().map(|l| clean_line(l.as_bytes()).trim_end().to_string()).collect()
}

/// A line as it is shown: without the directories of the build machine, without
/// the character it is quoted with, and cut.
fn shown(line: &str) -> String {
    let text = line.replace("../run/in/src/", "").replace("/run/in/src/", "").replace("/run/in/", "").replace('"', "'");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(LINE_MAX) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    }
}

/// A line that says an error.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Error<'a> {
    /// The file it is about, or the tool that says it.
    At(&'a str),
    Linker,
    CMake,
    /// The shell has no such program.
    NoProgram,
    /// Of a tool that stops at its first error: `configure`, Meson, ninja, cargo.
    Stops,
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `file:12:5` or `file:12`: the file.
fn place(s: &str) -> Option<&str> {
    let (rest, _) = s.rsplit_once(':').filter(|(_, n)| number(n))?;
    let file = rest.rsplit_once(':').filter(|(_, n)| number(n)).map_or(rest, |(f, _)| f);
    (!file.is_empty() && !file.contains(char::is_whitespace)).then_some(file)
}

/// How a compiler, an assembler or its driver says an error: `file:1:2: error: `,
/// `gcc: fatal error: `.
fn compiler(line: &str) -> Option<Error<'_>> {
    let (before, what, said) = [": error: ", ": fatal error: ", ": internal compiler error: ", ": Error: "]
        .iter()
        .filter_map(|m| line.split_once(m).map(|(a, b)| (a, *m, b)))
        .min_by_key(|x| x.0.len())?;
    if let Some(file) = place(before) {
        return Some(Error::At(file));
    }
    let tool = !before.is_empty() && before.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-/".contains(&b));
    // These two only repeat that the linker, which said why, has failed.
    let repeats = before.ends_with("collect2") || said.starts_with("linker command failed");
    (tool && !repeats && what != ": Error: ").then_some(Error::At(before))
}

fn linker(line: &str) -> Option<Error<'_>> {
    const SAYS: &[&str] =
        &["undefined reference to", "multiple definition of", "cannot find ", "undefined symbol", "file not recognized", "relocation ", "No such file"];
    let by_ld = line.split_once(": ").is_some_and(|(tool, rest)| {
        let name = tool.rsplit('/').next().unwrap_or(tool);
        ["ld", "ld.bfd", "ld.gold", "ld.lld"].contains(&name) && !rest.starts_with("warning") && SAYS.iter().any(|s| rest.contains(s))
    });
    let in_object = line.contains("): undefined reference to ") && !line.starts_with(' ');
    (by_ld || in_object).then_some(Error::Linker)
}

fn no_program(line: &str) -> Option<Error<'_>> {
    let (who, rest) = line.split_once(": ")?;
    let shell = ["sh", "bash", "dash"].contains(&who.rsplit('/').next().unwrap_or(who)) && (rest.ends_with(": not found") || rest.ends_with(": command not found"));
    let make = make_level(who).is_some() && !rest.starts_with("***") && rest.ends_with(": No such file or directory");
    (shell || make).then_some(Error::NoProgram)
}

fn error_of(line: &str) -> Option<Error<'_>> {
    if line.starts_with("CMake Error at ") || line.starts_with("CMake Error: ") || line.starts_with("CMake Error in ") {
        return Some(Error::CMake);
    }
    let meson = line.split_once(": ERROR: ").is_some_and(|(at, _)| place(at).is_some_and(|f| f.contains("meson")));
    if meson || line.starts_with("configure: error: ") || line.starts_with("ninja: error: ") {
        return Some(Error::Stops);
    }
    linker(line).or_else(|| compiler(line)).or_else(|| no_program(line))
}

/// `make` is 0, `make[2]` is 2, also as `gmake`.
fn make_level(who: &str) -> Option<usize> {
    let rest = who.strip_prefix("gmake").or_else(|| who.strip_prefix("make"))?;
    match rest {
        "" => Some(0),
        _ => rest.strip_prefix('[')?.strip_suffix(']')?.parse().ok(),
    }
}

/// How make says that it gives up: `make[1]: *** [Makefile:3: a.o] Error 1`, or
/// with a reason of its own that ends with `Stop.`. An error that it ignores
/// has no `***`.
struct Gave {
    level: usize,
    /// make itself says why.
    own: bool,
}

fn gave_up(line: &str) -> Option<Gave> {
    let (who, said) = line.split_once(": *** ")?;
    if let Some(level) = make_level(who) {
        let own = said.ends_with("Stop.");
        return (own || said.starts_with('[')).then_some(Gave { level, own });
    }
    // `Makefile:3: *** missing separator.  Stop.`: of the make that reads it.
    (place(who).is_some() && said.ends_with("Stop.")).then_some(Gave { level: 0, own: true })
}

/// The CMake error at `i` on one line. Its first line names the place only; what
/// is wrong stands indented below it.
fn cmake_text(lines: &[String], i: usize) -> String {
    let below = lines[i + 1..].iter().take(NEAR).take_while(|l| l.is_empty() || l.starts_with("  "));
    std::iter::once(&lines[i]).chain(below).flat_map(|l| l.split_whitespace()).collect::<Vec<_>>().join(" ")
}

fn said_at(lines: &[String], i: usize) -> String {
    match error_of(&lines[i]) {
        Some(Error::CMake) => shown(&cmake_text(lines, i)),
        // autoconf names the directory first: "configure: error: in `/x':".
        _ if lines[i].starts_with("configure: error: in `") && lines.get(i + 1).is_some_and(|l| l.starts_with("configure: error: ")) => shown(&lines[i + 1]),
        _ => shown(&lines[i]),
    }
}

/// The first line of the error that `last` belongs to: of the same file or tool,
/// each near the next.
fn first_of(lines: &[String], last: usize) -> usize {
    let kind = error_of(&lines[last]);
    let mut first = last;
    for i in (0..last).rev() {
        if first - i > NEAR {
            break;
        }
        if error_of(&lines[i]) == kind {
            first = i;
        }
    }
    first
}

/// The line of the error that stopped `make`, whose last word is the line `end`.
fn of_make(lines: &[String], end: usize) -> Option<usize> {
    // From the outer make to the inner one that failed first: each says it
    // right after the one it has called. Errors of an earlier make, which the
    // build passed over, are not in this chain.
    let (mut at, mut gave) = (end, gave_up(&lines[end])?);
    let mut waits = false;
    for i in (0..end).rev() {
        if at - i > NEAR {
            break;
        }
        waits |= lines[i].ends_with("*** Waiting for unfinished jobs....");
        if let Some(g) = gave_up(&lines[i]) {
            if g.level == gave.level + 1 || (g.level == gave.level && waits) {
                (at, gave, waits) = (i, g, false);
            } else {
                break;
            }
        }
    }
    if gave.own {
        return Some(at);
    }
    let near = |most: usize, ok: &dyn Fn(&Error) -> bool| (at.saturating_sub(most)..at).rev().find(|i| error_of(&lines[*i]).is_some_and(|e| ok(&e)));
    let found = match lines[at].ends_with("Error 127") {
        true => near(3, &|e| *e == Error::NoProgram),
        false => near(NEAR, &|e| *e != Error::NoProgram).map(|i| first_of(lines, i)),
    };
    // Without an error in a known form: which step of the build failed.
    Some(found.unwrap_or(at))
}

/// The error of the first step that failed under ninja, which writes the output
/// of a step in one piece, after `FAILED:`.
fn of_ninja(lines: &[String], end: usize) -> Option<usize> {
    let before = lines[..end].iter().rposition(|l| l.starts_with("ninja: build stopped: ")).map_or(0, |i| i + 1);
    let failed = (before..end).find(|i| lines[*i].starts_with("FAILED: "))?;
    let next = |l: &String| l.starts_with("FAILED: ") || l.strip_prefix('[').is_some_and(|r| r.split(['/', ']']).next().is_some_and(number));
    let until = (failed + 1..end).find(|i| next(&lines[*i])).unwrap_or(end);
    Some((failed + 1..until).find(|i| error_of(&lines[*i]).is_some()).unwrap_or(failed))
}

fn cargo_gave_up(line: &str) -> bool {
    line.starts_with("error: could not compile ") || line.starts_with("error: failed to run custom build command ")
}

fn of_cargo(lines: &[String]) -> Option<usize> {
    lines.iter().position(|l| l.starts_with("error[") || (l.starts_with("error: ") && !l.starts_with("error: aborting due to ")))
}

/// The line of the error that ended the build, and the last line that can
/// belong to the same failure.
fn what_ended_it(lines: &[String]) -> Option<(usize, usize)> {
    let last = |is: &dyn Fn(&String) -> bool| lines.iter().rposition(is);
    // Each tool that stops says so at the end. What the build went on after is
    // not why it failed: the last word counts, and only near the end.
    let ends = [
        (last(&|l| gave_up(l).is_some_and(|g| g.level == 0)), 0),
        (last(&|l| l.starts_with("ninja: build stopped: ")), 1),
        (last(&|l| l == INCOMPLETE), 2),
        (last(&|l| cargo_gave_up(l)), 3),
        (last(&|l| matches!(error_of(l), Some(Error::CMake | Error::Stops))), 4),
    ];
    let (end, which) = ends.into_iter().filter_map(|(i, which)| Some((i?, which))).max()?;
    // The paragraph of an error of CMake can be long.
    if lines.len() - end > if which == 4 { 4 * NEAR } else { NEAR } {
        return None;
    }
    let first = match which {
        0 => of_make(lines, end)?,
        1 => of_ninja(lines, end)?,
        2 => {
            // Of this run of CMake, not of one that the build passed over.
            let start = lines[..end].iter().rposition(|l| l == INCOMPLETE || l.starts_with("-- Configuring done")).map_or(0, |i| i + 1);
            (start..end).find(|i| error_of(&lines[*i]) == Some(Error::CMake))?
        }
        3 => of_cargo(lines)?,
        _ => first_of(lines, end),
    };
    Some((first, if which == 4 { lines.len() - 1 } else { end }))
}

/// How CMake ends a configuration that failed.
const INCOMPLETE: &str = "-- Configuring incomplete, errors occurred!";

/// The first line of the log of a failed build that is really the error, as one
/// short line of the build's own words.
pub fn first_error(log: &str) -> Option<String> {
    let lines = lines_of(log);
    let (i, _) = what_ended_it(&lines)?;
    // rustc names the place below.
    let place = lines[i + 1..].iter().take(3).find_map(|l| l.trim_start().strip_prefix("--> ")).filter(|_| lines[i].starts_with("error"));
    Some(place.map_or_else(|| said_at(&lines, i), |p| shown(&format!("{} ({p})", lines[i]))))
}

// ---------------------------------------------------------------------------
// Packages that are not there
// ---------------------------------------------------------------------------

/// The name at the start of `s`.
fn name_at(s: &str) -> Option<String> {
    let name: String = s.chars().take_while(|c| c.is_ascii_alphanumeric() || "_.+-".contains(*c)).collect();
    let name = name.trim_end_matches(['.', '-']);
    (!name.is_empty() && name.len() <= NAME_MAX).then(|| name.to_string())
}

/// What an error of CMake (all its text on one line) says it did not find.
fn cmake_missing(text: &str) -> Vec<String> {
    let after = |mark: &str| text.split_once(mark).map(|(_, rest)| rest);
    // FindPackageHandleStandardArgs. One that is there in another version, or
    // without one of its parts, is not missing.
    if let Some(rest) = after("Could NOT find ") {
        let there = ["suitable version", "found version"].iter().any(|t| text.contains(t));
        return name_at(rest).filter(|_| !there).into_iter().collect();
    }
    // find_package in config mode; another sentence is used for another version.
    if let Some(rest) = after("package configuration file provided by \"") {
        return name_at(rest).into_iter().collect();
    }
    // find_library(... REQUIRED).
    if let Some(rest) = after("using the following names: ").filter(|_| text.contains("(find_library): Could not find ")) {
        return name_at(rest).into_iter().collect();
    }
    // pkg_check_modules(... REQUIRED).
    if let Some(rest) = after("required packages were not found: ").or_else(|| after("required package was not found: ")) {
        let mut words = rest.split_whitespace();
        let mut out = Vec::new();
        while words.next() == Some("-") {
            out.extend(words.next().and_then(name_at));
        }
        return out;
    }
    Vec::new()
}

/// The packages that stopped the build because they were not found, when CMake,
/// pkg-config, Meson or the pkg-config test of `configure` says so itself. What a build looks for
/// and does without is not among them, nor what an earlier step of it missed,
/// nor a package of another version.
pub fn not_found(log: &str) -> Vec<String> {
    let lines = lines_of(log);
    let mut names: Vec<String> = Vec::new();
    let Some((first, last)) = what_ended_it(&lines) else { return Vec::new() };
    for (i, line) in lines.iter().enumerate().take(last + 1).skip(first) {
        // Each name costs a look at the whole log below.
        if names.len() > 4 * MAX_MISSING {
            break;
        }
        if line.starts_with("CMake Error at ") {
            names.extend(cmake_missing(&cmake_text(&lines, i)));
        } else if line.starts_with("configure: error: Package requirements (") && line.ends_with("were not met:") {
            for l in lines[i + 1..].iter().take(12) {
                let name = l.strip_prefix("No package '").or_else(|| l.strip_prefix("Package '")).filter(|_| l.ends_with("found"));
                names.extend(name.and_then(name_at));
            }
        } else if let Some((_, said)) = line.split_once(": ERROR: ").filter(|_| error_of(line) == Some(Error::Stops)) {
            let name = said.strip_prefix("Dependency ").or_else(|| said.split_once("shared or static library ").map(|(_, r)| r));
            let quoted = name.and_then(|n| n.strip_prefix(['"', '\'']));
            names.extend(quoted.filter(|n| n.contains("\" not found") || n.contains("' not found")).and_then(name_at));
        }
    }
    // pkg-config says of one that is there but too old: "Package 'x' has
    // version '1'", "Requested 'x >= 2' but version of x is 1".
    let there = |n: &String| lines.iter().any(|l| (l.contains("has version") || l.contains("but version of")) && l.split(|c: char| !(c.is_ascii_alphanumeric() || "_.+-".contains(c))).any(|w| w == n));
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if out.len() < MAX_MISSING && !out.contains(&n) && !IN_BLOCKS.contains(&n.to_ascii_lowercase().as_str()) && !there(&n) {
            out.push(n);
        }
    }
    out
}

#[cfg(test)]
#[path = "build_log_tests.rs"]
mod tests;
