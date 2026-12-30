//! Builds of Rust projects by a plugin; see `build_tests.rs`. The server
//! fetches the crates before it starts a machine, so these need bwrap and cargo.

use super::*;

const MANIFEST: &str = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const LOCK: &str = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
const PROJECT: [(&str, &str); 3] = [("Cargo.toml", MANIFEST), ("Cargo.lock", LOCK), ("src/main.rs", "fn main() { println!(\"from a plugin\"); }\n")];

/// [`builds_of`] with a Rust project.
fn rust_of(programs: &[&str], more: &[(&str, &str)]) -> Builds {
    let mut b = builds_of(programs);
    b.url = rust_url(&b, more);
    b
}

fn rust_url(b: &Builds, more: &[(&str, &str)]) -> String {
    let changed = |name: &str| more.iter().any(|(n, _)| *n == name);
    let files: Vec<(&str, &str)> = PROJECT.into_iter().filter(|(n, _)| !changed(n)).chain(more.iter().copied()).collect();
    remote(&b.w.dir, &files).0
}

/// Entry `n` of the control disks as the request it holds.
fn asked(b: &Builds, n: usize) -> Build {
    serde_json::from_str(&control(b, n, "request.json").unwrap()).unwrap()
}

impl Builds {
    /// The plugin `rust` in this version, with a changed manifest.
    fn enable_rust(&self, version: &str, change: impl FnOnce(&mut Value)) -> String {
        let (data, digest) = package_with("rust", version, &pairs()[0], change);
        let name = format!("rust-{version}.kovalplugin");
        self.w.put(&name, &data);
        self.w.import(&name).unwrap();
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        digest
    }
}

#[test]
fn the_program_of_the_plugin_rust_gets_the_request() {
    if no_bwrap() {
        return;
    }
    let b = rust_of(&[""], &[("koval.toml", "[[rules]]\nmin_cores = 1\nfeatures = [\"fast\"]\n")]);
    let job = |change: fn(&mut crate::queue::Job)| {
        let mut job = b.add("standard");
        job.hardware.cpu.core_count = 4;
        change(&mut job);
        let d = b.run_job(job, b.config.clone());
        assert_eq!(d.status, "done", "{}", d.error);
        d.id
    };
    // Without a plugin the server's own script builds, in its own image.
    job(|_| {});
    assert_eq!((b.booted(), control(&b, 1, "cmd").unwrap()), (vec!["rust image".to_string()], "exec /bin/bash /run/ctl/build.sh".to_string()));
    assert!(control(&b, 1, "build.sh").unwrap().contains("cargo") && control(&b, 1, "request.json").is_none());
    let digest = b.w.enabled("rust", "0.1.0");
    let id = job(|_| {});
    assert_eq!((b.booted()[1..].to_vec(), b.plugins_of(&id)), (vec![IMAGE.to_string()], vec![digest]));
    assert_eq!(control(&b, 2, "cmd").unwrap(), "exec /koval/plugin build");
    for own in ["build.sh", "args", "env", "collect"] {
        assert_eq!(control(&b, 2, own), None, "{own}");
    }
    let said = asked(&b, 2);
    assert_eq!((said.detected.as_str(), said.fetched.as_deref(), said.target.as_deref()), ("Cargo.toml", Some("/run/in/vendor"), None));
    assert_eq!((said.return_only.as_deref(), said.workspace, said.features), (Some("fx"), false, vec!["fast".to_string()]));
    assert!(said.env["RUSTFLAGS"].contains("target-feature") && said.env.contains_key("SOURCE_DATE_EPOCH"), "{:?}", said.env);
    job(|j| {
        j.package = Some("fx".into());
        j.target = Some("i686-unknown-linux-gnu".into());
    });
    let said = asked(&b, 3);
    assert_eq!((said.package.as_deref(), said.target.as_deref()), (Some("fx"), Some("i686-unknown-linux-musl")));
    // The same again is answered from the cache.
    job(|_| {});
    assert_eq!(b.booted().len(), 3);
}

/// SWARog's settings lie where the project's build scripts cannot change them,
/// and cargo gets a target, by which the wrapper knows the crates of the program.
#[test]
fn swarog_in_a_rust_build_by_the_plugin() {
    if no_bwrap() {
        return;
    }
    let b = rust_of(&[""], &[("koval.toml", "[swarog]\nenable = true\n")]);
    let digest = b.w.enabled("rust", "0.1.0");
    crate::swarog::test_images::serve(&b.image_of(&digest), crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() });
    b.builds();
    let said = asked(&b, 1);
    assert_eq!((said.env["KOVAL_SWAROG"].as_str(), said.target.as_deref()), ("1", Some("x86_64-unknown-linux-gnu")));
    let env = control(&b, 1, "env").unwrap();
    for (k, v) in &said.env {
        assert!(env.split('\0').any(|line| line == format!("{k}={v}")), "{k}");
    }
}

/// Switched off, it stops the projects that are written in Rust, and no others.
#[test]
fn a_stopped_rust_plugin_stops_rust_only() {
    if no_bwrap() {
        return;
    }
    let mut b = rust_of(&[""], &[]);
    let digest = b.w.enabled("rust", "0.1.0");
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    b.refuses("the plugin rust 0.1.0 that builds this language is switched off");
    let rust = std::mem::replace(&mut b.url, remote(&b.w.dir, &[("Makefile", "all:\n")]).0);
    b.builds();
    assert_eq!(b.booted(), ["c image"]);
    // Removed: the server's own image and script again.
    b.url = rust;
    b.w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    b.builds();
    assert_eq!(b.booted(), ["c image", "rust image"]);
    assert_eq!(control(&b, 2, "cmd").unwrap(), "exec /bin/bash /run/ctl/build.sh");
}

/// A server without a Rust image of its own, before, with and after the plugin.
#[test]
fn the_plugin_rust_alone_is_enough() {
    if no_bwrap() {
        return;
    }
    let mut b = rust_of(&[""], &[]);
    b.config.rootfs = PathBuf::new();
    b.fails(b.add("standard"), "set KOVAL_FC_ROOTFS");
    let digest = b.w.enabled("rust", "0.1.0");
    b.builds();
    assert_eq!(b.booted(), [IMAGE]);
    b.w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    b.fails(b.add("standard"), "set KOVAL_FC_ROOTFS");
}

#[test]
fn the_manifest_of_rust_says_what_it_can_do() {
    let b = rust_of(&[""], &[]);
    b.enable_rust("0.1.0", |m| {
        m["language"]["targets"] = json!(["x86_64-unknown-linux-gnu"]);
        m["language"].as_object_mut().unwrap().remove("pgo");
    });
    let mut job = b.add("standard");
    job.target = Some("aarch64-unknown-linux-gnu".into());
    b.fails(job, "builds for x86_64-unknown-linux-gnu only, not aarch64-unknown-linux-gnu");
    b.fails(b.add("pgo_instrument"), "no profile-guided builds");
    // Clang's flags are not those of rustc.
    b.enable_rust("0.1.1", |m| m["language"]["pgo"] = json!("clang"));
    b.fails(b.add("pgo_instrument"), "no profile-guided builds");
    assert!(b.booted().is_empty());
}

/// Another plugin that builds Cargo projects, once the policy names it first.
#[test]
fn a_cargo_language_with_another_id() {
    if no_bwrap() {
        return;
    }
    let b = rust_of(&[""], &[]);
    let enable = |version: &str, change: fn(&mut Value)| {
        let (data, digest) = package_with("rust", version, &pairs()[0], |m| {
            *m = serde_json::from_str(&m.to_string().replace("\"rust.", "\"acme.")).unwrap();
            m["id"] = json!("acme");
            change(m);
        });
        let name = format!("acme-{version}.kovalplugin");
        b.w.put(&name, &data);
        b.w.import(&name).unwrap();
        b.w.act(PLUGIN, &digest, consent()).unwrap();
        digest
    };
    let digest = enable("0.1.0", |_| {});
    let id = b.builds();
    assert_eq!((b.booted(), b.plugins_of(&id).len()), (vec!["rust image".to_string()], 0));
    b.w.act("policy.write", "policy", json!({"policy": {"languages": ["acme"], "scanners": [], "every_file_scanned": false}})).unwrap();
    let id = b.builds();
    assert_eq!((b.booted()[1..].to_vec(), b.plugins_of(&id)), (vec![IMAGE.to_string()], vec![digest]));
    let said = asked(&b, 2);
    assert_eq!((said.detected.as_str(), said.fetched.as_deref(), said.return_only.as_deref()), ("Cargo.toml", Some("/run/in/vendor"), Some("fx")));
    // What the server would not hand on is refused, and not passed over.
    enable("0.1.1", |m| m["language"]["detect"].as_array_mut().unwrap().push(json!({"file": "BUILD.acme"})));
    b.refuses("projects with a Cargo.toml only");
    enable("0.1.2", |m| m["language"]["options"] = json!({"make_args": {"type": "strings", "max_items": 1}}));
    b.refuses("no options of a plugin");
}

/// The words of the consent, and a plan with the plugin.
#[test]
fn a_rust_project_takes_the_plugin_rust() {
    let b = rust_of(&[""], &[]);
    b.w.enabled("c", "0.1.0");
    let digest = b.w.waiting("rust", "0.1.0");
    let said = english(&b.w.look(&acts::form(PLUGIN, &digest, &consent()).unwrap()).unwrap());
    for words in ["every build of rust runs in the image of this plugin", "when the project says nothing: scan", "from: crates.io", "wasm32-unknown-unknown"] {
        assert!(said.contains(words), "{words}: {said}");
    }
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    let (status, plan) = b.plan();
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!((&plan["backend"], &plan["image"]["rootfs"]), (&json!("rust"), &json!("")), "{plan}");
    assert_eq!(plan["plugins"], json!([{"id": "rust", "version": "0.1.0", "digest": digest}]));
}

/// The plugin in a real microVM, by real jobs: nothing else can have built the
/// programs, because the server's own image is no image.
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS=<Rust image with the program: plugins/rust/add-program.sh>, or
/// KOVAL_TEST_RUST_PACKAGE=<file of plugins/rust/build.sh, signed> and
/// KOVAL_TEST_RUST_PUBLISHER=<its publisher's file>.
#[test]
fn a_real_vm_builds_rust_with_a_plugin() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = rust_of(&[""], &[]);
    let digest = b.real_plugin("rust", "KOVAL_FC_ROOTFS", "KOVAL_TEST_RUST");
    let id = b.builds();
    assert_eq!(b.plugins_of(&id), [digest]);
    let said = |program: PathBuf| String::from_utf8(Command::new(program).output().unwrap().stdout).unwrap();
    assert_eq!(said(b.unpacked(&id, "fx")), "from a plugin\n");

    // The project's error and the plugin's words reach the person.
    b.url = rust_url(&b, &[("src/main.rs", "fn main() { nothing_like_this() }\n")]);
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("the plugin rust 0.1.0 says: cargo could not build the project") && d.error.contains("nothing_like_this"), "{} {}", d.status, d.error);

    // The time-travel test runs what the plugin built.
    b.url = rust_url(&b, &[("koval.toml", "[time_travel]\nrun = [\"fx\"]\n")]);
    let id = b.builds();
    let log = b.ask("GET", &format!("/build/{id}/log")).1;
    assert!(log.contains("clock 2038-01-19T03:15:0"), "{log}");

    // Profile-guided, from end to end. The build script says which flags arrived.
    let flags = "fn main() { println!(\"cargo:warning=FLAGS {}\", std::env::var(\"CARGO_ENCODED_RUSTFLAGS\").unwrap().replace('\\x1f', \" \")); }\n";
    let program = "fn main() { let n = std::env::args().count() as u64; let mut s = 0u64; for i in 0..1000 * n { s += i % 7; } println!(\"{s}\"); }\n";
    b.url = rust_url(&b, &[("build.rs", flags), ("src/main.rs", program)]);
    let first = b.run_as("pgo_instrument", b.config.clone());
    assert_eq!(first.status, "done", "{}", first.error);
    assert_eq!(said(b.unpacked(&first.id, "fx")), "2997\n");
    let raw = b.w.dir.join("artifacts/pgo").join(&first.id);
    let merged = b.w.dir.join("merged.profdata");
    crate::pgo::merge(&raw, &merged).unwrap();
    b.merged(&first.id, &merged);
    let mut job = b.add("pgo_optimize");
    job.pgo_source_job_id = Some(first.id.clone());
    let second = b.run_job(job, b.config.clone());
    assert_eq!(second.status, "done", "{}", second.error);
    let log = b.ask("GET", &format!("/build/{}/log", second.id)).1;
    assert!(log.contains("profile-use=/run/in/meta/merged.profdata"), "{log}");
    assert_eq!(said(b.unpacked(&second.id, "fx")), "2997\n");
}
