//! What a C/C++ target is: the one place that says it (docs/plugins.md, "Targets").
//!
//! The planner, the worker and the SWARog plan ask this table; the guest gets
//! the answer as environment variables ([`CTarget::guest_env`]) and finds the
//! 32-bit toolchain in its image under [`GUEST_I686_DIR`].

use crate::said::{said, Said};
use std::path::Path;

use schema::HardwareProfile;
use serde::{Deserialize, Serialize};

pub const X86_64: &str = "x86_64-unknown-linux-gnu";
pub const I686: &str = "i686-unknown-linux-gnu";

/// The 32-bit toolchain of the C guest image (`plugins/c/i686/`).
pub const GUEST_I686_DIR: &str = "/usr/lib/koval/i686";

/// `ELF` machine numbers.
const EM_386: u16 = 3;
const EM_X86_64: u16 = 62;

#[derive(Debug, PartialEq, Eq)]
pub struct CTarget {
    pub triple: &'static str,
    /// ELF class and machine every returned binary must have.
    pub bits: u32,
    pub machine: u16,
    /// The newest symbol versions a result may need (`GLIBC`, `GLIBCXX`,
    /// `CXXABI`): those of the system it is built for. Empty: not checked.
    pub ceilings: &'static [(&'static str, &'static str)],
}

pub const C_TARGETS: [CTarget; 2] = [
    CTarget { triple: X86_64, bits: 64, machine: EM_X86_64, ceilings: &[] },
    // Built against Debian 12's libraries (the image's sysroot), so the
    // results need nothing newer than Debian 12 has.
    CTarget {
        triple: I686,
        bits: 32,
        machine: EM_386,
        ceilings: &[("GLIBC", "2.36"), ("GLIBCXX", "3.4.30"), ("CXXABI", "1.3.13")],
    },
];

/// The description of the target of a job; `None` as a triple is the build
/// host's own.
pub fn get(target: Option<&str>) -> Result<&'static CTarget, Said> {
    let triple = target.unwrap_or(X86_64);
    C_TARGETS.iter().find(|t| t.triple == triple).ok_or_else(|| {
        said!("C/C++ backend builds for {c_targets} only, not {triple}", c_targets = C_TARGETS.map(|t| t.triple).join(" and "), triple)
    })
}

/// True when the profile is of an x86 CPU without long mode. A real
/// `/proc/cpuinfo` list is asked for (`fpu`), so that a partial, hand-written
/// profile does not silently change the target.
fn is_32_bit_x86(profile: &HardwareProfile) -> bool {
    let has = |n: &str| profile.cpu.flags.iter().any(|f| f == n);
    has("fpu") && !has("lm")
}

/// The target of a C/C++ job: what it names, else the one its profile needs.
/// A 64-bit CPU with a 32-bit userland cannot be seen in the flags: the
/// installer names the target itself (`core/server/src/assets/install.sh`).
pub fn effective(explicit: Option<&str>, profile: &HardwareProfile) -> Option<String> {
    match explicit {
        Some(t) => Some(t.to_string()),
        None if is_32_bit_x86(profile) => Some(I686.to_string()),
        None => None,
    }
}

impl CTarget {
    pub fn is_32_bit(&self) -> bool {
        self.bits == 32
    }

    /// Flags every compiler call of the target gets, whatever the project's
    /// build files do with `CFLAGS` (the guest's compiler wrappers add them in
    /// front of the project's own, which therefore win). Reasons:
    /// docs/koval-toml.md, "32-bit x86".
    pub fn wrapper_flags(&self, profile: &HardwareProfile) -> Vec<&'static str> {
        if !self.is_32_bit() {
            return Vec::new();
        }
        let mut out = vec!["-march=i686"];
        if profile.cpu.flags.iter().any(|f| f == "sse2") {
            out.extend(["-msse2", "-mfpmath=sse"]);
        }
        out.push("-D_FILE_OFFSET_BITS=64");
        out
    }

    /// `-mcpu` of the SWARog pass: the baseline its feature list adds to.
    pub fn swarog_cpu(&self, profile: &HardwareProfile) -> &'static str {
        match (self.bits, profile.cpu.flags.iter().any(|f| f == "sse2")) {
            (64, _) => "x86-64",
            (_, true) => "pentium-m",
            (_, false) => "i686",
        }
    }

    /// The compiler wrappers of a SWARog build in the guest.
    pub fn swarog_compilers(&self) -> (&'static str, &'static str) {
        if self.is_32_bit() {
            ("/usr/lib/koval/i686/swarog/cc", "/usr/lib/koval/i686/swarog/c++")
        } else {
            (crate::swarog::GUEST_CC, crate::swarog::GUEST_CXX)
        }
    }

    /// What `guest-build-c.sh` needs to know about the target.
    pub fn guest_env(&self, profile: &HardwareProfile) -> Vec<(String, String)> {
        if !self.is_32_bit() {
            return Vec::new();
        }
        vec![
            ("KOVAL_C_TARGET".to_string(), self.triple.to_string()),
            ("KOVAL_CC_FLAGS".to_string(), self.wrapper_flags(profile).join(" ")),
        ]
    }
}

/// Added to a job error about instructions outside the target of a 32-bit build.
pub fn note_32_bit() -> Said {
    said!("This is a 32-bit (i686) build: Koval proves CPUID guards in x86-64 code only, so \
    code chosen at run time for newer CPUs cannot be accepted. Either turn that dispatch off in the project (a \
    configure or CMake option, or a -D definition), or keep [swarog] enable = \"auto\" so that SWARog lowers the \
    intrinsics (hand-written vector assembly cannot be lowered). GCC's __builtin_cpu_supports and __builtin_cpu_init bring \
    libgcc's detection code with an XGETBV, which is not proven either: test with <cpuid.h> instead.")
}

/// What the returned binaries of a 32-bit build need from the system they run
/// on; part of the job's build metadata and read by the installer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirements {
    pub target: String,
    /// Highest `GLIBC_x` version needed by any file; `None`: no file needs one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glibc_required: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glibcxx_required: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cxxabi_required: Option<String>,
}

fn version_key(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.parse().unwrap_or(u64::MAX)).collect()
}

/// Checks the returned files of a 32-bit build before anything else looks at
/// them: every ELF file and every member of a static library is 32-bit x86
/// (a hard-coded compiler or a prebuilt 64-bit object does not pass), and no
/// file needs a library version newer than the target system has. The files
/// are read in a child process (`isaguard::ask`).
pub fn check_outputs(target: &CTarget, dir: &Path) -> Result<Option<Requirements>, crate::isaguard::Failure> {
    if !target.is_32_bit() {
        return Ok(None);
    }
    crate::isaguard::ask(dir, &crate::isaguard::Question::Needs { target: target.triple.to_string() }).map(Some)
}

/// The check itself (runs in the child process).
pub fn check_files(triple: &str, dir: &Path) -> Result<Requirements, String> {
    let target = get(Some(triple))?;
    let mut needs = Requirements { target: target.triple.to_string(), ..Default::default() };
    for name in crate::outputs::files(dir)? {
        let path = dir.join(&name);
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {}", name, e))?;
        if !meta.is_file() {
            continue;
        }
        if meta.len() > crate::swarog::SCAN_MAX_FILE_BYTES {
            // Not read whole; the scan refuses oversized binaries itself.
            let mut head = [0u8; 64];
            std::fs::File::open(&path)
                .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
                .map_err(|e| format!("{}: {}", name, e))?;
            check_machine(target, &name, &head)?;
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {}", name, e))?;
        match swarog_doctor::code::archive(&bytes) {
            Some(Ok(members)) => {
                for (member, data) in members {
                    check_machine(target, &format!("{}({})", name, member.trim_end_matches('/')), data)?;
                }
            }
            // A library the scan cannot read either: it judges that.
            Some(Err(_)) => {}
            None => {
                check_machine(target, &name, &bytes)?;
                for v in needed_versions(&bytes).map_err(|e| format!("{}: {}", name, e))? {
                    note(target, &name, &v, &mut needs)?;
                }
            }
        }
    }
    Ok(needs)
}

fn check_machine(target: &CTarget, name: &str, data: &[u8]) -> Result<(), String> {
    match swarog_doctor::elf::ident(data) {
        Some((machine, is64)) if machine != target.machine || is64 != (target.bits == 64) => Err(format!(
            "{}: not a {}-bit x86 file (ELF machine {}, {}-bit) in a build for {}; something in the project \
             compiled it for another machine (a compiler named by its full path, -m64, a prebuilt object)",
            name,
            target.bits,
            machine,
            if is64 { 64 } else { 32 },
            target.triple
        )),
        _ => Ok(()),
    }
}

/// Records version `v` (`GLIBC_2.34`) and refuses one above the ceiling.
fn note(target: &CTarget, file: &str, v: &str, needs: &mut Requirements) -> Result<(), String> {
    let Some((space, mut number)) = v.split_once('_') else { return Ok(()) };
    // A feature of the dynamic loader, named without a number: the release that brought it. One that is not
    // known here is newer than this table and so newer than any ceiling.
    if space == "GLIBC" && number.starts_with("ABI_") {
        number = match number {
            "ABI_DT_RELR" => "2.36",
            _ => "9999",
        };
    }
    let slot = match space {
        "GLIBC" => &mut needs.glibc_required,
        "GLIBCXX" => &mut needs.glibcxx_required,
        "CXXABI" => &mut needs.cxxabi_required,
        _ => return Ok(()),
    };
    // Names like GLIBC_PRIVATE or CXXABI_TM_1 are not versions.
    if !number.chars().all(|c| c.is_ascii_digit() || c == '.') || number.is_empty() {
        return Ok(());
    }
    if let Some((_, max)) = target.ceilings.iter().find(|(s, _)| *s == space) {
        if version_key(number) > version_key(max) {
            return Err(format!(
                "{}: needs {} but the system {} builds are for has at most {}_{}; the build used libraries other than \
                 the image's Debian 12 ones",
                file, v, target.triple, space, max
            ));
        }
    }
    if slot.as_deref().is_none_or(|old| version_key(number) > version_key(old)) {
        *slot = Some(number.to_string());
    }
    Ok(())
}

const SHT_GNU_VERNEED: u32 = 0x6fff_fffe;
/// In all tables of a file: more than any real file has.
const MAX_VERSIONS: usize = 4096;
/// A linker writes one table.
const MAX_TABLES: usize = 16;

/// Where the dynamic loader finds the needed versions: file offsets of the table and of its strings, from the
/// dynamic segment. The section headers say the same, but nothing needs them to run a program.
fn verneed_of_the_loader(e: &swarog_doctor::elf::Elf, bytes: &[u8]) -> Result<Option<(usize, usize)>, String> {
    use swarog_doctor::elf::PT_DYNAMIC;
    const DT_NULL: u64 = 0;
    const DT_STRTAB: u64 = 5;
    const DT_VERNEED: u64 = 0x6fff_fffe;
    // the loader keeps the last one it meets
    let Some(seg) = e.segments.iter().rev().find(|s| s.typ == PT_DYNAMIC) else { return Ok(None) };
    let word = if e.bitness == 64 { 8 } else { 4 };
    let at = |o: usize| {
        let b = bytes.get(o..o.checked_add(word)?)?;
        Some(b.iter().rev().fold(0u64, |v, x| v << 8 | u64::from(*x)))
    };
    let bad = || "a malformed dynamic segment".to_string();
    // through the program headers only, as the loader maps the file
    let mut o = e.load_offset(seg.vaddr).ok_or_else(bad)?;
    let (mut table, mut strings) = (None, None);
    loop {
        let (tag, value) = (at(o).ok_or_else(bad)?, at(o + word).ok_or_else(bad)?);
        match tag {
            DT_NULL => break,
            DT_STRTAB => strings = Some(value),
            DT_VERNEED => table = Some(value),
            _ => {}
        }
        o += 2 * word;
    }
    let Some(table) = table else { return Ok(None) };
    let off = |v: u64| e.load_offset(v).ok_or_else(bad);
    Ok(Some((off(table)?, off(strings.ok_or_else(bad)?)?)))
}

/// Every loaded section but the notes has lost its contents.
pub(crate) fn only_debug_information(e: &swarog_doctor::elf::Elf) -> bool {
    const SHT_NOTE: u32 = 7;
    const SHT_NOBITS: u32 = 8;
    const SHF_ALLOC: u64 = 2;
    let mut loaded = e.sections.iter().filter(|s| s.flags & SHF_ALLOC != 0 && s.typ != SHT_NOTE).peekable();
    loaded.peek().is_some() && loaded.all(|s| s.typ == SHT_NOBITS)
}

/// The versions of other libraries an ELF file needs (none for another file).
pub fn needed_versions(bytes: &[u8]) -> Result<Vec<String>, String> {
    let Some(e) = swarog_doctor::elf::Elf::parse(bytes) else { return Ok(Vec::new()) };
    let bad = || "a malformed version table".to_string();
    let u16at = |o: usize| bytes.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut out = Vec::new();
    let mut tables: Vec<(usize, usize)> = match verneed_of_the_loader(&e, bytes) {
        Ok(t) => t.into_iter().collect(),
        // `objcopy --only-keep-debug` leaves the program headers and takes the contents away: no program.
        Err(_) if only_debug_information(&e) => return Ok(Vec::new()),
        Err(m) => return Err(m),
    };
    for s in e.sections.iter().filter(|s| s.typ == SHT_GNU_VERNEED) {
        let table = (s.off, e.sections.get(s.link as usize).ok_or_else(bad)?.off);
        if !tables.contains(&table) {
            tables.push(table);
        }
        if tables.len() > MAX_TABLES {
            return Err(bad());
        }
    }
    let mut left = MAX_VERSIONS;
    for (table, strings) in tables {
        let mut need = table;
        loop {
            let count = u16at(need + 2).ok_or_else(bad)?;
            let mut aux = need + u32at(need + 8).ok_or_else(bad)? as usize;
            for _ in 0..count {
                left = left.checked_sub(1).ok_or_else(bad)?;
                let at = strings + u32at(aux + 8).ok_or_else(bad)? as usize;
                let rest = bytes.get(at..).ok_or_else(bad)?;
                let end = rest.iter().take(256).position(|c| *c == 0).ok_or_else(bad)?;
                out.push(String::from_utf8_lossy(&rest[..end]).into_owned());
                match u32at(aux + 12).ok_or_else(bad)? {
                    0 => break,
                    next => aux += next as usize,
                }
            }
            left = left.checked_sub(1).ok_or_else(bad)?;
            match u32at(need + 12).ok_or_else(bad)? {
                0 => break,
                next => need += next as usize,
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(flags: &[&str]) -> HardwareProfile {
        crate::hwdefaults::tests::profile(flags)
    }

    const CELERON_M: &[&str] = &["fpu", "vme", "cx8", "cmov", "mmx", "fxsr", "sse", "sse2", "nx"];

    #[test]
    fn the_profile_of_a_32_bit_cpu_chooses_i686() {
        assert_eq!(effective(None, &profile(CELERON_M)).as_deref(), Some(I686));
        assert_eq!(effective(None, &profile(&["fpu", "sse2", "lm"])), None);
        // A partial or a non-x86 list does not choose anything.
        assert_eq!(effective(None, &profile(&["sse2", "avx"])), None);
        assert_eq!(effective(None, &profile(&["asimd"])), None);
        assert_eq!(effective(None, &profile(&[])), None);
        // What the job names wins, both ways.
        assert_eq!(effective(Some(X86_64), &profile(CELERON_M)).as_deref(), Some(X86_64));
        assert_eq!(effective(Some(I686), &profile(&["lm"])).as_deref(), Some(I686));
    }

    #[test]
    fn unknown_targets_are_refused() {
        assert_eq!(get(None).unwrap().triple, X86_64);
        assert_eq!(get(Some(I686)).unwrap().bits, 32);
        assert!(get(Some("aarch64-unknown-linux-gnu")).unwrap_err().contains(I686));
    }

    #[test]
    fn flags_follow_sse2() {
        let t = get(Some(I686)).unwrap();
        assert_eq!(t.wrapper_flags(&profile(CELERON_M)), ["-march=i686", "-msse2", "-mfpmath=sse", "-D_FILE_OFFSET_BITS=64"]);
        assert_eq!(t.wrapper_flags(&profile(&["fpu", "sse"])), ["-march=i686", "-D_FILE_OFFSET_BITS=64"]);
        assert_eq!(t.swarog_cpu(&profile(CELERON_M)), "pentium-m");
        assert_eq!(t.swarog_cpu(&profile(&["fpu"])), "i686");
        let x = get(None).unwrap();
        assert!(x.wrapper_flags(&profile(CELERON_M)).is_empty() && x.guest_env(&profile(CELERON_M)).is_empty());
        assert_eq!(x.swarog_cpu(&profile(CELERON_M)), "x86-64");
    }

    #[test]
    fn versions_above_the_ceiling_are_refused() {
        let t = get(Some(I686)).unwrap();
        let mut n = Requirements::default();
        for v in ["GLIBC_2.1.3", "GLIBC_2.34", "GLIBC_2.4", "GCC_3.0", "GLIBC_PRIVATE", "CXXABI_TM_1", "GLIBCXX_3.4.30"] {
            note(t, "f", v, &mut n).unwrap();
        }
        assert_eq!((n.glibc_required.as_deref(), n.glibcxx_required.as_deref()), (Some("2.34"), Some("3.4.30")));
        for v in ["GLIBC_2.38", "GLIBCXX_3.4.32", "CXXABI_1.3.15"] {
            assert!(note(t, "prog", v, &mut n).unwrap_err().contains(v));
        }
    }

    /// The section headers are only a description: a program whose section table was cut off (`sstrip`) starts
    /// as before, so the versions it needs must still be found (the dynamic segment names them) or it is refused.
    #[test]
    fn versions_are_found_without_section_headers() {
        let mut exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let before = needed_versions(&exe).unwrap();
        assert!(!before.is_empty());
        exe[0x28..0x30].fill(0); // e_shoff
        exe[0x3a..0x40].fill(0); // e_shentsize, e_shnum, e_shstrndx
        if let Ok(after) = needed_versions(&exe) {
            assert!(!after.is_empty(), "a program without section headers seems to need no library version");
        }
    }

    /// `-Wl,-z,pack-relative-relocs` makes a program need the version `GLIBC_ABI_DT_RELR`, which glibc has from
    /// 2.36 on: the installer must not hear that an older one is enough.
    #[test]
    fn packed_relocations_need_glibc_2_36() {
        let t = get(Some(I686)).unwrap();
        let mut n = Requirements::default();
        for v in ["GLIBC_2.34", "GLIBC_ABI_DT_RELR"] {
            note(t, "f", v, &mut n).unwrap();
        }
        assert_eq!(n.glibc_required.as_deref(), Some("2.36"));
        assert!(note(t, "f", "GLIBC_ABI_SOMETHING_NEW", &mut n).is_err());
    }

    /// The loader maps the dynamic segment through the program headers. Section headers that name another file
    /// offset for it, and another type for the version table, change nothing for the loader.
    #[test]
    fn section_headers_cannot_hide_the_versions() {
        let mut exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let u = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        let (sh, n) = (u(&exe, 0x28), u16::from_le_bytes([exe[0x3c], exe[0x3d]]) as usize);
        // room for an empty dynamic section: zero bytes at the end of the file
        let zeros = exe.len();
        for i in 0..n {
            let h = sh + 64 * i;
            match u32::from_le_bytes(exe[h + 4..h + 8].try_into().unwrap()) {
                6 => exe[h + 24..h + 32].copy_from_slice(&(zeros as u64).to_le_bytes()),
                SHT_GNU_VERNEED => exe[h + 4..h + 8].copy_from_slice(&1u32.to_le_bytes()),
                _ => {}
            }
        }
        exe.extend([0u8; 4096]);
        let out = std::env::temp_dir().join(format!("koval_versions_{}", std::process::id()));
        std::fs::write(&out, &exe).unwrap();
        std::fs::set_permissions(&out, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        // A process that another test forks meanwhile may still hold the file open for writing (ETXTBSY).
        let mut tries = 0;
        let run = loop {
            match std::process::Command::new(&out).args(["--list", "no-such-test"]).output() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 100 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                other => break other.unwrap(),
            }
        };
        std::fs::remove_file(&out).ok();
        assert!(run.status.success(), "the changed program must still start");
        assert!(!needed_versions(&exe).is_ok_and(|v| v.is_empty()), "a running program seems to need no version");
    }

    /// Separate debug information (`objcopy --only-keep-debug`) keeps the program headers, not the contents:
    /// it is no program and needs no version.
    #[test]
    fn debug_files_are_no_programs() {
        let out = std::env::temp_dir().join(format!("koval_debug_{}", std::process::id()));
        let done = std::process::Command::new("objcopy").arg("--only-keep-debug").arg(std::env::current_exe().unwrap()).arg(&out).status();
        if !done.is_ok_and(|s| s.success()) {
            eprintln!("skipped: no objcopy");
            return;
        }
        let bytes = std::fs::read(&out).unwrap();
        std::fs::remove_file(&out).ok();
        assert_eq!(needed_versions(&bytes).unwrap(), Vec::<String>::new());
    }

    /// The limit is one for the file, however many tables name versions.
    #[test]
    fn versions_are_counted_over_all_tables() {
        let file = |tables: usize| {
            let (needs, aux) = (64, 64 + 16 * tables);
            let strings = aux + 16 * 100;
            let headers = strings + 16;
            let mut b = vec![0u8; headers + 64 * (tables + 1)];
            b[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
            (b[16], b[18], b[58], b[60]) = (3, 62, 64, tables as u8 + 1);
            b[40..48].copy_from_slice(&(headers as u64).to_le_bytes());
            b[strings..strings + 9].copy_from_slice(b"GLIBC_2.5");
            for i in 0..tables {
                let need = needs + 16 * i;
                b[need + 2] = 100;
                b[need + 8..need + 12].copy_from_slice(&((aux - need) as u32).to_le_bytes());
                let h = headers + 64 * (i + 1);
                b[h + 4..h + 8].copy_from_slice(&SHT_GNU_VERNEED.to_le_bytes());
                b[h + 24..h + 32].copy_from_slice(&(need as u64).to_le_bytes());
            }
            // The string table is section 0, at offset `strings`.
            b[headers + 24..headers + 32].copy_from_slice(&(strings as u64).to_le_bytes());
            for i in 0..99 {
                b[aux + 16 * i + 12] = 16;
            }
            b
        };
        assert_eq!(needed_versions(&file(2)).unwrap().first().map(String::as_str), Some("GLIBC_2.5"));
        assert!(needed_versions(&file(50)).is_err());
        // Few tables, many versions in each.
        let mut many = file(10);
        let aux = 64 + 16 * 10;
        many[aux + 12..aux + 16].fill(0);
        assert_eq!(needed_versions(&many).unwrap().len(), 10);
    }

    /// The test program itself is 64-bit and needs glibc versions.
    #[test]
    fn reads_the_versions_of_a_real_binary_and_refuses_its_class() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let versions = needed_versions(&exe).unwrap();
        assert!(versions.iter().any(|v| v.starts_with("GLIBC_2.")), "{:?}", versions);
        let t = get(Some(I686)).unwrap();
        assert!(check_machine(t, "p", &exe).unwrap_err().contains("not a 32-bit x86 file"));
        assert!(check_machine(t, "script", b"#!/bin/sh\n").is_ok());
        assert!(needed_versions(b"text").unwrap().is_empty());
    }
}
