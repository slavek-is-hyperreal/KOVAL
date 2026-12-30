//! Who builds: the part of the cache key that names the server itself, so that
//! a program built before an update is not served after it.
//!
//! Everything compiled into the executable (the guest scripts, the extractor,
//! the scan, the packing, the compiler flags the server adds) is named by the
//! SHA-256 of the executable. A file outside it that takes part in a build has
//! to be hashed here; the tests of this module list those files and every
//! program the server starts, and fail on one they do not know.

use std::path::Path;
#[cfg(not(test))]
use std::sync::OnceLock;

/// The identity of the server build in unit tests, so that keys stay readable.
#[cfg(test)]
pub(crate) const TEST_SERVER: &str = "test-server";

/// The configuration of the jail helper (`core/sandbox/koval-jail`).
const JAIL_CONF: &str = if cfg!(test) { "/nonexistent/jail.conf" } else { "/etc/koval/jail.conf" };

/// SHA-256 of the executable that is running. `/proc/self/exe` is that very
/// file even after an update has replaced it on disk.
fn running_executable() -> Result<String, String> {
    crate::sandbox::cached_sha256(Path::new("/proc/self/exe")).map_err(|e| format!("cannot identify the running server: {e}"))
}

/// The `cargo` that vendors the dependencies of a Rust build. When there is no
/// toolchain, vendoring fails too and nothing is stored under the key.
fn vendoring_cargo() -> String {
    crate::fetch::host_sysroot()
        .and_then(|s| crate::sandbox::cached_sha256(&s.join("bin/cargo")))
        .unwrap_or_else(|_| "unavailable".to_string())
}

/// SHA-256 of a file that may be absent.
fn optional_file(p: &Path) -> Result<String, String> {
    match std::fs::metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("none".to_string()),
        _ => crate::sandbox::cached_sha256(p),
    }
}

/// Who builds a job: the server executable and the files outside it that take
/// part in this kind of build. Part of the cache key.
pub fn identity(cfg: &crate::sandbox::Config, in_vm: bool, no_vendoring: bool) -> Result<String, String> {
    let mut id = format!("server={}", server()?);
    // The jail helper starts the VM with its own copy of the boot arguments.
    if in_vm && cfg.mode == crate::sandbox::Mode::Jail {
        let helper = crate::sandbox::cached_sha256(&cfg.helper).map_err(|e| format!("cannot identify the jail helper: {e}"))?;
        id.push_str(&format!(" jail={helper} conf={}", optional_file(Path::new(JAIL_CONF))?));
    }
    // In a VM a Rust project's dependencies are vendored on the host first.
    if in_vm && !no_vendoring {
        let cargo = if cfg!(test) { "test-cargo".to_string() } else { vendoring_cargo() };
        id.push_str(&format!(" cargo={cargo}"));
    }
    Ok(id)
}

/// Computed once, at the start of the server (`main`).
pub fn server() -> Result<&'static str, String> {
    #[cfg(test)]
    return Ok(TEST_SERVER);
    #[cfg(not(test))]
    {
        static ID: OnceLock<Result<String, String>> = OnceLock::new();
        ID.get_or_init(running_executable).as_deref().map_err(Clone::clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
    }

    /// The file without the test modules written in it: from `#[cfg(test)]`
    /// and `mod ... {` to the closing brace in the first column that a blank
    /// line or the end of the file follows (a brace of a fixture inside a
    /// string is not followed by one). Code after such a module stays.
    fn without_test_modules(text: &str) -> String {
        let mut lines = text.lines().peekable();
        let mut out = String::new();
        while let Some(line) = lines.next() {
            let opens = |l: &&str| l.contains("mod ") && l.ends_with('{');
            if line == "#[cfg(test)]" && lines.peek().is_some_and(opens) {
                while let Some(l) = lines.next() {
                    if l == "}" && lines.peek().is_none_or(|n| n.is_empty()) {
                        break;
                    }
                }
                continue;
            }
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    #[test]
    fn code_after_a_test_module_is_still_scanned() {
        let text = "a();\n#[cfg(test)]\nmod t {\n    const C: &str = \"\n}\nint x;\";\n}\n\nb();\n";
        assert_eq!(without_test_modules(text), "a();\n\nb();\n");
    }

    /// The server's sources without their unit tests.
    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                let name = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if p.is_dir() {
                    walk(&p, root, out);
                } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    out.push((name, without_test_modules(&text)));
                }
            }
        }
        let root = repo().join("core/server/src");
        let mut out = Vec::new();
        walk(&root, &root, &mut out);
        out
    }

    #[test]
    fn the_server_is_named_by_the_digest_of_the_running_executable() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(running_executable().unwrap(), format!("{:x}", Sha256::digest(&exe)));
    }

    #[test]
    fn the_vendoring_cargo_is_named_by_its_digest() {
        let cargo = crate::fetch::host_sysroot().unwrap().join("bin/cargo");
        assert_eq!(vendoring_cargo(), format!("{:x}", Sha256::digest(std::fs::read(cargo).unwrap())));
    }

    #[test]
    fn a_missing_jail_helper_is_an_error_not_a_key() {
        let cfg = crate::sandbox::Config::from_lookup(|k| (k == "KOVAL_SANDBOX").then(|| "host-unsafe-dev".to_string())).unwrap();
        let cfg = crate::sandbox::Config { mode: crate::sandbox::Mode::Jail, helper: "/nonexistent/koval-jail".into(), ..cfg };
        assert!(identity(&cfg, true, true).unwrap_err().contains("jail helper"));
    }

    /// Every file of `core/sandbox` and of the two language plugins is
    /// in the key or takes no part in a build. A new file fails here until
    /// somebody says which.
    #[test]
    fn every_sandbox_file_is_accounted_for() {
        #[derive(Clone, Copy)]
        enum How {
            /// Compiled into the server, so in the digest of the executable.
            Embedded,
            /// Hashed on the host by `identity`.
            Hashed,
            /// Used to set the host or a guest image up, or to test it.
            NoPartInABuild,
        }
        use How::*;
        /// The folder, how the server's sources reach it, its files.
        type Folder = (&'static str, &'static str, &'static [(&'static str, How)]);
        let known: [Folder; 3] = [
            ("core/sandbox", "../../../sandbox", &[
                ("extract-output.py", Embedded),
                ("guest-ext-link.sh", Embedded),
                ("guest-init.sh", Embedded),
                ("guest-time-travel.sh", Embedded),
                ("koval-jail", Hashed),
                ("kernel", NoPartInABuild),
                ("selftest.sh", NoPartInABuild),
                ("setup-host.sh", NoPartInABuild),
                ("test-extractor.sh", NoPartInABuild),
                ("test-jail.sh", NoPartInABuild),
            ]),
            ("plugins/c", "../../../../plugins/c", &[
                ("add-program.sh", NoPartInABuild),
                ("build-c-image.sh", NoPartInABuild),
                ("build.sh", NoPartInABuild),
                ("docs", NoPartInABuild),
                ("guest-build-c.sh", Embedded),
                ("i686", NoPartInABuild),
                ("lang", NoPartInABuild),
                ("manifest.json", NoPartInABuild),
                // In the image of the plugin, whose digest is in the key.
                ("plugin", NoPartInABuild),
                ("tests", NoPartInABuild),
                ("tools.json", NoPartInABuild),
            ]),
            ("plugins/rust", "../../../../plugins/rust", &[
                ("add-program.sh", NoPartInABuild),
                ("build-rust-image.sh", NoPartInABuild),
                ("build.sh", NoPartInABuild),
                ("docs", NoPartInABuild),
                ("guest-build-rust.sh", Embedded),
                ("lang", NoPartInABuild),
                ("manifest.json", NoPartInABuild),
                // In the image of the plugin, whose digest is in the key.
                ("plugin", NoPartInABuild),
                ("swarog-rust-in-image.sh", NoPartInABuild),
                ("tests", NoPartInABuild),
                ("tools.json", NoPartInABuild),
            ]),
        ];
        let code: String = sources().into_iter().map(|(_, c)| c).collect();
        for (folder, from_sources, files) in known {
            let found: BTreeSet<String> = std::fs::read_dir(repo().join(folder))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(found, files.iter().map(|(n, _)| n.to_string()).collect(), "{folder}: a new file: is it in the cache key?");
            for (name, how) in files {
                let embedded = code.contains(&format!("include_str!(\"{from_sources}/{name}\")"));
                assert_eq!(embedded, matches!(how, Embedded), "{name}");
            }
        }
    }

    /// The first argument of every call that starts a program.
    fn started(code: &str) -> Vec<String> {
        let mut found = Vec::new();
        for call in ["Command::new(", "run_with_timeout(", "run_with_timeout_ex(", "run_watched(", "start_command(", "run_ok(", "system_tool("] {
            for (at, _) in code.match_indices(call) {
                if code[..at].ends_with("fn ") {
                    continue;
                }
                let rest = code[at + call.len()..].trim_start();
                let mut depth = 0;
                let end = rest.find(|c| {
                    match c {
                        '(' | '[' => depth += 1,
                        ')' | ']' if depth > 0 => depth -= 1,
                        ')' | ',' if depth == 0 => return true,
                        _ => {}
                    }
                    false
                });
                found.push(rest[..end.expect("end of the argument")].trim().to_string());
            }
        }
        found
    }

    /// Every program the server starts, and why the cache key does or does not
    /// need it. A new one fails here: if its version or content can change a
    /// built program, `identity` has to hash it.
    #[test]
    fn every_program_the_server_starts_is_accounted_for() {
        #[rustfmt::skip]
        let known: &[(&str, &str, &str)] = &[
            (r#"advisories/tests.rs"#, r#""dpkg""#, r#"only in a test: compares our order of Debian versions with dpkg's"#),
            (r#"backend/rust.rs"#, r#""cargo""#, r#"build without a VM: its version is the toolchain field"#),
            (r#"backend/rust.rs"#, r#"tool"#, r#"`rustc -vV` / `cargo -vV`: the toolchain field"#),
            (r#"backend/rust.rs"#, r#""tar""#, r#"packs a build without a VM; the files in the archive do not depend on it"#),
            (r#"worker.rs"#, r#""tar""#, r#"packs; the files in the archive do not depend on it"#),
            (r#"worker.rs"#, r#""kill""#, r#"stops a build"#),
            (r#"worker.rs"#, r#"program"#, r#"the runner behind `run_with_timeout`: its callers are listed"#),
            (r#"hostgit.rs"#, r#"program"#, r#"git, through `prlimit` when the host has it: fetches the commits, which are in the key"#),
            (r#"hostgit.rs"#, r#""git""#, r#"`git --version`: decides whether a source is fetched, not what is built from it"#),
            (r#"fetch.rs"#, r#""rustc""#, r#"finds the toolchain whose cargo is hashed"#),
            (r#"fetch.rs"#, r#""bwrap""#, r#"isolates the vendoring cargo, which is hashed"#),
            (r#"fetched.rs"#, r#""bwrap""#, r#"isolates the process that unpacks; the archive's digest is in the key"#),
            (r#"fetched.rs"#, r#"program"#, r#"gzip, xz, bzip2 or zstd: gives the content of an archive whose digest is in the key"#),
            (r#"pgo.rs"#, r#""rustc""#, r#"finds llvm-profdata; the merged profile is hashed"#),
            (r#"pgo.rs"#, r#""bwrap""#, r#"merges profiles; the merged profile is hashed"#),
            (r#"swarog.rs"#, r#"tool"#, r#"unsquashfs: reads the plugin identity, which is in the key"#),
            (r#"guard/selfwatch.rs"#, r#"tool"#, r#"unsquashfs: names the packages of an image, for advisories"#),
            (r#"guard/selfwatch.rs"#, r#"path"#, r#"`firecracker --version`, for people"#),
            (r#"isaguard.rs"#, r#"program"#, r#"the proof child: this same executable, through `prlimit` when the host has it"#),
            (r#"plugins/store.rs"#, r#"sandbox"#, r#"bwrap: isolates this same executable while it reads a plugin package or looks into it at its import, and unsquashfs while it reads the SWARog identity in a plugin's image; the plugin's digest and that identity are in the key"#),
            (r#"plugins/tests.rs"#, r#""bwrap""#, r#"only in a test: what the sandbox of the package reader hides"#),
            (r#"plugins/tests.rs"#, r#"w.dir.join("liar")"#, r#"only in a test: a script in place of the sandbox"#),
            (r#"plugins/tests.rs"#, r#"&path"#, r#"only in a test: a script in place of the sandbox"#),
            (r#"plugins/tests.rs"#, r#""bash""#, r#"only in a test: makes a very deep folder"#),
            (r#"plugins/tests.rs"#, r#""sleep""#, r#"only in a test: holds a lock"#),
            (r#"plugins/tests.rs"#, r#"std::env::current_exe().unwrap()"#, r#"only in a test: the tests' own executable, which is killed"#),
            (r#"sandbox/mod.rs"#, r#"program"#, r#"the runner behind `run_ok`: its callers are listed"#),
            (r#"sandbox/mod.rs"#, r#""cp""#, r#"copies the input tree"#),
            (r#"sandbox/mod.rs"#, r#"&system_tool("cp")"#, r#"copies the input tree"#),
            (r#"sandbox/mod.rs"#, r#""mkfs.ext4""#, r#"makes the input disks"#),
            (r#"sandbox/mod.rs"#, r#"&system_tool("mkfs.ext4")"#, r#"makes the input disks"#),
            (r#"sandbox/mod.rs"#, r#""python3""#, r#"runs the extractor, which is in the executable"#),
            (r#"sandbox/mod.rs"#, r#"&system_tool("python3")"#, r#"runs the extractor, which is in the executable"#),
            (r#"sandbox/mod.rs"#, r#""sudo""#, r#"runs the jail helper, which is hashed"#),
            (r#"sandbox/mod.rs"#, r#"&system_tool("sudo")"#, r#"runs the jail helper, which is hashed"#),
            (r#"sandbox/mod.rs"#, r#"&fc"#, r#"Firecracker: runs the VM, compiles nothing"#),
        ];
        let found: BTreeSet<(String, String)> =
            sources().iter().flat_map(|(file, code)| started(code).into_iter().map(|p| (file.clone(), p))).collect();
        let listed: BTreeSet<(String, String)> = known.iter().map(|(f, p, _)| (f.to_string(), p.to_string())).collect();
        assert_eq!(found, listed, "a program the server starts: is it in the cache key?");
    }
}
