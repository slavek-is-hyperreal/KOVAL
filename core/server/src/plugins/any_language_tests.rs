//! A language with an id that the server does not know, and the order in which
//! languages are asked; see `build_tests.rs`.

use super::*;

/// The example `c` under another id, for projects with these files.
fn as_language(id: &str, files: &[&str], m: &mut Value) {
    // The names of its actions begin with its id.
    *m = serde_json::from_str(&m.to_string().replace("\"c.", &format!("\"{id}."))).unwrap();
    m["id"] = json!(id);
    m["language"]["detect"] = files.iter().map(|f| json!({"file": f})).collect();
}

impl Builds {
    fn waiting_language(&self, id: &str, files: &[&str], change: impl FnOnce(&mut Value)) -> String {
        let (data, digest) = package_with("c", "0.1.0", &pairs()[0], |m| {
            as_language(id, files, m);
            change(m);
        });
        let name = format!("{id}-0.1.0.kovalplugin");
        self.w.put(&name, &data);
        assert_eq!(self.w.import(&name).unwrap(), digest);
        digest
    }

    fn enable_language(&self, id: &str, files: &[&str]) -> String {
        let digest = self.waiting_language(id, files, |_| {});
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        digest
    }

    fn order(&self, ids: &[&str]) {
        self.w.act("policy.write", "policy", json!({"policy": {"languages": ids, "scanners": [], "every_file_scanned": false}})).unwrap();
    }

    fn project(&mut self, files: &[(&str, &str)]) {
        self.url = remote(&self.w.dir, files).0;
    }

    /// The language that builds the project, by the plan.
    #[track_caller]
    fn language(&self) -> String {
        let (status, plan) = self.plan();
        assert_eq!(status, StatusCode::OK, "{plan}");
        plan["backend"].as_str().unwrap().to_string()
    }
}

#[test]
fn a_plugin_brings_a_language_that_the_server_does_not_know() {
    let mut b = builds();
    b.project(&[("BUILD.acme", "x")]);
    let digest = b.waiting_language("acme", &["BUILD.acme"], |_| {});
    b.fails(b.add("standard"), "No supported project found");
    let said = english(&b.w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap());
    assert!(said.contains("builds the projects that have its files and that no other language takes first"), "{said}");
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    let id = b.builds();
    assert_eq!((b.booted(), b.plugins_of(&id), b.language()), (vec![IMAGE.to_string()], vec![digest.clone()], "acme".to_string()));
    let asked: Build = serde_json::from_str(&control(&b, 1, "request.json").unwrap()).unwrap();
    assert_eq!(asked.detected, "BUILD.acme");
    assert_eq!(b.plan().1["cache"]["status"], "hit");
    // Switched off: its own projects stop, and those of C go on.
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    let d = b.run();
    assert!(d.error.starts_with(CODE) && d.error.contains("acme 0.1.0 that builds this language is switched off") && !d.error.contains("own image"), "{}", d.error);
    let acme = std::mem::replace(&mut b.url, remote(&b.w.dir, &[("Makefile", "all:\n")]).0);
    b.builds();
    assert_eq!(b.booted()[1..], ["c image"]);
    // Removed, nobody knows such a project any more, and the act says so.
    let act = acts::form(REMOVE, &digest, &json!({"do": "remove"})).unwrap();
    let seen = b.w.look(&act).unwrap();
    assert!(english(&seen).contains("Afterwards nothing here builds acme"));
    b.w.apply(&act, &seen).unwrap();
    b.url = acme;
    b.fails(b.add("standard"), "No supported project found");
}

/// A new plugin takes nothing from the languages that are there, until the
/// policy names it.
#[test]
fn the_policy_says_which_language_is_asked_first() {
    let mut b = builds();
    b.enable_language("acme", &["Makefile", "Cargo.toml"]);
    b.enable_language("zeta", &["Makefile", "BUILD.x"]);
    assert_eq!(b.language(), "c");
    b.order(&["zeta"]);
    assert_eq!(b.language(), "zeta");
    b.order(&["acme", "zeta"]);
    assert_eq!(b.language(), "acme");
    b.project(&[("BUILD.x", "")]);
    assert_eq!(b.language(), "zeta");
    let rust = [("Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.1.0\"\n"), ("Cargo.lock", "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n"), ("src/main.rs", "fn main() {}\n"), ("Makefile", "all:\n")];
    b.project(&rust);
    assert_eq!(b.language(), "acme");
    // C before Rust: a Rust project with a Makefile stays one.
    b.w.enabled("c", "0.1.0");
    b.order(&["c"]);
    assert_eq!(b.language(), "rust");
}

/// Flags and dependencies come in the ways that the server has.
#[test]
fn a_language_that_wants_other_ways_is_refused() {
    let mut b = builds();
    b.project(&[("BUILD.acme", "x")]);
    let digest = b.waiting_language("acme", &["BUILD.acme"], |m| m["language"]["fetch"] = json!("cargo"));
    let said = english(&b.w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap());
    assert!(said.contains("uses no such plugin in builds yet"), "{said}");
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    b.refuses("in another way");
}

/// `plugins/example` in a real microVM: its language is in no line of the
/// server. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS_C=<a C image>, to which the program is added here, or
/// KOVAL_TEST_EXAMPLE_PACKAGE and KOVAL_TEST_EXAMPLE_PUBLISHER.
#[test]
fn a_real_vm_builds_a_language_that_the_server_does_not_know() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    let digest = if std::env::var_os("KOVAL_TEST_EXAMPLE_PACKAGE").is_some() {
        b.real_plugin("example", "KOVAL_FC_ROOTFS_C", "KOVAL_TEST_EXAMPLE")
    } else {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/example");
        let (image, tree) = (b.w.dir.join("example.squashfs"), b.w.dir.join("example-tree"));
        std::fs::copy(from_env("KOVAL_FC_ROOTFS_C"), &image).unwrap();
        std::fs::create_dir_all(tree.join("example")).unwrap();
        std::fs::copy(folder.join("plugin"), tree.join("example/plugin")).unwrap();
        assert!(Command::new("mksquashfs").args([&tree, &image]).args(["-all-root", "-no-progress", "-quiet"]).status().unwrap().success());
        let theirs: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("manifest.json")).unwrap()).unwrap();
        let (data, digest) = package_of("c", "0.1.0", &pairs()[0], Some(std::fs::read(&image).unwrap()), |m| {
            for field in ["id", "name", "summary", "language", "resources", "api", "function"] {
                m[field] = theirs[field].clone();
            }
            m["entry"] = json!("/example/plugin");
        });
        b.w.put("example-0.1.0.kovalplugin", &data);
        drop(data);
        assert_eq!(b.w.import("example-0.1.0.kovalplugin").unwrap(), digest);
        b.w.act(PLUGIN, &digest, consent()).unwrap();
        b.config.kernel = from_env("KOVAL_FC_KERNEL");
        b.config.firecracker = from_env("KOVAL_FC_BIN");
        digest
    };
    b.project(&[("program.notes", "first \"line\" %d \\\nzażółć")]);
    let id = b.builds();
    assert_eq!((b.plugins_of(&id), b.language()), (vec![digest], "example".to_string()));
    let said = Command::new(b.unpacked(&id, "notes")).output().unwrap().stdout;
    assert_eq!(String::from_utf8(said).unwrap(), "first \"line\" %d \\\nzażółć\n");
    let log = b.ask("GET", &format!("/build/{id}/log")).1;
    assert!(log.contains("+ gcc ") && log.contains("-mtune=generic"), "{log}");
}
