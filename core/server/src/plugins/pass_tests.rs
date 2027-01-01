//! Builds that get SWARog from the plugin `swarog`; see `build_tests.rs`.

use super::*;
use crate::swarog::{test_images, Compiler, PluginIdentity};
use koval_plugin_format::manifest::PluginKind;

const AVX2: &str = "__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");";
const ON: &str = "[swarog]\nenable = true\n";

impl Builds {
    /// The plugin with this disk, authorized. The C image of the server has the
    /// compiler that it was made for.
    pub(super) fn with_pass(&self, disk: Vec<u8>, version: &str, change: impl FnOnce(&mut Value)) -> String {
        test_images::compiled_by(&self.w.dir.join("rootfs-c"), Compiler::Clang { llvm: "19.1.7".into() });
        let (data, digest) = package_of("swarog", version, &pairs()[0], Some(disk), |m| {
            m["files"].as_array_mut().unwrap().insert(1, json!({"path": "data/passes.json", "role": "data"}));
            change(m);
        });
        let name = format!("swarog-{version}.kovalplugin");
        self.w.put(&name, &data);
        assert_eq!(self.w.import(&name).unwrap(), digest);
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        digest
    }

    fn c_project(&mut self, toml: &str, makefile: &str) {
        self.url = remote(&self.w.dir.join(uuid::Uuid::new_v4().to_string()), &[("Makefile", makefile), ("koval.toml", toml)]).0;
    }

    fn has_disk(&self, n: usize) -> bool {
        self.w.dir.join(format!("pass{n}")).exists()
    }

    fn swarog(&self, id: &str) -> Value {
        let (_, status) = self.ask("GET", &format!("/build/{id}/status"));
        serde_json::from_str::<Value>(&status).unwrap()["build_metadata"]["swarog"].clone()
    }

    /// The job ends before any VM, and says so.
    #[track_caller]
    fn cannot(&self, words: &str) {
        let before = self.booted().len();
        let d = self.run();
        assert!(d.status == "failed" && d.error.contains(words), "{} {}", d.status, d.error);
        assert_eq!(self.booted().len(), before);
    }
}

fn sectors(text: &str) -> Vec<u8> {
    let mut disk = text.as_bytes().to_vec();
    disk.resize(1024, 0);
    disk
}

#[test]
fn a_build_with_swarog_gets_the_disk_of_the_plugin() {
    let mut b = builds();
    b.c_project(ON, "all:\n");
    test_images::plain(&b.w.dir.join("rootfs-c"));
    b.cannot("no authorized plugin swarog is for this language, and the build image holds none");
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    let plan = b.plan().1;
    assert_eq!((&plan["plugins"][0]["digest"], &plan["swarog"]["plugin"]), (&json!(digest), &json!("9.9 (of the plugin, LLVM 19.1.7)")), "{plan}");
    let id = b.builds();
    assert_eq!(std::fs::read(b.w.dir.join("pass1")).unwrap(), sectors("the pass"));
    assert_eq!((control(&b, 1, "pass").unwrap().as_str(), b.plugins_of(&id)), ("llvm-19", vec![digest.clone()]));
    let drives: Vec<String> = std::fs::read_to_string(b.w.dir.join("drives1")).unwrap().lines().map(|l| l.split('"').nth(3).unwrap().to_string()).collect();
    assert_eq!(drives, ["rootfs", "ctl", "input", "output", "pass"]);
    let r = b.swarog(&id);
    assert_eq!((&r["package"]["digest"], &r["plugin"]["commit"]), (&json!(digest), &json!("of the plugin")), "{r}");
    // It covers the SWARog that the image has.
    test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity { commit: "of the image".into(), ..Default::default() });
    assert_eq!(b.plan().1["cache"]["status"], "hit");
    // Another version is another key.
    let next = b.with_pass(sectors("the next"), "0.1.1", |_| {});
    let id = b.builds();
    assert_eq!((std::fs::read(b.w.dir.join("pass2")).unwrap(), b.plugins_of(&id)), (sectors("the next"), vec![next.clone()]));
    // A block meets it. Off or blocked, the image's does not step in.
    b.w.act(REMOVE, &next, block()).unwrap();
    assert_eq!(b.ask("GET", &format!("/build/{id}/binary")).0, StatusCode::CONFLICT);
    b.cannot("SWARog cannot be applied: the plugin swarog 0.1.1 is blocked on this server");
    // Removed, both of them: the image's again, and the act says so.
    let removed = |digest: &str| {
        let act = acts::form(REMOVE, digest, &json!({"do": "remove"})).unwrap();
        let seen = b.w.look(&act).unwrap();
        b.w.apply(&act, &seen).unwrap();
        english(&seen)
    };
    assert!(removed(&next).contains("Afterwards builds with SWARog use the one of the build images"));
    assert!(!removed(&digest).contains("Afterwards"), "the update had replaced it");
    let id = b.builds();
    assert!(!b.has_disk(3) && b.plugins_of(&id).is_empty());
    let r = b.swarog(&id);
    assert!(r.get("package").is_none() && r["plugin"]["commit"] == "of the image", "{r}");
}

/// A program that needed no SWARog is no result of the plugin.
#[test]
fn only_a_result_with_swarog_is_one_of_the_plugin() {
    let mut b = builds_of(&["", AVX2, ""]);
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    let clean = b.builds();
    let hit = b.builds();
    assert_eq!((b.booted().len(), b.has_disk(1)), (1, false));
    assert!(control(&b, 1, "pass").is_none() && b.swarog(&clean).get("package").is_none());
    // The second VM gives back what lacks AVX2, the third is the rebuild.
    b.c_project("", "all:\n\ttrue\n");
    let rebuilt = b.builds();
    assert_eq!((b.booted().len(), b.has_disk(2), b.has_disk(3)), (3, false, true));
    assert_eq!(b.swarog(&rebuilt)["applied"], true);
    let again = b.builds();
    assert_eq!(b.booted().len(), 3);
    for (id, plugins) in [(&clean, vec![]), (&hit, vec![]), (&rebuilt, vec![digest.clone()]), (&again, vec![digest.clone()])] {
        assert_eq!(b.plugins_of(id), plugins);
    }
    // What the job had from elsewhere stays.
    b.c_project("", "all:\n\tfalse || true\n");
    std::fs::copy(b.w.dir.join("1.tar"), b.w.dir.join("4.tar")).unwrap();
    let job = b.add("standard");
    locked(&b.w.conn).execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [&job.id, &digest]).unwrap();
    let d = b.run_job(job, b.config.clone());
    assert_eq!((d.status.as_str(), b.plugins_of(&d.id)), ("done", vec![digest.clone()]), "{}", d.error);
    // A block takes away what was made with it, and nothing else.
    b.w.act(REMOVE, &digest, block()).unwrap();
    for (id, status) in [(&clean, StatusCode::OK), (&hit, StatusCode::OK), (&rebuilt, StatusCode::CONFLICT), (&again, StatusCode::CONFLICT)] {
        assert_eq!(b.ask("GET", &format!("/build/{id}/binary")).0, status);
    }
}

impl Builds {
    /// A build in which `change` happens while its VM number `vm` runs, which would
    /// take long.
    fn while_it_runs(&self, vm: usize, change: impl FnOnce(&str)) -> Done {
        std::fs::write(self.w.dir.join(format!("slow{vm}")), "").unwrap();
        let job = self.add("standard");
        let id = job.id.clone();
        let (conn, artifacts, config) = (self.w.conn.clone(), self.w.dir.join("artifacts"), self.config.clone());
        let build = std::thread::spawn(move || crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(config)).map_err(|e| e.to_string()));
        let started = std::time::Instant::now();
        while self.booted().len() < vm {
            assert!(started.elapsed().as_secs() < 60, "VM {vm} never started");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        change(&id);
        build.join().unwrap().unwrap();
        assert!(started.elapsed().as_secs() < 90, "it ran to its end");
        self.done(id)
    }
}

/// A block ends a job that may use the pass, in its first VM and in the rebuild;
/// what was switched off is still used by the job that began.
#[test]
fn a_block_stops_a_running_build_with_swarog() {
    for vm in [1, 2] {
        let b = builds_of(&[AVX2, ""]);
        let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
        let d = b.while_it_runs(vm, |id| {
            let after = b.w.act(REMOVE, &digest, block()).unwrap();
            assert_eq!(after.at_once, [id.to_string()], "VM {vm}");
            acts::stop_jobs(&locked(&b.w.conn), &after.at_once).unwrap();
        });
        assert_eq!((d.status.as_str(), d.error.as_str(), b.booted().len()), ("cancelled", acts::BLOCKED, vm));
        assert!(!b.w.dir.join(format!("artifacts/{}.tar.gz", d.id)).exists());
    }
}

#[test]
fn a_job_that_began_keeps_the_pass_that_is_switched_off() {
    let b = builds_of(&[AVX2, ""]);
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    let hold = b.w.dir.join("hold");
    std::fs::write(&hold, "").unwrap();
    let job = b.add("standard");
    let id = job.id.clone();
    let (conn, artifacts, config) = (b.w.conn.clone(), b.w.dir.join("artifacts"), b.config.clone());
    let build = std::thread::spawn(move || crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(config)).map_err(|e| e.to_string()));
    let started = std::time::Instant::now();
    while b.booted().is_empty() {
        assert!(started.elapsed().as_secs() < 60, "the VM never started");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    std::fs::remove_file(hold).unwrap();
    build.join().unwrap().unwrap();
    assert_eq!((b.done(id.clone()).status.as_str(), b.has_disk(1), b.has_disk(2), b.plugins_of(&id)), ("done", false, true, vec![digest]));
}

/// A PGO job is built with SWARog when the project asks for it, and one that is
/// made from its profile is a result of the plugin too.
#[test]
fn a_profile_carries_the_pass_on() {
    let mut b = builds();
    test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity::default());
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    b.c_project(ON, "all:\n");
    let first = b.run_as("pgo_instrument", b.config.clone());
    assert_eq!((first.status.as_str(), b.has_disk(1), b.plugins_of(&first.id)), ("done", true, vec![digest.clone()]), "{}", first.error);
    let profile = b.w.dir.join("merged.profdata");
    std::fs::write(&profile, "a profile").unwrap();
    b.merged(&first.id, &profile);
    let optimized = |b: &Builds| {
        let mut job = b.add("pgo_optimize");
        job.pgo_source_job_id = Some(first.id.clone());
        // As the route does.
        crate::plugins::run::take_from_job(&locked(&b.w.conn), &first.id, &job.id).unwrap();
        b.run_job(job, b.config.clone())
    };
    let second = optimized(&b);
    assert_eq!((second.status.as_str(), b.has_disk(2), b.plugins_of(&second.id)), ("done", true, vec![digest.clone()]), "{}", second.error);
    // From this profile, though without SWARog itself.
    b.c_project("[swarog]\nenable = false\n", "all:\n");
    let third = optimized(&b);
    assert_eq!((third.status.as_str(), b.has_disk(3), b.plugins_of(&third.id)), ("done", false, vec![digest.clone()]), "{}", third.error);
    b.w.act(REMOVE, &digest, block()).unwrap();
    for d in [&first, &second, &third] {
        assert_eq!(b.ask("GET", &format!("/build/{}/binary", d.id)).0, StatusCode::CONFLICT);
    }
}

/// The statement names the plugin of a result that was built with SWARog, and of
/// no other.
#[test]
fn the_signed_statement_names_the_pass() {
    let Some(keys) = with_keys("pass::the_signed_statement_names_the_pass") else { return };
    let mut b = builds();
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    let clean = b.builds();
    assert!(!b.statement(&clean).contains("plugin:swarog") && !b.statement(&clean).contains(&digest) && !b.statement(&clean).contains(&digest[7..]), "{}", b.statement(&clean));
    b.c_project(ON, "all:\n");
    for id in [b.builds(), b.builds()] {
        let statement = b.statement(&id);
        let all: Value = serde_json::from_str(&statement).unwrap();
        let want = json!({"name": "plugin:swarog", "annotations": {"version": "0.1.0"}, "digest": {"sha384": digest[7..]}});
        assert!(all["predicate"]["buildDefinition"]["resolvedDependencies"].as_array().unwrap().contains(&want), "{statement}");
        assert!(statement.contains(&format!("\"package\":{{\"digest\":\"{digest}\"")), "{statement}");
    }
    std::fs::write(keys.join("looked"), "").unwrap();
}

/// Whatever is wrong with the plugin, builds that need no SWARog go on, and one
/// that needs it says what is wrong.
#[test]
fn what_is_wrong_with_the_pass_stops_only_what_needs_it() {
    type Break = fn(&Builds, &str);
    let changed: Break = |b, digest| {
        let m = acts::readable(&locked(&b.w.conn), digest).unwrap().unwrap();
        std::fs::write(b.w.files(digest).join(m.files.iter().position(|f| f.path == "data/passes.json").unwrap().to_string()), "{}").unwrap();
    };
    // The key alone, as when the block that follows it did not get so far.
    let revoked: Break = |b, digest| {
        b.w.publisher("replace_publisher", &pairs()[1].file("koval-project", 2, "active")).unwrap();
        locked(&b.w.conn).execute("UPDATE plugins SET state = 'enabled' WHERE digest = ?1", [digest]).unwrap();
    };
    for (what, broken, words) in [("files", changed, "not the ones that were authorized"), ("key", revoked, "cannot be used: signed with a revoked key")] {
        for toml in ["[swarog]\nenable = false\n", "[swarog]\nenable = \"scan\"\n", ""] {
            let mut b = builds();
            test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity::default());
            let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
            b.c_project(toml, "all:\n");
            broken(&b, &digest);
            let id = b.builds();
            assert!(!b.has_disk(1) && b.plugins_of(&id).is_empty(), "{what} {toml}");
        }
        let mut b = builds();
        test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity::default());
        let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
        b.c_project(ON, "all:\n");
        broken(&b, &digest);
        b.cannot(words);
    }
    // An image that does not say which compiler it has.
    let mut b = builds();
    test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity::default());
    b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    test_images::silent(&b.w.dir.join("rootfs-c"));
    b.builds();
    b.c_project(ON, "all:\n");
    b.cannot("the server cannot read which compiler its build image has");
}

/// A Rust project that is only scanned is told the true reason why SWARog cannot
/// help, by the plan and by the result.
#[test]
fn the_advice_names_the_plugin_that_is_off() {
    if no_bwrap() {
        return;
    }
    let mut b = builds_of(&[AVX2]);
    b.url = remote(&b.w.dir.join("rust"), &[("Cargo.toml", "[package]\nname = \"prog\"\nversion = \"0.1.0\"\n"), ("Cargo.lock", "version = 3\n\n[[package]]\nname = \"prog\"\nversion = \"0.1.0\"\n"), ("src/main.rs", "fn main() {}\n")]).0;
    test_images::serve(&b.w.dir.join("rootfs"), PluginIdentity::default());
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    b.w.act(REMOVE, &digest, block()).unwrap();
    let why = "the plugin swarog 0.1.0 is blocked on this server";
    let plan = b.plan().1;
    assert!(plan["swarog"]["reason"].as_str().unwrap().contains(why), "{plan}");
    let id = b.builds();
    let hint = b.swarog(&id)["hint"].clone();
    assert!(hint["reasons"] == json!(["swarog_plugin_stopped", "outside_rust_code"]) && hint["plugin_stopped"].as_str().unwrap().starts_with(why), "{hint}");
}

/// A language that the plugin does not name keeps the SWARog of its image, also
/// when the plugin is off.
#[test]
fn a_plugin_for_another_language_changes_nothing_when_it_is_off() {
    let mut b = builds();
    test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity { commit: "of the image".into(), ..Default::default() });
    let digest = b.with_pass(sectors("x"), "0.1.0", |m| m["permissions"].as_array_mut().unwrap().retain(|p| p["name"] != "change.build:c"));
    b.w.act(REMOVE, &digest, block()).unwrap();
    b.c_project(ON, "all:\n");
    assert_eq!(b.swarog(&b.builds())["plugin"]["commit"], "of the image");
}

/// Switched off, builds that need no SWARog go on; one that does says why not.
#[test]
fn a_plugin_that_is_off_stops_only_what_needs_it() {
    let mut b = builds_of(&["", AVX2]);
    test_images::serve(&b.w.dir.join("rootfs-c"), PluginIdentity::default());
    let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    b.builds();
    b.c_project("", "all:\n\ttrue\n");
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("the plugin swarog 0.1.0 is switched off on this server"), "{} {}", d.status, d.error);
    assert_eq!(b.booted().len(), 2, "no second build");
}

#[test]
fn a_pass_that_does_not_fit_is_not_used() {
    type Change = fn(&mut Value);
    let of_image = |commit: &str| PluginIdentity { commit: commit.into(), ..Default::default() };
    for (words, disk, change) in [
        ("has no pass for LLVM 19", sectors("x"), (|m| m["provides"].as_array_mut().unwrap().retain(|h| h["llvm"] != "19")) as Change),
        ("does not read hardware profiles of version 0", sectors("x"), |m| m["hardware_profile_versions"] = json!(["7"])),
        ("has 2 disks", sectors("x"), |m| m["files"].as_array_mut().unwrap().push(json!({"path": "second.squashfs", "role": "drive"}))),
        ("has no data/passes.json", sectors("x"), |m| drop(m["files"].as_array_mut().unwrap().remove(1))),
        ("cannot be a disk: 1000 bytes", vec![1; 1000], |_| {}),
    ] {
        let mut b = builds();
        test_images::serve(&b.w.dir.join("rootfs-c"), of_image("of the image"));
        b.with_pass(disk, "0.1.0", change);
        b.c_project(ON, "all:\n");
        b.cannot(words);
    }
    // Made for another compiler than that of the image, though the number is the same.
    let mut b = builds();
    b.with_pass(sectors("x"), "0.1.0", |_| {});
    test_images::compiled_by(&b.w.dir.join("rootfs-c"), Compiler::Clang { llvm: "19.1.6".into() });
    b.c_project(ON, "all:\n");
    b.cannot("the plugin swarog 0.1.0 was made for LLVM 19.1.7, and the build image has LLVM 19.1.6");
    // Not asked for by this language: that of the image, as before.
    let mut b = builds();
    test_images::serve(&b.w.dir.join("rootfs-c"), of_image("of the image"));
    b.with_pass(sectors("x"), "0.1.0", |m| m["permissions"].as_array_mut().unwrap().retain(|p| p["name"] != "change.build:c"));
    b.c_project(ON, "all:\n");
    let id = b.builds();
    assert!(!b.has_disk(1) && b.plugins_of(&id).is_empty() && b.swarog(&id)["plugin"]["commit"] == "of the image");
}

/// Files in the store that are not the authorized ones: no build, and off.
#[test]
fn a_changed_file_of_the_pass_switches_it_off() {
    for path in ["data/passes.json", "pass.squashfs"] {
        let mut b = builds();
        let digest = b.with_pass(sectors("the pass"), "0.1.0", |_| {});
        let m = acts::readable(&locked(&b.w.conn), &digest).unwrap().unwrap();
        assert_eq!(m.kind, PluginKind::CompilerPass);
        let file = b.w.files(&digest).join(m.files.iter().position(|f| f.path == path).unwrap().to_string());
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[5] ^= 1;
        std::fs::write(&file, bytes).unwrap();
        b.c_project(ON, "all:\n");
        let d = b.run();
        assert!(d.status == "failed" && d.error.contains("not the ones that were authorized"), "{path}: {} {}", d.status, d.error);
        assert_eq!((b.booted().len(), b.w.state(&digest)), (0, Some(State::Disabled)), "{path}");
        b.cannot("is switched off on this server");
    }
}

pub(super) fn squashfs(tree: &Path, image: &Path) -> Vec<u8> {
    assert!(Command::new("mksquashfs").args([tree, image]).args(["-all-root", "-noappend", "-no-progress", "-quiet"]).status().unwrap().success());
    std::fs::read(image).unwrap()
}

/// Not SWARog, but told apart from every one: its compiler says who it is.
pub(super) fn a_pass_told_apart(tree: &Path) {
    for (folder, driver) in [("swarog/bin", "clang-19"), ("i686", "clang-19 --target=i686-linux-gnu --sysroot=/usr/lib/koval/i686/sysroot")] {
        let folder = tree.join("llvm-19").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["cc", "c++"] {
            std::fs::write(folder.join(name), format!("#!/bin/sh\necho \"THE PLUGIN'S $0\" >&2\nexec {driver} \"$@\"\n")).unwrap();
        }
    }
    std::fs::write(tree.join("llvm-19/swarog/SWARogLower-llvm19.so"), "no pass").unwrap();
    assert!(Command::new("chmod").args(["-R", "a+rx"]).arg(tree).status().unwrap().success());
}

/// In a real microVM the files of the plugin stand in the place of the image's,
/// cannot be changed, and a disk that is no disk stops the build before anything
/// of the project runs. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS_C=<a C image, with SWARog or without>
#[test]
fn a_real_vm_has_the_disk_of_the_pass() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    b.config.kernel = from_env("KOVAL_FC_KERNEL");
    b.config.firecracker = from_env("KOVAL_FC_BIN");
    b.config.rootfs_c = Some(from_env("KOVAL_FC_ROOTFS_C"));
    let tree = b.w.dir.join("tree");
    a_pass_told_apart(&tree);
    b.with_pass(squashfs(&tree, &b.w.dir.join("made.squashfs")), "0.1.0", |_| {});
    let at = "/usr/lib/koval/swarog";
    let makefile = format!("all: prog\n\t@echo PROJECT RUNS\nprog.c:\n\t! touch {at}/new\n\tmount -o remount,rw,bind {at} || true\n\t! touch {at}/new\n\t! rm {at}/bin/cc\n\t! sh -c 'echo x > /dev/vde' && sync\n\techo 'int main(void) {{ return 42; }}' > prog.c\n");
    b.c_project(ON, &makefile);
    let id = b.builds();
    assert_eq!(Command::new(b.unpacked(&id, "prog")).status().unwrap().code(), Some(42));
    let log = b.ask("GET", &format!("/build/{id}/log")).1;
    assert!(log.contains("THE PLUGIN'S /usr/lib/koval/swarog/bin/cc") && log.contains("Read-only file system"), "{log}");
    // The compilers of a 32-bit build too.
    let mut job = b.add("standard");
    job.target = Some("i686-unknown-linux-gnu".into());
    let d = b.run_job(job, b.config.clone());
    assert_eq!(d.status, "done", "{}", d.error);
    let log = b.ask("GET", &format!("/build/{}/log", d.id)).1;
    assert!(log.contains("THE PLUGIN'S /usr/lib/koval/i686/swarog/cc"), "{log}");
    // Whole sectors without a file system, and one without the folder for this LLVM.
    std::fs::rename(tree.join("llvm-19"), tree.join("llvm-18")).unwrap();
    let other = squashfs(&tree, &b.w.dir.join("other.squashfs"));
    for (disk, version) in [(vec![7; 4096], "0.1.1"), (other, "0.1.2")] {
        b.with_pass(disk, version, |_| {});
        b.c_project(ON, &format!("{makefile}# {version}\n"));
        let d = b.run();
        assert!(d.status == "failed" && d.error.contains("the disk of the compiler pass cannot be used"), "{version}: {} {}", d.status, d.error);
        assert!(!d.error.contains("PROJECT RUNS"), "{version}: {}", d.error);
    }
}

/// How a build of the comparison below ends.
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    With,
    Without,
    Fails(&'static str),
}

/// The proof of the package: the same programs, reports, reasons and errors from
/// 1. images that hold SWARog;
/// 2. images WITHOUT it, with the plugin that `plugins/swarog/build.sh` made out
///    of the first;
/// 3. the plugins C and Rust with these plain images, and the plugin SWARog.
///
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=... KOVAL_FC_ROOTFS=... KOVAL_FC_ROOTFS_C=...
/// KOVAL_TEST_PLAIN_ROOTFS=... KOVAL_TEST_PLAIN_ROOTFS_C=... (SWAROG=0, with the program of the
/// plugin: add-program.sh) KOVAL_TEST_SWAROG_PACKAGE=... KOVAL_TEST_SWAROG_PUBLISHER=...
#[test]
fn a_real_vm_gives_the_same_with_the_plugin_as_with_the_image() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") || std::env::var_os("KOVAL_TEST_SWAROG_PACKAGE").is_none() {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 and KOVAL_TEST_SWAROG_PACKAGE to run");
    }
    const PLAIN: [&str; 2] = ["KOVAL_TEST_PLAIN_ROOTFS", "KOVAL_TEST_PLAIN_ROOTFS_C"];
    let holds = |image: &Path| crate::swarog::plugin_identity(image).unwrap().is_some();
    // The plugins of each: rust, c, swarog.
    let servers: [(Builds, [Option<String>; 3]); 3] = [0, 1, 2].map(|n| {
        let mut b = builds();
        b.config.kernel = from_env("KOVAL_FC_KERNEL");
        b.config.firecracker = from_env("KOVAL_FC_BIN");
        if n == 2 {
            let languages = [("rust", PLAIN[0]), ("c", PLAIN[1])].map(|(id, image)| Some(b.real_plugin(id, image, "KOVAL_TEST_NO_PACKAGE")));
            let [rust, c] = languages;
            let swarog = b.import_real("swarog", "KOVAL_TEST_SWAROG").unwrap();
            b.w.act(PLUGIN, &swarog, consent()).unwrap();
            return (b, [rust, c, Some(swarog)]);
        }
        let [rust, c] = if n == 1 { PLAIN } else { ["KOVAL_FC_ROOTFS", "KOVAL_FC_ROOTFS_C"] }.map(from_env);
        assert_eq!((holds(&rust), holds(&c)), (n == 0, n == 0));
        (b.config.rootfs, b.config.rootfs_c) = (rust, Some(c));
        let swarog = (n == 1).then(|| {
            // Without the plugin such a server says that it has no SWARog.
            b.c_project(ON, "all:\n");
            b.cannot("no authorized plugin swarog is for this language, and the build image holds none");
            let digest = b.import_real("swarog", "KOVAL_TEST_SWAROG").unwrap();
            b.w.act(PLUGIN, &digest, consent()).unwrap();
            digest
        });
        (b, [None, None, swarog])
    });

    let vector = "#include <immintrin.h>\n#include <stdio.h>\n__attribute__((target(\"avx2,fma\"))) int main(void) { volatile int s = 3; int o[8]; float f[8];\n\
        __m256i v = _mm256_permutevar8x32_epi32(_mm256_set1_epi32(s), _mm256_set_epi32(1,0,3,2,5,4,7,6)); _mm256_storeu_si256((void *)o, _mm256_mullo_epi32(v, v));\n\
        _mm256_storeu_ps(f, _mm256_fmadd_ps(_mm256_cvtepi32_ps(v), _mm256_set1_ps(0.1f), _mm256_set1_ps(0.3f))); printf(\"%d %a\\n\", o[0] + o[7], f[3]); return 0; }\n";
    let float = "#include <stdio.h>\nint main(void) { volatile float a = 1.1f, b = 3.3f; float s = 0; for (int i = 0; i < 99; i++) s = s * a + b / (i + 1); printf(\"%a\\n\", s); return 0; }\n";
    let half = "void half(float *r, const float *a, const float *b) { _Float16 x = *a, y = *b; x = x * y + x / y; *r = x; }\n";
    let of_half = "#include <stdio.h>\nvoid half(float *, const float *, const float *);\nint main(void) { float a = 1.1f, b = 3.3f, r; half(&r, &a, &b); printf(\"%a\\n\", r); return 0; }\n";
    let refused = "#include <immintrin.h>\n__attribute__((target(\"movdiri\"))) int main(int n, char **v) { unsigned to; _directstoreu_u32(&to, n); return to; }\n";
    let make = "all: prog\nhalf.o: half.c\n\t$(CC) $(CFLAGS) -msse2 -c half.c -o half.o\nprog: main.c $(wildcard extra.s) $(patsubst %.c,%.o,$(wildcard half.c))\n\t$(CC) $(CFLAGS) -o prog $^\n";
    let shifts = ".globl twice\n.text\ntwice: shlx %esi, %edi, %eax\n ret\n.section .note.GNU-stack,\"\",@progbits\n";
    let stays = ".globl twice\n.text\ntwice: vpermd %ymm1, %ymm2, %ymm3\n mov %edi, %eax\n ret\n.section .note.GNU-stack,\"\",@progbits\n";
    let calls = "#include <stdio.h>\nint twice(int, int); int main(void) { printf(\"%d\\n\", twice(3, 2)); return 0; }\n";
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust/avx2-demo");
    let rust: Vec<(&str, String)> = ["Cargo.toml", "Cargo.lock", "src/main.rs", "build.rs", "host-macro/Cargo.toml", "host-macro/src/lib.rs", "kernels/Cargo.toml", "kernels/src/lib.rs"].map(|name| (name, std::fs::read_to_string(fixture.join(name)).unwrap())).into();
    let c = |main: &str, more: &[(&'static str, &str)]| [("Makefile", make), ("main.c", main)].iter().chain(more).map(|(n, t)| (*n, t.to_string())).collect::<Vec<_>>();
    let warn = "[swarog]\nenable = true\non_violation = \"warn\"\n";
    let exact = "[swarog]\nenable = true\non_violation = \"warn\"\nx87 = \"exact\"\n";
    let i686 = Some("i686-unknown-linux-gnu");
    let sse2 = ["fpu", "cmov", "mmx", "fxsr", "sse", "sse2"].map(String::from).to_vec();
    let no_sse2 = sse2[..5].to_vec();
    let ivy = crate::isaguard::fixtures::ivy();
    let cases = [
        ("C", None, &ivy, ON, c(vector, &[]), Ends::With),
        ("C, auto, rebuilt", None, &ivy, "", c(vector, &[]), Ends::With),
        ("C, auto, clean", None, &ivy, "", c(float, &[]), Ends::Without),
        ("C, only scanned", None, &ivy, "[swarog]\nenable = \"scan\"\n", c(vector, &[]), Ends::Without),
        ("C with assembly", None, &ivy, ON, c(calls, &[("extra.s", shifts)]), Ends::With),
        ("C, refused by the pass", None, &ivy, ON, c(refused, &[]), Ends::Fails("KV-B0003")),
        ("C, auto, refused by the pass", None, &ivy, "", c(refused, &[]), Ends::Fails("KV-B0002")),
        ("C, assembly that stays", None, &ivy, ON, c(calls, &[("extra.s", stays)]), Ends::Fails("KV-B0002")),
        ("32-bit C", i686, &sse2, warn, c(vector, &[]), Ends::With),
        ("32-bit C without SSE2", i686, &no_sse2, warn, c(vector, &[]), Ends::With),
        ("half without SSE2", i686, &no_sse2, warn, c(of_half, &[("half.c", half)]), Ends::With),
        ("x87, fast", i686, &no_sse2, warn, c(float, &[]), Ends::With),
        ("x87, exact", i686, &no_sse2, exact, c(float, &[]), Ends::With),
        ("Rust", None, &ivy, ON, rust.clone(), Ends::With),
        ("Rust, only scanned", None, &ivy, "", rust.clone(), Ends::Without),
    ];
    // A test that fails has looked at all of them first.
    let wrong = std::cell::RefCell::new(Vec::<String>::new());
    let check = |good: bool, what: String| {
        if !good {
            eprintln!("DIFFERENT: {what}");
            wrong.borrow_mut().push(what);
        }
    };
    // What a person gets of a job: the files, what they print, what is said of SWARog, the error.
    type Made = (Vec<(String, Vec<u8>)>, String, Value, String);
    let one = |(b, plugins): &(Builds, [Option<String>; 3]), job: crate::queue::Job, what: &str, ends: Ends, is_rust: bool| -> Made {
        let d = b.run_job(job, b.config.clone());
        let mut r = b.swarog(&d.id);
        if let Ends::Fails(code) = ends {
            check(d.status == "failed" && d.error.contains(code), format!("{what}: {} {}", d.status, d.error));
            // A plugin of the language says in its own words that the build failed, with
            // SWARog or without; the rest is the same.
            let own = "C/C++ build failed: the plugin c 0.1.0 says: the build ended with status 2\n";
            check(d.error.contains(own) == (plugins[1].is_some() && d.error.contains("KV-B0003")), format!("{what}: who says it: {}", d.error));
            let error = d.error.replace(own, "C/C++ build with SWARog failed in the sandbox (exit Some(2)):\n");
            return (Vec::new(), String::new(), r, error.replace(&d.id, "JOB"));
        }
        if d.status != "done" {
            check(false, format!("{what}: {} {}", d.status, d.error));
            return (Vec::new(), String::new(), r, d.error);
        }
        let with = ends == Ends::With;
        let [rust, c, swarog] = plugins;
        let mut used: Vec<String> = [if is_rust { rust } else { c }].into_iter().chain(with.then_some(swarog)).flatten().cloned().collect();
        let mut wrote = b.plugins_of(&d.id);
        used.sort();
        wrote.sort();
        check(wrote == used, format!("{what}: written down {wrote:?}, not {used:?}"));
        let package = r.as_object_mut().unwrap().remove("package");
        check(package.as_ref().and_then(|p| p["digest"].as_str()) == swarog.as_deref().filter(|_| with), format!("{what}: package {package:?}"));
        check(r["applied"] == with && (r["guest_report"]["modules"].as_u64().unwrap_or(0) > 0) == with, format!("{what}: applied {r}"));
        b.unpacked(&d.id, "x");
        let dir = b.w.dir.join(format!("unpacked-{}", d.id));
        let entries = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap());
        let mut files: Vec<(String, Vec<u8>)> = entries.map(|e| (e.file_name().into_string().unwrap(), std::fs::read(e.path()).unwrap())).collect();
        // The report inside names the job and the time; the same is compared as `r`.
        files.retain(|(name, _)| name != "koval-swarog.json");
        files.sort();
        assert!(!files.is_empty(), "{what}");
        let ran = Command::new(dir.join(&files[0].0)).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        (files, ran, r, String::new())
    };
    let same = |what: &str, made: &[Made; 3]| {
        eprintln!("SAME? {what}: {:?} bytes, says {:?}, error {:?}, SWARog {}", made[0].0.iter().map(|f| f.1.len()).collect::<Vec<_>>(), made[0].1.trim(), made[0].3, made[0].2);
        for (n, other) in made.iter().enumerate().skip(1) {
            check(made[0].0 == other.0, format!("{what}: other programs on server {n}"));
            let words = |m: &Made| format!("{:?} {} {:?}", m.1, m.2, m.3);
            check(words(&made[0]) == words(other), format!("{what}, server {n}:\n{}\n{}", words(&made[0]), words(other)));
        }
    };
    let mut programs = std::collections::BTreeMap::new();
    for (what, target, flags, toml, files, ends) in cases {
        let mut files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        files.push(("koval.toml", toml));
        let url = remote(&servers[0].0.w.dir.join(what.replace([' ', ','], "-")), &files).0;
        let made = servers.each_ref().map(|server| {
            let mut job = server.0.add("standard");
            job.project = url.clone();
            job.hardware.cpu.flags = flags.clone();
            job.target = target.map(String::from);
            one(server, job, what, ends, what.starts_with("Rust"))
        });
        same(what, &made);
        // What was built with SWARog runs here too, without AVX2.
        check(ends != Ends::With || !made[0].1.is_empty(), format!("{what} printed nothing"));
        programs.insert(what, made[0].0.clone());
    }
    // The setting for x87 did something.
    check(programs["x87, fast"] != programs["x87, exact"], "x87 = \"exact\" changed nothing".into());

    // Profile-guided: the profile of the first server's program serves all, since only the
    // name of the folder for profiles, that of the job, differs in the instrumented ones.
    // Those hold precompiled code of the standard library that SWARog does not reach.
    let mut files: Vec<(&str, &str)> = rust.iter().map(|(n, t)| (*n, t.as_str())).collect();
    files.push(("koval.toml", warn));
    let url = remote(&servers[0].0.w.dir.join("pgo"), &files).0;
    let job = |server: &(Builds, [Option<String>; 3]), kind: &str| {
        let mut job = server.0.add(kind);
        job.project = url.clone();
        job.hardware.cpu.flags = ivy.clone();
        job
    };
    let profile = servers[0].0.w.dir.join("merged.profdata");
    let made = servers.each_ref().map(|server| {
        let b = &server.0;
        let first = job(server, "pgo_instrument");
        let id = first.id.clone();
        one(server, first, "Rust, instrumented", Ends::With, true);
        if !profile.exists() {
            crate::pgo::merge(&b.w.dir.join("artifacts/pgo").join(&id), &profile).unwrap();
        }
        b.merged(&id, &profile);
        let mut second = job(server, "pgo_optimize");
        second.pgo_source_job_id = Some(id);
        one(server, second, "Rust, with a profile", Ends::With, true)
    });
    same("Rust, with a profile", &made);

    // The plan says the same before a build.
    let plans = servers.each_ref().map(|(b, _)| {
        [ON, "", "[swarog]\nenable = \"scan\"\n"].map(|toml| {
            let mut job = b.add("standard");
            job.project = remote(&b.w.dir.join(uuid::Uuid::new_v4().to_string()), &[("Makefile", "all:\n"), ("koval.toml", toml)]).0;
            let build = b.w.dir.join(format!("plan-{}", job.id));
            let context = crate::planning::Context { conn: &b.w.conn, build_dir: &build, artifacts_dir: &b.w.dir, run_project_toolchain: false };
            let config = b.config.clone();
            let plan = crate::planning::plan(&job, crate::planning::checkout(&job, &build).unwrap(), &context, move || Ok(config)).unwrap();
            let cache = crate::plan_report::cache_answer(&job.job_type, plan.cache_key.as_deref(), false);
            serde_json::to_value(crate::plan_report::describe(&job, &plan, &build, cache).unwrap().swarog).unwrap()
        })
    });
    eprintln!("PLANS {}", json!(plans[0]));
    check(plans[0] == plans[1] && plans[0] == plans[2], format!("plans {plans:?}"));
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
