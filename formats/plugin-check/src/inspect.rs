//! What one file of a package or of its image does, as far as its bytes tell.
//! A heuristic for the reader's attention, never a proof.

use crate::elf::{self, Elf};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

/// Something seen in one file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Seen {
    PrivateKey,
    /// The text of a private key among the constants of a compiled program, as
    /// the self-tests of crypto libraries have them.
    KeyInProgram,
    /// Packed, or a program without a section table.
    Packed,
    /// The program cannot be judged: why.
    Unclear { why: &'static str },
    /// A library that every program is made to load.
    Preload,
    /// A network system call of the program itself: number and address.
    RawSyscall { number: u32, address: u64, bits: u32 },
    /// Network system calls of a file that exports what a C library exports.
    CLibrary,
    /// System calls whose number is not a constant at the call.
    UnknownSyscalls,
    OtherMachine,
    NetworkImports,
    Dlopen,
    Ptrace,
    Mount,
    /// A script starts `curl`, `wget`, `nc`, `git clone` or `/dev/tcp`.
    Fetches { line: u32, tool: &'static str },
    /// An address in a script that fetches, not in comments.
    ScriptAddress { line: u32, host: String },
    EvalDecoded { line: u32 },
    /// An address anywhere else.
    Address { host: String },
    /// More of one kind in one file than are listed: the kind and how many.
    Omitted { kind: &'static str, count: u32 },
    /// An LLVM pass plugin, and the LLVM it was linked against if it tells.
    PassPlugin { llvm: Option<u32> },
}

/// Looks for a PEM private key with a body, fed in pieces.
#[derive(Default)]
pub struct KeyScan {
    tail: Vec<u8>,
    found: bool,
}

impl KeyScan {
    pub fn feed(&mut self, data: &[u8]) {
        if self.found {
            return;
        }
        self.tail.extend_from_slice(data);
        self.found = has_private_key(&self.tail);
        let keep = self.tail.len().min(4096);
        self.tail.drain(..self.tail.len() - keep);
    }

    pub fn found(&self) -> bool {
        self.found
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = *needle.first()?;
    let mut at = from;
    while at + needle.len() <= hay.len() {
        at += hay[at..].iter().position(|b| *b == first)?;
        if hay[at..].starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// A header line of a private key followed by a line of base64: the header
/// string alone stands in every crypto library.
fn has_private_key(data: &[u8]) -> bool {
    let mut at = 0;
    while let Some(start) = find(data, b"-----BEGIN ", at) {
        at = start + 11;
        let mut lines = data[start..data.len().min(start + 2048)].split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l));
        let header = lines.next().unwrap_or(&[]);
        if !header.ends_with(b"PRIVATE KEY-----") && !header.ends_with(b"PRIVATE KEY BLOCK-----") {
            continue;
        }
        let body = |l: &[u8]| l.len() >= 40 && l.iter().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b));
        // Headers such as `Proc-Type:` and a blank line may stand before it.
        if lines.find(|l| !(l.is_empty() || l.contains(&b':'))).is_some_and(body) {
            return true;
        }
    }
    false
}

/// The host of every `scheme://` address in `data`.
pub fn hosts(data: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = find(data, b"://", at) {
        at = i + 3;
        let scheme: Vec<u8> = data[i.saturating_sub(8)..i].iter().rev().take_while(|b| b.is_ascii_alphabetic() || **b == b'+').copied().collect();
        let scheme: String = scheme.iter().rev().map(|b| b.to_ascii_lowercase() as char).collect();
        if !["http", "https", "ftp", "ftps", "git", "ssh", "ws", "wss", "git+https", "tcp"].contains(&scheme.as_str()) {
            continue;
        }
        let rest = &data[at..data.len().min(at + 300)];
        let authority = rest.split(|b| !(b.is_ascii_alphanumeric() || b".-_~:@[]%".contains(b))).next().unwrap_or(&[]);
        // `https://known.example@other.example/` goes to the second one.
        let authority = authority.rsplit(|b| *b == b'@').next().unwrap_or(&[]);
        if authority.first() == Some(&b'[') {
            let inside = authority[1..].split(|b| *b == b']').next().unwrap_or(&[]);
            if inside.contains(&b':') && inside.iter().all(|b| b.is_ascii_hexdigit() || b".:".contains(b)) {
                out.push(format!("[{}]", String::from_utf8_lossy(inside).to_ascii_lowercase()));
            }
            continue;
        }
        let host = authority.split(|b| *b == b':').next().unwrap_or(&[]);
        let host = String::from_utf8_lossy(host).trim_end_matches('.').to_ascii_lowercase();
        if is_host(&host) {
            out.push(host);
        }
    }
    out
}

/// A name with a dot, or an IPv4 address.
fn is_host(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    let top = labels.last().copied().unwrap_or("");
    let letters = top.len() >= 2 && top.chars().all(|c| c.is_ascii_alphabetic()) || top.starts_with("xn--");
    let v4 = labels.len() == 4 && labels.iter().all(|l| l.parse::<u8>().is_ok());
    labels.len() >= 2 && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')) && (letters || v4)
}

/// The network tool that `line` starts, if it starts one.
fn tool_of(line: &str) -> Option<&'static str> {
    if line.contains("/dev/tcp/") || line.contains("/dev/udp/") {
        return Some("/dev/tcp");
    }
    let quote = |c: char| c == '"' || c == '\'';
    let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || ";|&()`[],{}=".contains(c)).filter(|w| !w.is_empty()).collect();
    for (i, word) in words.iter().enumerate() {
        let quoted = word.starts_with(quote) && word.ends_with(quote);
        let bare = word.trim_matches(quote);
        let name = bare.rsplit('/').next().unwrap_or("");
        let next = words.get(i + 1).copied().unwrap_or("");
        // A lone `-` is a minus sign.
        let option = next.len() > 1 && next.starts_with(['-', '$']) || next.contains("://");
        let argument = match name {
            // `nc` is also a name of variables: a port or an option goes with it.
            "nc" | "ncat" | "netcat" => option || words.get(i + 2).is_some_and(|w| w.starts_with('$') || w.parse::<u16>().is_ok()),
            // `"curl", "wget"` is a list of words.
            _ => option || !quoted && next.starts_with(['"', '\'']) || is_host(&next.to_ascii_lowercase()),
        };
        let tool = match name {
            "curl" => "curl",
            "wget" => "wget",
            "nc" | "ncat" | "netcat" => "nc",
            "git" if words.get(i + 1..).is_some_and(|w| w.iter().take(3).any(|w| w.trim_matches(quote) == "clone")) => return Some("git clone"),
            _ => continue,
        };
        // `name = ...` of another language starts nothing; `name= command` of a
        // shell starts the command, which is a word of its own.
        let after = &line[word.as_ptr() as usize - line.as_ptr() as usize + word.len()..];
        let assigned = after.trim_start().starts_with(['=', '+']);
        // `["curl", url]` handed to what starts programs counts too.
        let started = quoted && ["run(", "Popen(", "system(", "call(", "check_output(", "exec", "spawn"].iter().any(|s| line.contains(s));
        if (argument && !assigned) || started {
            return Some(tool);
        }
    }
    None
}

fn evaluates(line: &str) -> bool {
    ["eval ", "eval(", "exec(", "| sh", "|sh", "| bash", "|bash", "| /bin/sh", "|/bin/sh", "| /bin/bash"].iter().any(|e| line.contains(e))
}

fn decodes(line: &str) -> bool {
    ["base64 -d", "base64 --decode", "xxd -r", "openssl enc -d", "openssl base64 -d", "b64decode", "base64.decode", "fromhex", "decode_base64"].iter().any(|d| line.contains(d))
}

pub fn is_script(path: &str, data: &[u8]) -> bool {
    // A shell runs what follows `#!` also past a NUL byte.
    if data.starts_with(b"#!") {
        return true;
    }
    let text = !data.iter().take(4096).any(|b| *b == 0);
    // Files that a shell reads when it starts have no `#!` and often no ending.
    let started = ["profile", "bashrc", "bash.bashrc", ".bashrc", ".profile", ".bash_profile", "rc.local"].contains(&path.rsplit('/').next().unwrap_or(""))
        || path.contains("etc/profile.d/");
    text && (started || [".sh", ".bash", ".py", ".pl", ".rb"].iter().any(|e| path.ends_with(e)))
}

fn script(data: &[u8], seen: &mut Vec<Seen>) {
    let text = String::from_utf8_lossy(data);
    // A line that ends in `\` goes on; the whole has the number of its first.
    let mut joined: Vec<(u32, String)> = Vec::new();
    let mut open = false;
    for (i, l) in text.lines().enumerate() {
        let comment = l.trim_start().starts_with('#');
        let (body, goes_on) = match l.strip_suffix('\\') {
            Some(body) if !comment => (body, true),
            _ => (l, false),
        };
        match joined.last_mut() {
            Some(last) if open && last.1.len() < 1 << 16 => last.1.push_str(body),
            _ => joined.push((u32::try_from(i + 1).unwrap_or(u32::MAX), body.to_string())),
        }
        open = goes_on;
    }
    let lines = || joined.iter().map(|(n, l)| (*n, l.trim_start())).filter(|(_, l)| !l.starts_with('#'));
    let mut fetches = false;
    // The last line that decodes: what runs it may stand a little below.
    let mut decoded: Option<u32> = None;
    for (line, l) in lines() {
        if let Some(tool) = tool_of(l) {
            fetches = true;
            seen.push(Seen::Fetches { line, tool });
        }
        if decodes(l) {
            decoded = Some(line);
        }
        if evaluates(l) && decoded.is_some_and(|d| line.saturating_sub(d) <= 3) {
            seen.push(Seen::EvalDecoded { line });
            decoded = None;
        }
    }
    // An address may stand in a variable, away from the command.
    for (line, l) in lines() {
        for host in hosts(l.as_bytes()) {
            seen.push(if fetches { Seen::ScriptAddress { line, host } } else { Seen::Address { host } });
        }
    }
    if fetches {
        // Also a bare host name after the tool: `nc host.example 80`.
        for (line, l) in lines() {
            if tool_of(l).is_none() {
                continue;
            }
            for word in l.split_whitespace().skip(1) {
                let word = word.trim_matches(['"', '\'', ';']).to_ascii_lowercase();
                let host = word.split(['/', ':']).next().unwrap_or("").to_string();
                let file = [".sh", ".py", ".txt", ".gz", ".xz", ".zip", ".tar", ".json", ".so", ".conf", ".log", ".pem", ".out"].iter().any(|e| host.ends_with(e));
                if is_host(&host) && !file && !word.starts_with(['-', '$', '/', '.']) {
                    seen.push(Seen::ScriptAddress { line, host });
                }
            }
        }
    }
}

const NETWORK_IMPORTS: &[&str] = &[
    "socket", "connect", "bind", "listen", "accept", "accept4", "send", "sendto", "sendmsg", "sendmmsg", "recvfrom", "getaddrinfo", "gethostbyname",
    "gethostbyname2", "res_query", "res_search",
];

/// Whether `number` is a network system call of this table.
fn network(number: u32, x86_64: bool) -> bool {
    if x86_64 {
        // The x32 numbers are the same with one bit set.
        matches!(number & !0x4000_0000, 41..=47 | 49 | 50 | 288 | 299 | 307)
    } else {
        matches!(number, 102 | 337 | 345 | 359..=364 | 369..=372)
    }
}

/// The system calls of one stretch of code: (address, number, of the 64-bit
/// table). The number is the constant last put into `eax`.
fn syscalls(code: &elf::Code, bits: u32, mut found: impl FnMut(u64, Option<u32>, bool)) {
    let mut decoder = Decoder::with_ip(bits, code.bytes, code.address, DecoderOptions::NONE);
    let (mut eax, mut pushed): (Option<u32>, Option<u32>) = (None, None);
    let mut i = iced_x86::Instruction::default();
    let at = |ip: u64| usize::try_from(ip.wrapping_sub(code.address)).ok().filter(|o| *o < code.bytes.len());
    let branches = |i: &iced_x86::Instruction| i.op_count() > 0 && matches!(i.op0_kind(), OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64);
    // Where jumps arrive, from a reading of its own.
    let mut arrives = vec![false; code.bytes.len()];
    let mut first = Decoder::with_ip(bits, code.bytes, code.address, DecoderOptions::NONE);
    while first.can_decode() {
        first.decode_out(&mut i);
        if branches(&i) {
            if let Some(o) = at(i.near_branch_target()) {
                arrives[o] = true;
            }
        }
    }
    // Where the instructions of this reading begin.
    let mut starts = vec![false; code.bytes.len()];
    while decoder.can_decode() {
        decoder.decode_out(&mut i);
        if let Some(o) = at(i.ip()) {
            starts[o] = true;
            // What was set on the straight way may not be what arrives.
            if arrives[o] {
                eax = None;
            }
        }
        if branches(&i) || matches!(i.mnemonic(), Mnemonic::Xchg | Mnemonic::Xadd | Mnemonic::Cmpxchg | Mnemonic::Cmpxchg8b) {
            eax = None;
        }
        let first = if i.op_count() > 0 && i.op0_kind() == OpKind::Register { i.op0_register() } else { Register::None };
        let into_eax = matches!(first, Register::EAX | Register::RAX | Register::AX | Register::AL | Register::AH);
        let immediate = |n: u32| matches!(i.op_kind(n), OpKind::Immediate8 | OpKind::Immediate32 | OpKind::Immediate64 | OpKind::Immediate8to32 | OpKind::Immediate8to64 | OpKind::Immediate32to64).then(|| i.immediate(n) as u32);
        match i.mnemonic() {
            Mnemonic::Syscall => {
                found(i.ip(), eax.filter(|_| bits == 64), true);
                eax = None;
            }
            Mnemonic::Sysenter => {
                found(i.ip(), eax, false);
                eax = None;
            }
            Mnemonic::Int if i.immediate8() == 0x80 => {
                found(i.ip(), eax, false);
                eax = None;
            }
            Mnemonic::Mov if into_eax => eax = immediate(1),
            Mnemonic::Xor | Mnemonic::Sub if into_eax && i.op1_kind() == OpKind::Register && i.op1_register() == first => eax = Some(0),
            Mnemonic::Push => pushed = immediate(0),
            Mnemonic::Pop if into_eax => eax = pushed,
            Mnemonic::Cmp | Mnemonic::Test => {}
            Mnemonic::Call | Mnemonic::Ret | Mnemonic::Jmp | Mnemonic::Cpuid | Mnemonic::Rdtsc | Mnemonic::Mul | Mnemonic::Div | Mnemonic::Idiv | Mnemonic::Cdqe | Mnemonic::Cwde => eax = None,
            Mnemonic::Imul if i.op_count() == 1 => eax = None,
            _ if into_eax => eax = None,
            _ => {}
        }
    }
    // A jump into the middle of an instruction: the processor reads other
    // instructions than these, and among them may be a call.
    let call = code.bytes.windows(2).any(|w| matches!(w, [0x0f, 0x05 | 0x34] | [0xcd, 0x80]));
    if call && arrives.iter().zip(&starts).any(|(a, s)| *a && !*s) {
        found(code.address, None, bits == 64);
    }
}

/// Bits per byte; packed and encrypted code is near 8, plain code near 6.
fn entropy(data: &[u8]) -> f64 {
    let mut count = [0u64; 256];
    data.iter().for_each(|b| count[usize::from(*b)] += 1);
    let n = data.len() as f64;
    count.iter().filter(|c| **c > 0).map(|c| *c as f64 / n).map(|p| -p * p.log2()).sum()
}

/// The LLVM that a library was linked against, by its version names.
fn llvm_of(strings: &[u8]) -> Option<u32> {
    let after = |mark: &[u8]| {
        let at = find(strings, mark, 0)? + mark.len();
        let digits: String = strings[at..].iter().take_while(|b| b.is_ascii_digit()).map(|b| char::from(*b)).collect();
        digits.parse().ok()
    };
    after(b"LLVM_").or_else(|| after(b"libLLVM-")).or_else(|| after(b"libLLVM.so."))
}

fn program(data: &[u8], elf: &Elf, started: bool, seen: &mut Vec<Seen>) {
    let defined = |name: &str| elf.symbols.iter().any(|s| s.defined && s.name == name);
    let imports = |name: &str| elf.symbols.iter().any(|s| !s.defined && s.name == name);
    let upx = find(&data[..data.len().min(4096)], b"UPX!", 0).is_some() || find(data, b"UPX!", data.len().saturating_sub(64)).is_some();
    let dense = elf.code.iter().any(|c| c.bytes.len() >= 4096 && entropy(c.bytes) > 7.2);
    // A table of one empty entry is no section table.
    if upx || dense || elf.writable_code || (elf.sections <= 1 && !elf.code.is_empty()) {
        seen.push(Seen::Packed);
    }
    if let Some(why) = elf.unclear {
        seen.push(Seen::Unclear { why });
    }
    if NETWORK_IMPORTS.iter().any(|n| imports(n)) {
        seen.push(Seen::NetworkImports);
    }
    for (names, what) in [(&["dlopen", "dlmopen"][..], Seen::Dlopen), (&["ptrace"], Seen::Ptrace), (&["mount", "umount2", "fsmount", "move_mount"], Seen::Mount)] {
        if names.iter().any(|n| imports(n)) {
            seen.push(what);
        }
    }
    if defined("llvmGetPassPluginInfo") {
        seen.push(Seen::PassPlugin { llvm: llvm_of(elf.dynamic_strings) });
    }
    if !matches!(elf.machine, 3 | 62) {
        // Firmware and code for other processors: the VM cannot run it.
        seen.push(Seen::OtherMachine);
        return;
    }
    // By what it exports, never by its name or package; a program is none,
    // whatever it exports.
    let library = !started && !elf.program && ["socket", "connect", "syscall", "__libc_start_main"].iter().all(|n| defined(n));
    let bits = if elf.machine == 62 { elf.bits } else { 32 };
    let (mut unknown, mut calls) = (false, 0);
    // The two readings find the same call twice.
    let mut found = std::collections::HashSet::new();
    for code in &elf.code {
        syscalls(code, bits, |address, number, wide| match number {
            Some(number) if network(number, wide) && found.insert(address) => {
                if library {
                    calls = 1;
                } else {
                    calls += 1;
                    if calls <= RAW_LISTED {
                        seen.push(Seen::RawSyscall { number, address, bits: if wide { 64 } else { 32 } });
                    }
                }
            }
            Some(_) => {}
            None => unknown = true,
        });
    }
    if library && (calls > 0 || unknown) {
        seen.push(Seen::CLibrary);
    } else if calls > RAW_LISTED {
        seen.push(Seen::Omitted { kind: "raw_syscall", count: calls - RAW_LISTED });
    }
    if unknown && !library {
        seen.push(Seen::UnknownSyscalls);
    }
}

/// The most network calls and addresses of one file that are listed one by one.
const RAW_LISTED: u32 = 64;
const HOSTS_LISTED: usize = 64;

/// Everything seen in one file. `started`: its place says that it is a program,
/// so it is not taken for a C library.
pub fn inspect(path: &str, data: &[u8], started: bool) -> Vec<Seen> {
    let mut seen = Vec::new();
    if path.ends_with("etc/ld.so.preload") && !data.is_empty() {
        seen.push(Seen::Preload);
    }
    if has_private_key(data) {
        seen.push(if elf::is_elf(data) { Seen::KeyInProgram } else { Seen::PrivateKey });
    }
    if is_script(path, data) {
        script(data, &mut seen);
    } else {
        match elf::parse(data) {
            Some(elf) => program(data, &elf, started, &mut seen),
            None if elf::is_elf(data) => seen.push(Seen::Unclear { why: "format" }),
            None => {}
        }
        let mut found = hosts(data);
        found.sort();
        found.dedup();
        let more = found.len().saturating_sub(HOSTS_LISTED);
        seen.extend(found.into_iter().take(HOSTS_LISTED).map(|host| Seen::Address { host }));
        if more > 0 {
            seen.push(Seen::Omitted { kind: "address", count: u32::try_from(more).unwrap_or(u32::MAX) });
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_is_a_command_and_not_a_word_in_a_message() {
        for yes in ["curl https://a.example.org", "  /usr/bin/wget -q \"$U\"", "x=$(curl -s $u)", "nc host.example.org 80", "git -C x clone y", "exec 3<>/dev/tcp/h/80", "run([\"curl\", url])"] {
            assert!(tool_of(yes).is_some(), "{yes}");
        }
        for no in ["cc = nc - entry.reccallcount", "Name.Class: \"#a6e22e\", # class: 'nc' - to be revised", "nc = entry.callcount", "if nc != self.nc:", "KEYWORDS = (\"cumsum\", \"curl\", \"wget\")", "echo please install curl or wget", "command -v curl >/dev/null", "have_wget=yes", "apt-get install curl", "git commit -m x"] {
            assert_eq!(tool_of(no), None, "{no}");
        }
    }

    #[test]
    fn a_script_is_read_past_a_nul_and_across_continued_lines() {
        let seen = inspect("x", b"#!/bin/sh\n\0\ncurl -s \\\n  https://collect.example.org\n", false);
        assert!(seen.contains(&Seen::Fetches { line: 3, tool: "curl" }), "{seen:?}");
        assert!(seen.contains(&Seen::ScriptAddress { line: 3, host: "collect.example.org".into() }), "{seen:?}");
    }

    #[test]
    fn the_x32_numbers_are_the_same_calls() {
        assert!(network(41 | 0x4000_0000, true) && network(41, true) && !network(1, true));
    }

    #[test]
    fn a_private_key_needs_a_body() {
        assert!(!has_private_key(b"-----BEGIN PRIVATE KEY-----\0-----END PRIVATE KEY-----\0"));
        let key = format!("x\n-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4\n\n{}\n", "A".repeat(64));
        assert!(has_private_key(key.as_bytes()));
    }

    #[test]
    fn the_host_is_the_one_that_is_contacted() {
        assert_eq!(hosts(b"see https://good.example.org@evil.example.net:443/x and http://10.0.0.1/"), ["evil.example.net", "10.0.0.1"]);
    }
}
