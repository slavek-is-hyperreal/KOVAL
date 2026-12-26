//! Archives of `[[fetch]]` as the server unpacks them: a process of its own
//! in bwrap. Needs bwrap and user namespaces.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("koval_unpack_{}", uuid()));
    std::fs::create_dir_all(d.join("into")).unwrap();
    d
}

fn uuid() -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("{}_{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst))
}

/// The archive a bash script prints, unpacked with these limits.
fn unpack(d: &Path, script: &str, mib: u64, entries: u64) -> Output {
    let o = Command::new("bash").arg("-ec").arg(script).current_dir(d).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    std::fs::write(d.join("archive"), o.stdout).unwrap();
    Command::new(env!("CARGO_BIN_EXE_server")).arg("__unpack-apart").arg(d.join("archive")).arg(d.join("into")).args([(mib << 20).to_string(), entries.to_string()]).output().unwrap()
}

#[test]
fn every_compression_is_unpacked_in_the_sandbox() {
    for option in ["-z", "-J", "-j", "--zstd", "-b20"] {
        let d = dir();
        let o = unpack(&d, &format!("mkdir p; echo x > p/f; ln -s f p/l; tar -c {option} p"), 10, 100);
        assert!(o.status.success(), "{option}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert_eq!(std::fs::read_to_string(d.join("into/p/f")).unwrap(), "x\n", "{option}");
        assert_eq!(std::fs::read_link(d.join("into/p/l")).unwrap(), Path::new("f"));
        std::fs::remove_dir_all(d).ok();
    }
}

#[test]
fn hostile_archives_are_refused_with_the_reason() {
    for (script, why) in [
        ("mkdir p; ln -s /etc/passwd p/l; tar -cz p", "points to"),
        ("mkfifo f; tar -cz f", "neither a file"),
        ("head -c 41943040 /dev/zero > z; tar -cz z", "10 MiB"),
        ("mkdir p; for i in $(seq 120); do : > p/$i; done; tar -cz p", "more than 100 entries"),
        ("echo x > f; tar -cz f | head -c 40", "read"),
    ] {
        let d = dir();
        let o = unpack(&d, script, 10, 100);
        let said = String::from_utf8_lossy(&o.stdout).into_owned();
        assert_eq!(o.status.code(), Some(1), "{script}: {said}");
        assert!(said.starts_with("refused: ") && said.contains(why), "{script}: {said}");
        std::fs::remove_dir_all(d).ok();
    }
}
