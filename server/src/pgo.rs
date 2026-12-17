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

pub fn merge_command(profiles_dir: &Path, output_path: &Path) -> Result<Command, std::io::Error> {
    let mut cmd = Command::new(llvm_profdata_path());
    cmd.arg("merge");

    let mut has_files = false;
    for entry in std::fs::read_dir(profiles_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("profraw") {
            cmd.arg(path);
            has_files = true;
        }
    }

    if !has_files {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "No .profraw files found in directory",
        ));
    }

    cmd.arg("--output");
    cmd.arg(output_path);

    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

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

    #[test]
    fn test_merge_command() {
        // Create a temporary directory and some dummy .profraw files
        let tmp_dir = std::env::temp_dir().join("test_merge_command_dir");
        std::fs::create_dir_all(&tmp_dir).unwrap();
        
        let file1 = tmp_dir.join("1.profraw");
        let file2 = tmp_dir.join("2.profraw");
        let other_file = tmp_dir.join("other.txt");
        
        File::create(&file1).unwrap();
        File::create(&file2).unwrap();
        File::create(&other_file).unwrap();
        
        let output = tmp_dir.join("merged.profdata");
        
        let cmd = merge_command(&tmp_dir, &output).unwrap();
        assert!(cmd.get_program().to_str().unwrap().ends_with("llvm-profdata"));
        
        let args: Vec<String> = cmd.get_args().map(|a| a.to_str().unwrap().to_string()).collect();
        assert_eq!(args[0], "merge");
        assert!(args.contains(&file1.to_str().unwrap().to_string()));
        assert!(args.contains(&file2.to_str().unwrap().to_string()));
        assert!(!args.contains(&other_file.to_str().unwrap().to_string()));
        
        // Output flag and path
        assert!(args.contains(&"--output".to_string()));
        assert!(args.contains(&output.to_str().unwrap().to_string()));
        
        // Clean up
        std::fs::remove_dir_all(&tmp_dir).unwrap();
    }
}
