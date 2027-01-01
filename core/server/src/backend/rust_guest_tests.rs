//! A Rust project built twice in real microVMs: by the server's own script and
//! by the program of the plugin, from the same image. The programs must be the
//! same, byte by byte.

use super::*;
use crate::worker::VmJob;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// A crate of crates.io as `cargo vendor` leaves it, without a network.
const CHECKSUM: &str = "5f5e1009a4b1b2f0c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f607182930";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// `app` (programs `app` and `extra`, feature `fast`, one crate of crates.io) is
/// the root of a workspace with `tool` (programs `tool` and `helper`).
fn project(root: &Path) {
    let lock = format!(
        "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"tiny\",\n]\n\n[[package]]\nname = \"tiny\"\nversion = \"1.0.0\"\n\
         source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{CHECKSUM}\"\n\n[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\n"
    );
    write(&root.join("src"), &[
        ("Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfast = []\n\n[dependencies]\ntiny = \"1\"\n\n[workspace]\nmembers = [\"tool\"]\n"),
        ("Cargo.lock", &lock),
        ("src/main.rs", "fn main() { println!(\"app {} {}\", tiny::seven(), cfg!(feature = \"fast\")); }\n"),
        ("src/bin/extra.rs", "fn main() { println!(\"extra {}\", tiny::seven()); }\n"),
        ("tool/Cargo.toml", "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("tool/src/main.rs", "fn main() { println!(\"tool\"); }\n"),
        ("tool/src/bin/helper.rs", "fn main() { println!(\"helper\"); }\n"),
    ]);
    write(&root.join("vendor/tiny"), &[
        ("Cargo.toml", "[package]\nname = \"tiny\"\nversion = \"1.0.0\"\nedition = \"2021\"\n"),
        ("src/lib.rs", "pub fn seven() -> u32 { 7 }\n"),
        (".cargo-checksum.json", &format!("{{\"files\":{{}},\"package\":\"{CHECKSUM}\"}}")),
    ]);
}

/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS=<Rust image with the program: plugins/rust/add-program.sh>
#[test]
fn the_plugin_builds_the_same_programs_as_the_server_in_vm() {
    if std::env::var("KOVAL_TEST_FC").ok().as_deref() != Some("1") {
        eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
        return;
    }
    let lookup = |k: &str| if k == "KOVAL_SANDBOX" { Some("direct-dev".to_string()) } else { std::env::var(k).ok() };
    let root = std::env::temp_dir().join(format!("koval_rust_both_{}", uuid::Uuid::new_v4()));
    let cfg = Config { jobs_dir: root.join("jobs"), ..Config::from_lookup(lookup).unwrap() };
    project(&root);
    let s = |v: &str| v.to_string();
    let several = |names: &[&str], package: Option<&str>| BuildMode::Binaries(names.iter().map(|n| s(n)).collect(), package.map(s));
    let root_package = || BuildMode::SinglePackage(s("app"));
    let fast: &[&str] = &["fast"];
    // What is built, with these features, for this target; the programs that come back.
    type Case<'a> = (BuildMode, &'a [&'a str], Option<&'a str>, &'a [&'a str]);
    let cases: Vec<Case> = vec![
        (root_package(), &[], None, &["app"]),
        (root_package(), fast, None, &["app"]),
        (BuildMode::MultiBin, &[], None, &["app", "extra"]),
        (BuildMode::Workspace, &[], None, &["app", "extra", "helper", "tool"]),
        (BuildMode::PackageInWorkspace(s("tool")), &[], None, &["helper", "tool"]),
        (BuildMode::SpecificBinary(s("extra")), &[], None, &["extra"]),
        (BuildMode::PackageBinary(s("tool"), s("helper")), &[], None, &["helper"]),
        (several(&["app", "helper"], None), &[], None, &["app", "helper"]),
        (several(&["helper"], Some("tool")), &[], None, &["helper"]),
        (root_package(), &[], Some("x86_64-unknown-linux-gnu"), &["app"]),
        (root_package(), &[], Some("x86_64-unknown-linux-musl"), &["app"]),
        (root_package(), &[], Some("i686-unknown-linux-musl"), &["app"]),
        (root_package(), &[], Some("aarch64-unknown-linux-gnu"), &["app"]),
        (root_package(), &[], Some("armv7-unknown-linux-gnueabihf"), &["app"]),
        (root_package(), &[], Some("arm-unknown-linux-gnueabihf"), &["app"]),
        (root_package(), &[], Some("wasm32-unknown-unknown"), &["app.wasm"]),
        (BuildMode::Workspace, &[], Some("wasm32-unknown-unknown"), &["app.wasm", "extra.wasm", "helper.wasm", "tool.wasm"]),
    ];
    for (n, (mode, features, target, programs)) in cases.iter().enumerate() {
        let built = |entry: Option<&str>| -> BTreeMap<String, String> {
            let job = crate::queue::Job {
                id: uuid::Uuid::new_v4().to_string(),
                token_id: 1,
                project: "https://example.invalid/app".into(),
                git_ref: "main".into(),
                hardware: Default::default(),
                binary: None,
                package: None,
                target: target.map(str::to_string),
                job_type: "standard".into(),
                pgo_source_job_id: None,
                cmake_args: None,
                options: Default::default(),
            };
            let v = VmJob {
                fetch: &[],
                job: &job,
                build_dir: &root.join("src"),
                meta_dir: &root.join("meta"),
                detection: &Detection::Rust(mode.clone()),
                build_config: &crate::forge::BuildConfig { rustflags: String::new(), env: HashMap::new(), features: features.iter().map(|f| s(f)).collect() },
                rustflags: "-C opt-level=2",
                c_flags: &Default::default(),
                swarog: None,
                cmake_args: &[],
                arguments: &Default::default(),
                source_date_epoch: "1234567890",
                pgo_merged: None,
                hardware_json: Some("{}"),
                archive: root.join("a.tar.gz"),
                timeout_secs: 900,
                time_travel: None,
                ext_link: None,
                rootfs: Path::new("/nonexistent").into(),
            };
            let cfg = Config { entry: entry.map(str::to_string), ..cfg.clone() };
            let run = RustBackend.run_in_vm(&cfg, &v, Some(&root.join("vendor")), &job.id, false).unwrap_or_else(|e| panic!("{mode:?} {target:?} {entry:?}: {}", String::from(crate::said::Said::from(e))));
            let files = std::fs::read_dir(&run.out_dir).unwrap().map(|e| e.unwrap());
            let found = files.map(|e| (e.file_name().into_string().unwrap(), format!("{:x}", Sha256::digest(std::fs::read(e.path()).unwrap())))).collect();
            if n < 2 {
                let said = std::process::Command::new(run.out_dir.join("app")).output().unwrap().stdout;
                assert_eq!(String::from_utf8(said).unwrap(), format!("app 7 {}\n", !features.is_empty()));
            }
            run.cleanup();
            found
        };
        let (own, plugin) = (built(None), built(Some("/koval/plugin")));
        eprintln!("{mode:?} {features:?} {target:?}: {}", own.iter().map(|(n, d)| format!("{n} {}", &d[..12])).collect::<Vec<_>>().join(", "));
        assert_eq!(own.keys().collect::<Vec<_>>(), programs.iter().collect::<Vec<_>>(), "{mode:?} {target:?}");
        assert_eq!(own, plugin, "{mode:?} {target:?}");
    }
    std::fs::remove_dir_all(&root).ok();
}
