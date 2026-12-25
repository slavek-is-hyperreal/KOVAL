//! The result kept on the machine, so that long measurements are paid for once.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use schema::HardwareProfile;

/// Version of the measuring methods. Raise it when a measured value changes its meaning or method: saved
/// results of other versions are measured again.
pub const VERSION: u32 = 2;

pub fn rank(level: &str) -> u8 {
    match level {
        "quick" => 1,
        "standard" => 2,
        "full" => 3,
        _ => 0,
    }
}

/// Puts the measurements of `old` into `now`, which holds the facts just read, when they are still good for
/// the level asked for: same probe version, processor, CPU count and RAM, a level at least as high, measured
/// completely. What was marked uncertain stays marked.
pub fn reuse(old: &HardwareProfile, now: &mut HardwareProfile, level: &str) -> bool {
    let (Some(o), Some(n)) = (old.probe.as_ref(), now.probe.as_ref()) else { return false };
    // A kernel update moves MemTotal by a little; new or removed memory moves it by much more.
    let ram_same = old.memory.total_bytes.abs_diff(now.memory.total_bytes) <= now.memory.total_bytes / 50;
    let good = o.version == VERSION
        && o.complete
        && o.cpu_model.is_some()
        && o.cpu_model == n.cpu_model
        && ram_same
        && old.cpu.core_count == now.cpu.core_count
        && rank(&o.level) >= rank(level);
    if !good {
        return false;
    }
    let mut report = o.clone();
    report.virtualized = n.virtualized;
    report.core_kinds = n.core_kinds.clone();
    let mut memory = old.memory.clone();
    memory.total_bytes = now.memory.total_bytes;
    memory.available_bytes = now.memory.available_bytes;
    now.memory = memory;
    now.storage.o_direct = old.storage.o_direct;
    now.storage.read_speed_mbs = old.storage.read_speed_mbs;
    now.storage.write_speed_mbs = old.storage.write_speed_mbs;
    now.probe = Some(report);
    true
}

pub fn load(path: &Path) -> Option<HardwareProfile> {
    let mut text = String::new();
    fs::File::open(path).ok()?.take(1 << 20).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes the profile readable by its owner only, all at once.
pub fn store(path: &Path, profile: &HardwareProfile) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let temp = dir.join(format!(".probe-{}.tmp", std::process::id()));
    let _ = fs::remove_file(&temp);
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temp)?;
    let written = file
        .write_all(serde_json::to_string(profile)?.as_bytes())
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::{ProbeReport, Uncertain};

    fn profile(level: &str) -> HardwareProfile {
        let mut p = HardwareProfile::default();
        p.cpu.core_count = 4;
        p.memory.total_bytes = 8 << 30;
        p.probe = Some(ProbeReport { version: VERSION, level: level.into(), complete: true, cpu_model: Some("X".into()), ..Default::default() });
        p
    }

    fn reused(old: &HardwareProfile, level: &str) -> Option<HardwareProfile> {
        let mut now = profile(level);
        now.memory.available_bytes = 77;
        reuse(old, &mut now, level).then_some(now)
    }

    #[test]
    fn measurements_are_reused_only_for_the_same_machine_and_level() {
        let mut old = profile("standard");
        old.memory.bandwidth_mbs = 123.0;
        let now = reused(&old, "quick").unwrap();
        assert_eq!((now.memory.bandwidth_mbs, now.memory.available_bytes), (123.0, 77));
        assert_eq!(now.probe.unwrap().level, "standard");
        assert!(reused(&old, "standard").is_some());
        assert!(reused(&old, "full").is_none(), "a higher level is measured");

        type Change = fn(&mut HardwareProfile);
        let changes: [Change; 5] = [
            |p| p.probe.as_mut().unwrap().version += 1,
            |p| p.probe.as_mut().unwrap().cpu_model = Some("Y".into()),
            |p| p.probe.as_mut().unwrap().complete = false,
            |p| p.memory.total_bytes = 16 << 30,
            |p| p.cpu.core_count = 8,
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut other = old.clone();
            change(&mut other);
            assert!(reused(&other, "quick").is_none(), "change {i}");
        }
        assert!(reused(&HardwareProfile::default(), "quick").is_none());
        // A busy machine is not measured again each time; the doubt goes with the values.
        let mut doubted = old.clone();
        doubted.probe.as_mut().unwrap().uncertain = vec![Uncertain { field: "memory".into(), reason: crate::BUSY.into() }];
        assert_eq!(reused(&doubted, "quick").unwrap().probe.unwrap().uncertain.len(), 1);
    }

    #[test]
    fn the_saved_file_is_private_and_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("koval_saved_{}", std::process::id()));
        let path = dir.join("koval").join("probe.json");
        store(&path, &profile("quick")).unwrap();
        store(&path, &profile("full")).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(load(&path).unwrap().probe.unwrap().level, "full");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
        assert!(load(&path).is_none());
    }
}
