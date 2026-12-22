use std::path::{Path, PathBuf};
use std::process::Command;

pub fn instrument_flags(job_id: &str, base_dir: &Path) -> Vec<String> {
    vec![
        "-C".to_string(),
        format!("profile-generate={}/pgo/{}", base_dir.display(), job_id),
    ]
}

pub fn optimize_flags(profdata_path: &Path) -> Vec<String> {
    vec![
        "-C".to_string(),
        format!("profile-use={}", profdata_path.display()),
        "-C".to_string(),
        "llvm-args=-pgo-warn-missing-function".to_string(),
    ]
}

/// Locates an `llvm-profdata` whose LLVM version matches rustc's, because
/// `.profraw` files are only readable by the same LLVM major version.
/// Order: `KOVAL_LLVM_PROFDATA`, the rustup `llvm-tools` component of the
/// active toolchain, then `llvm-profdata` on `PATH`.
pub fn llvm_profdata_path() -> PathBuf {
    if let Some(p) = std::env::var_os("KOVAL_LLVM_PROFDATA") {
        return PathBuf::from(p);
    }
    if let Some(p) = rustc_llvm_tools_profdata() {
        return p;
    }
    PathBuf::from("llvm-profdata")
}

fn rustc_llvm_tools_profdata() -> Option<PathBuf> {
    let sysroot = Command::new("rustc").args(["--print", "sysroot"]).output().ok()?;
    let version = Command::new("rustc").arg("-vV").output().ok()?;
    if !sysroot.status.success() || !version.status.success() {
        return None;
    }
    let sysroot = String::from_utf8_lossy(&sysroot.stdout).trim().to_string();
    let host = String::from_utf8_lossy(&version.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(|h| h.trim().to_string()))?;
    let p = Path::new(&sysroot).join("lib/rustlib").join(host).join("bin/llvm-profdata");
    p.is_file().then_some(p)
}

/// Limits of one merge.
const MERGE_ADDRESS_SPACE: u64 = 4 << 30;
const MERGE_FILE_SIZE: u64 = 1 << 30;
const MERGE_TIMEOUT_SECS: u64 = 300;

/// Merges the uploaded `.profraw` files of `profiles_dir` into `output`.
///
/// The files come from a user and the tool is a parser written in C++, so it runs as
/// untrusted code does: in a bwrap sandbox without network, environment or home, with the
/// profiles read-only, one empty writable directory, and limits on memory, time and output.
/// Without bwrap there is no merge.
pub fn merge(profiles_dir: &Path, output: &Path) -> Result<(), String> {
    merge_with(&llvm_profdata_path(), profiles_dir, output)
}

fn merge_with(tool: &Path, profiles_dir: &Path, output: &Path) -> Result<(), String> {
    let dir = std::fs::canonicalize(profiles_dir).map_err(|_| "the profiles directory is not accessible".to_string())?;
    let mut inputs: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".profraw") && entry.file_type().is_ok_and(|t| t.is_file()) {
            inputs.push(format!("/in/{name}"));
        }
    }
    if inputs.is_empty() {
        return Err("no .profraw files to merge".to_string());
    }
    inputs.sort();

    let work = dir.join(format!("merge-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&work).map_err(|e| format!("cannot create the merge directory: {e}"))?;
    let r = run_merge(tool, &dir, &work, &inputs).and_then(|()| {
        let made = work.join("merged.profdata");
        // Written by the sandboxed tool: only a regular file is taken.
        match std::fs::symlink_metadata(&made) {
            Ok(m) if m.is_file() => std::fs::rename(&made, output).map_err(|e| format!("cannot store the merged profile: {e}")),
            _ => Err("llvm-profdata wrote no profile".to_string()),
        }
    });
    std::fs::remove_dir_all(&work).ok();
    r
}

fn run_merge(tool: &Path, dir: &Path, work: &Path, inputs: &[String]) -> Result<(), String> {
    let mut a: Vec<String> = ["--unshare-all", "--die-with-parent", "--clearenv", "--new-session"].map(String::from).to_vec();
    a.extend(crate::fetch::system_dirs());
    a.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"].map(String::from));
    // The tool with the libraries beside it, unless it is one of the system's.
    let tool = resolve(tool).ok_or("llvm-profdata not found")?;
    let program = if tool.starts_with("/usr") {
        tool.to_string_lossy().into_owned()
    } else {
        let root = tool.parent().and_then(Path::parent).ok_or("llvm-profdata not found")?;
        a.extend(["--ro-bind".to_string(), root.to_string_lossy().into_owned(), "/tool".to_string()]);
        format!("/tool/bin/{}", tool.file_name().unwrap_or_default().to_string_lossy())
    };
    a.extend(["--ro-bind".to_string(), dir.to_string_lossy().into_owned(), "/in".to_string()]);
    a.extend(["--bind".to_string(), work.to_string_lossy().into_owned(), "/out".to_string()]);
    a.extend(["--chdir", "/out", "/usr/bin/prlimit"].map(String::from));
    a.extend([
        format!("--as={MERGE_ADDRESS_SPACE}"),
        format!("--fsize={MERGE_FILE_SIZE}"),
        format!("--cpu={MERGE_TIMEOUT_SECS}"),
        "--core=0".to_string(),
        program,
        "merge".to_string(),
    ]);
    a.extend(inputs.iter().cloned());
    a.extend(["--output", "/out/merged.profdata"].map(String::from));
    let args: Vec<&str> = a.iter().map(String::as_str).collect();
    let out = crate::worker::run_with_timeout("bwrap", &args, &std::collections::HashMap::new(), Path::new("/"), MERGE_TIMEOUT_SECS)
        .map_err(|e| format!("the merge did not run: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err: String = String::from_utf8_lossy(&out.stderr).chars().filter(|c| !c.is_control() || *c == '\n').take(2000).collect();
    Err(format!("llvm-profdata merge failed: {}", err.trim()))
}

/// The real file of a tool given by path or by name.
fn resolve(tool: &Path) -> Option<PathBuf> {
    if tool.components().count() > 1 {
        return std::fs::canonicalize(tool).ok();
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| std::fs::canonicalize(d.join(tool)).ok().filter(|p| p.is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_instrument_flags() {
        let flags = instrument_flags("abc123", Path::new("/artifacts"));
        assert!(flags.contains(&"-C".to_string()));
        assert!(flags.contains(&"profile-generate=/artifacts/pgo/abc123".to_string()));
    }

    #[test]
    fn test_optimize_flags() {
        let flags = optimize_flags(Path::new("/artifacts/pgo/abc123/merged.profdata"));
        assert!(flags.contains(&"-C".to_string()));
        assert!(flags.contains(&"profile-use=/artifacts/pgo/abc123/merged.profdata".to_string()));
        assert!(flags.contains(&"llvm-args=-pgo-warn-missing-function".to_string()));
    }

    /// The merge tool must speak the same LLVM major version as rustc,
    /// otherwise every PGO profile merge fails.
    #[test]
    fn test_llvm_profdata_matches_rustc_llvm() {
        fn llvm_major(text: &str) -> Option<String> {
            text.split("LLVM version")
                .nth(1)?
                .trim_start_matches(|c: char| c == ':' || c.is_whitespace())
                .split('.')
                .next()
                .map(|s| s.to_string())
        }
        let rustc = Command::new("rustc").arg("-vV").output().expect("rustc available");
        let rustc_major = llvm_major(&String::from_utf8_lossy(&rustc.stdout)).expect("rustc reports LLVM version");
        let tool = Command::new(llvm_profdata_path())
            .arg("--version")
            .output()
            .expect("llvm-profdata must be available (rustup component add llvm-tools)");
        let tool_major = llvm_major(&String::from_utf8_lossy(&tool.stdout)).expect("llvm-profdata reports LLVM version");
        assert_eq!(rustc_major, tool_major, "llvm-profdata LLVM major must match rustc's");
    }

    /// A stand-in for the tool at `<root>/bin/llvm-profdata`, and a profiles directory.
    fn fixture(name: &str, script: &str) -> (PathBuf, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("koval_merge_{name}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("root/bin")).unwrap();
        std::fs::create_dir_all(d.join("profiles")).unwrap();
        let tool = d.join("root/bin/llvm-profdata");
        std::fs::write(&tool, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(d.join("profiles/1.profraw"), "one").unwrap();
        std::fs::write(d.join("profiles/2.profraw"), "two").unwrap();
        std::fs::write(d.join("profiles/other.txt"), "no").unwrap();
        (d.clone(), tool, d.join("profiles"))
    }

    /// Some build containers do not allow user namespaces.
    fn no_bwrap() -> bool {
        let ok = Command::new("bwrap").args(["--unshare-all", "--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("skipped: bwrap cannot make a sandbox here");
        }
        !ok
    }

    #[test]
    fn merge_runs_the_tool_in_a_sandbox() {
        if no_bwrap() {
            return;
        }
        let (d, tool, profiles) = fixture(
            "ok",
            "{ echo \"$@\"; cat /in/1.profraw; echo; env | grep -c KOVAL; ls /home /etc 2>&1 | grep -c .; ls /sys/class/net 2>/dev/null; touch /in/x 2>&1; ulimit -v; } > /out/merged.profdata; exit 0",
        );
        let out = profiles.join("merged.profdata");
        merge_with(&tool, &profiles, &out).unwrap();
        let t = std::fs::read_to_string(&out).unwrap();
        let l: Vec<&str> = t.lines().collect();
        assert_eq!(l[0], "merge /in/1.profraw /in/2.profraw --output /out/merged.profdata");
        assert_eq!(l[1], "one");
        assert_eq!(l[2], "0", "no environment: {t}");
        assert!(t.contains("Read-only file system"), "the profiles are read-only: {t}");
        assert_eq!(*l.last().unwrap(), (MERGE_ADDRESS_SPACE / 1024).to_string(), "{t}");
        assert!(!t.contains("eth") && !t.contains("enp") && !t.contains("wl"), "no network: {t}");
        // The host's own files are not there.
        std::fs::write(&tool, format!("#!/bin/sh\ntest -e {} && echo seen > /out/merged.profdata\n", d.join("profiles/other.txt").display())).unwrap();
        assert!(merge_with(&tool, &profiles, &out).unwrap_err().contains("failed"));
        assert_eq!(std::fs::read_dir(&profiles).unwrap().count(), 4, "the work directories are gone");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn merge_takes_only_a_regular_file() {
        if no_bwrap() {
            return;
        }
        let (d, tool, profiles) = fixture("link", "ln -s /etc/passwd /out/merged.profdata");
        let out = profiles.join("merged.profdata");
        assert!(merge_with(&tool, &profiles, &out).unwrap_err().contains("wrote no profile"));
        assert!(!out.exists());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn merge_refuses_a_broken_profile_and_an_empty_directory() {
        let (d, tool, profiles) = fixture("bad", "exit 0");
        for f in ["1.profraw", "2.profraw"] {
            std::fs::remove_file(profiles.join(f)).unwrap();
        }
        assert!(merge_with(&tool, &profiles, &profiles.join("m")).unwrap_err().contains("no .profraw"));
        if !no_bwrap() && resolve(&llvm_profdata_path()).is_some() {
            std::fs::write(profiles.join("1.profraw"), "not a profile").unwrap();
            assert!(merge(&profiles, &profiles.join("m")).unwrap_err().contains("merge failed"));
        }
        std::fs::remove_dir_all(d).ok();
    }
}
