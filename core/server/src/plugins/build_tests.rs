//! Builds that use a plugin: real jobs through the worker, a real store and
//! real consents, and a stand-in for Firecracker that keeps the root image it
//! was given.

use super::*;
use crate::plan_tests::{job, remote, request, send, server, Server};
use crate::plugins::build::CODE;
use crate::sandbox::Config;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use koval_plugin_format::manifest::Role;
use std::process::Command;
use tower::util::ServiceExt;

/// What the image file of [`package`] holds.
const IMAGE: &str = "content of rootfs.squashfs\n";

/// Start number `n` keeps its root image as `booted<n>` and gives back
/// `<n>.tar`, or `1.tar`. With the file `slow` it takes long.
const VMM: &str = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho >> \"$d/launches\"\nn=$(($(wc -l < \"$d/launches\")))\ncp rootfs.squashfs \"$d/booted$n\"\n\
[ ! -f \"$d/slow\" ] || exec sleep 100\nt=\"$d/$n.tar\"; [ -f \"$t\" ] || t=\"$d/1.tar\"\ncat \"$t\" > out.img\n";

struct Builds {
    w: World,
    s: Server,
    url: String,
    config: Config,
}

/// A server that knows our publisher, with a C project, whose VM gives back
/// `programs`: clean, or with an instruction that the target lacks.
fn builds_of(programs: &[&str]) -> Builds {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder();
    let config = Config { mode: crate::sandbox::Mode::DirectDev, firecracker: dir.join("vmm"), ..crate::plan_tests::vm_sandbox(&dir) };
    let mut s = server(&dir, Some(config.clone()), std::time::Duration::from_secs(60), 100);
    let w = world_of(dir.clone(), s.state.conn.clone());
    w.publisher("add_publisher", &pairs()[0].file("koval-project", 1, "active")).unwrap();
    let run = |cmd: &str, args: &[&str]| assert!(Command::new(cmd).args(args).current_dir(&dir).status().unwrap().success(), "{cmd} {args:?}");
    for (i, body) in programs.iter().enumerate() {
        let guest = dir.join(format!("guest{i}"));
        std::fs::create_dir_all(guest.join("koval-out")).unwrap();
        std::fs::write(guest.join("main.c"), format!("int main(void) {{ {body} return 0; }}\n")).unwrap();
        run("gcc", &["-o", &format!("guest{i}/koval-out/prog"), &format!("guest{i}/main.c")]);
        std::fs::write(guest.join("exit_code"), "0").unwrap();
        std::fs::write(guest.join("log"), "log\n").unwrap();
        run("tar", &["--format=posix", "-cf", &format!("{}.tar", i + 1), "-C", &format!("guest{i}"), "koval-out", "exit_code", "log"]);
    }
    std::fs::write(dir.join("vmm"), VMM).unwrap();
    std::fs::set_permissions(dir.join("vmm"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(dir.join("artifacts")).unwrap();
    s.app = s.app.layer(axum::Extension(w.store.clone()));
    let config = Config { plugins: Some(w.store.clone()), ..config };
    let (url, _) = remote(&dir, &[("Makefile", "all:\n")]);
    Builds { w, s, url, config }
}

fn builds() -> Builds {
    builds_of(&[""])
}

struct Done {
    id: String,
    status: String,
    error: String,
}

impl Builds {
    fn add(&self, kind: &str) -> crate::queue::Job {
        let mut job = job(&self.url);
        job.job_type = kind.into();
        crate::db::insert_job(&locked(&self.w.conn), &job.id, 1, &job.project, &job.git_ref, &job.hardware, "t", kind, None).unwrap();
        job
    }

    fn run_as(&self, kind: &str, config: Config) -> Done {
        self.run_job(self.add(kind), config)
    }

    fn run_job(&self, job: crate::queue::Job, config: Config) -> Done {
        let id = job.id.clone();
        crate::worker::process_job_with(&self.w.conn, job, &self.w.dir.join("artifacts"), move || Ok(config)).unwrap();
        self.done(id)
    }

    fn done(&self, id: String) -> Done {
        let s = crate::db::get_job_status(&locked(&self.w.conn), &id).unwrap().unwrap();
        Done { id, status: s.status, error: s.error_msg.unwrap_or_default() }
    }

    fn run(&self) -> Done {
        self.run_as("standard", self.config.clone())
    }

    #[track_caller]
    fn builds(&self) -> String {
        let d = self.run();
        assert_eq!(d.status, "done", "{}", d.error);
        d.id
    }

    /// The job fails before any VM, with the code and these words.
    #[track_caller]
    fn refuses(&self, words: &str) {
        let before = self.booted().len();
        let d = self.run();
        assert!(d.status == "failed" && d.error.starts_with(CODE) && d.error.contains(words), "{} {}", d.status, d.error);
        assert_eq!((self.booted().len(), self.plugins_of(&d.id).len()), (before, 0));
    }

    /// The root image of every VM so far.
    fn booted(&self) -> Vec<String> {
        (1..).map_while(|n| std::fs::read_to_string(self.w.dir.join(format!("booted{n}"))).ok()).collect()
    }

    fn plugins_of(&self, job: &str) -> Vec<String> {
        let conn = locked(&self.w.conn);
        let mut q = conn.prepare("SELECT digest FROM job_plugins WHERE job_id = ?1").unwrap();
        let all = q.query_map([job], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        all
    }

    fn image_of(&self, digest: &str) -> PathBuf {
        let m = acts::readable(&locked(&self.w.conn), digest).unwrap().unwrap();
        self.w.files(digest).join(m.files.iter().position(|f| f.role == Role::Rootfs).unwrap().to_string())
    }

    fn ask(&self, method: &str, path: &str) -> (StatusCode, String) {
        self.send(Request::builder().method(method).uri(path).header("authorization", "Bearer alice").body(Body::empty()).unwrap())
    }

    fn send(&self, r: Request<Body>) -> (StatusCode, String) {
        let app = self.s.app.clone();
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let r = app.oneshot(r).await.unwrap();
            let status = r.status();
            (status, String::from_utf8_lossy(&axum::body::to_bytes(r.into_body(), 1 << 24).await.unwrap()).into_owned())
        })
    }

    fn plan(&self) -> (StatusCode, Value) {
        tokio::runtime::Runtime::new().unwrap().block_on(send(&self.s, Some("alice"), request(&self.url).to_string()))
    }
}

#[test]
fn a_build_runs_in_the_image_of_the_enabled_plugin() {
    let b = builds();
    // Waiting for consent changes nothing.
    let digest = b.w.waiting("c", "0.1.0");
    let old = b.builds();
    assert_eq!((b.booted(), b.plugins_of(&old).len()), (vec!["c image".to_string()], 0));
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    let (status, plan) = b.plan();
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!((&plan["plugins"][0]["digest"], &plan["image"]["rootfs"], &plan["cache"]["status"]), (&json!(digest), &json!(""), &json!("miss")), "{plan}");
    let new = b.builds();
    assert_eq!((b.booted()[1..].to_vec(), b.plugins_of(&new)), (vec![IMAGE.to_string()], vec![digest.clone()]));
    // The same again comes from the cache, and is a result of the plugin too.
    let hit = b.builds();
    assert_eq!((b.booted().len(), b.plugins_of(&hit)), (2, vec![digest.clone()]));
    // The plan names the key of the job.
    assert_eq!(b.plan().1["cache"]["status"], "hit");
    // Another version is another key and another image.
    let next = b.w.enabled("c", "0.1.1");
    let third = b.builds();
    assert_eq!((b.booted().len(), b.plugins_of(&third)), (3, vec![next]));
    // Only languages are used: no other plugin is written into a job.
    b.w.enabled("doctor", "0.1.0");
    assert_eq!(b.plugins_of(&b.builds()).len(), 1);
}

#[test]
fn a_blocked_plugin_meets_its_real_jobs() {
    let b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    let (built, cached) = (b.builds(), b.builds());
    let instrumented = b.run_as("pgo_instrument", b.config.clone());
    assert_eq!((instrumented.status.as_str(), b.booted().len()), ("done", 2), "{}", instrumented.error);
    assert_eq!(b.ask("GET", &format!("/build/{built}/binary")).0, StatusCode::OK);
    b.w.act(REMOVE, &digest, block()).unwrap();
    for job in [&built, &cached] {
        let (status, body) = b.ask("GET", &format!("/build/{job}/binary"));
        assert!(status == StatusCode::CONFLICT && body.contains("blocked_plugin"), "{status} {body}");
        assert_eq!(b.ask("GET", &format!("/build/{job}/binary?accept_blocked=true")).0, StatusCode::OK);
        let (_, status) = b.ask("GET", &format!("/build/{job}/status"));
        assert!(status.contains(&digest) && status.contains("stolen key"), "{status}");
    }
    let form = Request::post(format!("/pgo/profiles/{}", instrumented.id)).header("authorization", "Bearer alice").header("content-type", "multipart/form-data; boundary=x");
    let (status, body) = b.send(form.body(Body::empty()).unwrap());
    assert!(status == StatusCode::CONFLICT && body.contains("blocked a plugin"), "{status} {body}");
    b.refuses("is blocked on this server");
    let (status, plan) = b.plan();
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && plan["code"] == CODE, "{status} {plan}");
    // Removed: the image of the settings again, and never the old result.
    b.w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    let own = b.builds();
    assert_eq!((b.booted()[2..].to_vec(), b.plugins_of(&own).len()), (vec!["c image".to_string()], 0));
}

/// After an update: what happens to builds when the version in use goes.
#[test]
fn after_an_update_the_removed_version_leaves_a_way_on() {
    let b = builds();
    let remove = |digest: &str| {
        let act = acts::form(REMOVE, digest, &json!({"do": "remove"})).unwrap();
        let seen = b.w.look(&act).unwrap();
        b.w.apply(&act, &seen).unwrap();
        english(&seen)
    };
    let (old, new) = (b.w.enabled("c", "0.1.0"), b.w.enabled("c", "0.1.1"));
    // Removing what an update replaced changes no build.
    assert!(!remove(&old).contains("Afterwards builds of c"));
    b.w.import("c-0.1.0.kovalplugin").unwrap();
    b.w.act(PLUGIN, &old, consent()).unwrap();
    b.w.act(PLUGIN, &new, consent()).unwrap();
    // The replaced version does not come back by itself, and stops nothing.
    assert!(remove(&new).contains("Afterwards builds of c run in the server's own image"));
    assert_eq!(b.w.state(&old), Some(State::Disabled));
    let own = b.builds();
    assert_eq!((b.booted(), b.plugins_of(&own).len()), (vec!["c image".to_string()], 0));

    // A version that somebody switched off or blocked still stops them, and both
    // the act and the build say which one.
    b.w.import("c-0.1.1.kovalplugin").unwrap();
    for stop in ["off", "blocked"] {
        b.w.act(PLUGIN, &old, consent()).unwrap();
        if stop == "off" {
            acts::disable(&locked(&b.w.conn), &old, ADMIN, NOW).unwrap();
        } else {
            b.w.act(REMOVE, &old, block()).unwrap();
        }
        if b.w.state(&new) == Some(State::Removed) {
            b.w.import("c-0.1.1.kovalplugin").unwrap();
        }
        b.w.act(PLUGIN, &new, consent()).unwrap();
        assert!(remove(&new).contains("Afterwards builds of c fail, because of the version 0.1.0"), "{stop}");
        b.refuses("c 0.1.0");
    }
    // Off or blocked itself, the version in use stops them too.
    b.w.import("c-0.1.1.kovalplugin").unwrap();
    b.w.act(PLUGIN, &new, consent()).unwrap();
    acts::disable(&locked(&b.w.conn), &new, ADMIN, NOW).unwrap();
    b.refuses("switched off");
}

#[test]
fn a_block_stops_the_build_that_runs() {
    let b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    std::fs::write(b.w.dir.join("slow"), "").unwrap();
    let job = b.add("standard");
    let id = job.id.clone();
    let (conn, artifacts, config) = (b.w.conn.clone(), b.w.dir.join("artifacts"), b.config.clone());
    let build = std::thread::spawn(move || crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(config)).map_err(|e| e.to_string()));
    let started = std::time::Instant::now();
    while b.booted().is_empty() {
        assert!(started.elapsed().as_secs() < 60, "the VM never started");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let after = b.w.act(REMOVE, &digest, block()).unwrap();
    assert_eq!(after.at_once, std::slice::from_ref(&id));
    acts::stop_jobs(&locked(&b.w.conn), &after.at_once).unwrap();
    build.join().unwrap().unwrap();
    let d = b.done(id);
    assert_eq!((d.status.as_str(), d.error.as_str()), ("cancelled", acts::BLOCKED));
    assert!(started.elapsed().as_secs() < 90, "it ran to its end");
}

#[test]
fn a_changed_image_boots_nothing_and_switches_the_plugin_off() {
    let b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    std::fs::write(b.image_of(&digest), IMAGE.replace('c', "k")).unwrap();
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("not the ones that were authorized"), "{} {}", d.status, d.error);
    assert_eq!((b.booted().len(), b.w.state(&digest)), (0, Some(State::Disabled)));
    b.refuses("is switched off on this server");
    // Good files and a new consent, and it builds: the failure was not kept.
    b.w.import("c-0.1.0.kovalplugin").unwrap();
    b.refuses("is switched off");
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    b.builds();
    assert_eq!(b.booted(), [IMAGE]);
}

#[test]
fn every_vm_of_a_job_gets_a_checked_copy() {
    let b = builds_of(&["__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");", ""]);
    let digest = b.w.enabled("c", "0.1.0");
    // The plan asks the image in the store whether it has SWARog.
    crate::swarog::test_images::serve(&b.image_of(&digest), crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() });
    b.builds();
    assert_eq!(b.booted(), [IMAGE, IMAGE]);
}

#[test]
fn a_plugin_that_does_not_fit_stops_the_build() {
    type Change = fn(&mut Value);
    let cases: [(&str, Change); 4] = [
        ("does not ask for source.read", |m| drop(m["permissions"].as_array_mut().unwrap().remove(0))),
        ("in another way", |m| m["language"]["fetch"] = json!("cargo")),
        ("in another way", |m| m["language"]["flags"] = json!("rustflags")),
        ("needs 4096 MiB", |m| m["resources"]["min_memory_mib"] = json!(4096)),
    ];
    let b = builds();
    for (i, (words, change)) in cases.into_iter().enumerate() {
        let (data, digest) = package_with("c", &format!("0.2.{i}"), &pairs()[0], change);
        let name = format!("c-0.2.{i}.kovalplugin");
        b.w.put(&name, &data);
        b.w.import(&name).unwrap();
        b.w.act(PLUGIN, &digest, consent()).unwrap();
        b.refuses(words);
    }
}

/// The other built-in language, as far as a plan goes.
#[test]
fn a_rust_project_takes_the_plugin_rust() {
    let mut b = builds();
    b.w.enabled("c", "0.1.0");
    let mut language = crate::backend::by_id("rust").unwrap().language().clone();
    language.pass_default = "auto".into();
    let (data, digest) = package_with("c", "0.1.0", &pairs()[0], |m| {
        // The names of its actions begin with its id.
        *m = serde_json::from_str(&m.to_string().replace("\"c.", "\"rust.")).unwrap();
        m["id"] = json!("rust");
        m["language"] = serde_json::to_value(&language).unwrap();
    });
    b.w.put("rust-0.1.0.kovalplugin", &data);
    assert_eq!(b.w.import("rust-0.1.0.kovalplugin").unwrap(), digest);
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    let manifest = "[package]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let lock = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    b.url = remote(&b.w.dir, &[("Cargo.toml", manifest), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]).0;
    let (status, plan) = b.plan();
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!((&plan["backend"], &plan["image"]["rootfs"]), (&json!("rust"), &json!("")), "{plan}");
    assert_eq!(plan["plugins"], json!([{"id": "rust", "version": "0.1.0", "digest": digest}]));
}

#[test]
fn a_store_that_was_not_handed_over_is_an_error() {
    let b = builds();
    b.w.enabled("c", "0.1.0");
    let d = b.run_as("standard", Config { plugins: None, ..b.config.clone() });
    assert!(d.status == "failed" && d.error.contains("not handed to the build"), "{} {}", d.status, d.error);
    assert!(b.booted().is_empty());
}

#[test]
fn a_policy_that_needs_a_scanner_stops_every_build() {
    let b = builds();
    b.w.enabled("doctor", "0.1.0");
    let set = |scanners: Value, every: bool| {
        let act = acts::form("policy.write", "policy", &json!({"policy": {"languages": [], "scanners": scanners, "every_file_scanned": every}})).unwrap();
        let seen = b.w.look(&act).unwrap();
        b.w.apply(&act, &seen).unwrap();
        english(&seen).contains("EVERY BUILD FAILS")
    };
    assert!(set(json!(["doctor"]), false));
    b.refuses("requires the scanners doctor");
    assert!(set(json!([]), true));
    b.refuses("reads every executable file");
    assert!(!set(json!([]), false));
    b.builds();
}

#[test]
fn the_consent_says_whether_builds_use_the_plugin() {
    let w = world();
    let said = |name: &str| english(&w.look(&acts::form(PLUGIN, &w.waiting(name, "0.1.0"), &consent()).unwrap()).unwrap());
    assert!(said("c").contains("every build of c runs in the image of this plugin"));
    assert!(said("doctor").contains("uses no such plugin in builds yet"));
}

/// A real C image as a plugin, in a real microVM: nothing but the plugin can
/// have built the program, because the server's own image is no image.
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_ROOTFS_C=<C image> KOVAL_FC_BIN=...
#[test]
fn a_real_vm_builds_with_the_image_of_a_plugin() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let from = |k: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k}")));
    let mut b = builds();
    let image = from("KOVAL_FC_ROOTFS_C");
    let (data, digest) = package_of("c", "0.1.0", &pairs()[0], Some(std::fs::read(&image).unwrap()), |_| {});
    b.w.put("c-0.1.0.kovalplugin", &data);
    drop(data);
    b.w.import("c-0.1.0.kovalplugin").unwrap();
    b.w.act(PLUGIN, &digest, consent()).unwrap();
    // What the image says of SWARog, read in the sandbox, is what it holds.
    let stored = b.image_of(&digest);
    let said = crate::swarog::plugin_identity(crate::sandbox::Image { path: &stored, of_plugin: true }).unwrap();
    assert!(said.is_some() && said == crate::swarog::plugin_identity(&image).unwrap(), "{said:?}");
    b.config.kernel = from("KOVAL_FC_KERNEL");
    b.config.firecracker = from("KOVAL_FC_BIN");
    b.url = remote(&b.w.dir, &[("Makefile", "all: prog\n"), ("prog.c", "#include <stdio.h>\nint main(void) { puts(\"from a plugin\"); return 0; }\n")]).0;
    let id = b.builds();
    assert_eq!(b.plugins_of(&id), [digest]);
    let archive = b.w.dir.join(format!("artifacts/{id}.tar.gz"));
    assert!(Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(&b.w.dir).arg("prog").status().unwrap().success());
    let run = Command::new(b.w.dir.join("prog")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "from a plugin\n");
}

const SIGNED: &str = "KOVAL_TEST_SIGNED_PLUGIN";

/// In a process of its own, because the folder of the keys comes from the
/// environment.
#[test]
fn the_signed_statement_names_the_plugin() {
    if std::env::var_os(SIGNED).is_none() {
        let dir = folder();
        let o = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "plugins::tests::build::the_signed_statement_names_the_plugin", "--nocapture"])
            .env(SIGNED, "1")
            .env("KOVAL_PROVENANCE_KEYS_DIR", dir.join("keys"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(dir.join("keys/looked").is_file(), "the child ran no test");
        return std::fs::remove_dir_all(dir).unwrap();
    }
    let keys = crate::provenance::keys_dir();
    crate::provenance::generate_keys(&keys, false, "t").unwrap();
    let b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    // Built, from the cache, and one that has another plugin from its profile.
    let (built, cached, more) = (b.builds(), b.builds(), b.add("standard"));
    let doctor = b.w.enabled("doctor", "0.1.0");
    locked(&b.w.conn).execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [&more.id, &doctor]).unwrap();
    let more = b.run_job(more, b.config.clone());
    assert_eq!(more.status, "done", "{}", more.error);
    for (id, plugins) in [(built, vec!["plugin:c"]), (cached, vec!["plugin:c"]), (more.id, vec!["plugin:c", "plugin:doctor"])] {
        let bundle = std::fs::read(crate::provenance::bundle_path(&b.w.dir.join("artifacts"), &id)).unwrap();
        let bundle: koval_provenance::bundle::Bundle = serde_json::from_slice(&bundle).unwrap();
        let statement: Value = serde_json::from_slice(&bundle.dsse_envelope.payload_bytes().unwrap()).unwrap();
        let all = statement["predicate"]["buildDefinition"]["resolvedDependencies"].as_array().unwrap();
        let want = json!({"name": "plugin:c", "annotations": {"version": "0.1.0"}, "digest": {"sha384": digest[7..]}});
        assert!(all.contains(&want), "{all:?}");
        let names: Vec<&str> = all.iter().filter_map(|d| d["name"].as_str()).collect();
        assert_eq!((names[0], &names[1..]), ("image:kernel", &plugins[..]));
    }
    assert_eq!(b.booted().len(), 1);
    std::fs::write(keys.join("looked"), "").unwrap();
}

/// A real image: what it says of SWARog is read in the sandbox.
#[test]
fn what_an_image_says_of_itself_is_read_in_the_sandbox() {
    use crate::swarog::{plugin_identity, IMAGE_MANIFEST};
    let Some(tool) = ["/usr/bin/unsquashfs", "/usr/sbin/unsquashfs", "/bin/unsquashfs"].into_iter().find(|t| Path::new(t).is_file()) else {
        return eprintln!("skipped: no unsquashfs");
    };
    if no_bwrap() || !Command::new("mksquashfs").arg("-version").output().is_ok_and(|o| !o.stdout.is_empty()) {
        return eprintln!("skipped: no bwrap or no mksquashfs");
    }
    let dir = folder();
    let image = |name: &str, said: Option<&str>| {
        let tree = dir.join(name);
        std::fs::create_dir_all(tree.join("etc/koval")).unwrap();
        std::fs::write(tree.join("etc/other"), "x").unwrap();
        if let Some(said) = said {
            std::fs::write(tree.join(IMAGE_MANIFEST), said).unwrap();
        }
        let to = dir.join(format!("{name}.squashfs"));
        assert!(Command::new("mksquashfs").args([&tree, &to]).args(["-quiet", "-no-progress"]).stdout(std::process::Stdio::null()).status().unwrap().success());
        to
    };
    let identity = |commit: &str| json!({"swarog_version": "1", "commit": commit, "llvm_version": "19", "plugin_path": "/p", "plugin_sha256": "a".repeat(64)}).to_string();
    let ask = |path: &Path| plugin_identity(crate::sandbox::Image { path, of_plugin: true });
    assert_eq!(ask(&image("good", Some(&identity("abc")))).unwrap().unwrap().commit, "abc");
    assert_eq!(ask(&image("none", None)), Ok(None));
    assert!(ask(&image("words", Some(&identity("a\nb")))).unwrap_err().contains("commit"));
    assert!(ask(&image("nonsense", Some("x"))).is_err());
    // Too long, or no image: an error, and never "it has none".
    assert_eq!(store::file_of_image(tool, &image("long", Some(&"x".repeat(3000))), IMAGE_MANIFEST, 2000), Err(Refused::Reader));
    std::fs::write(dir.join("junk"), "junk").unwrap();
    assert_eq!(store::file_of_image(tool, &dir.join("junk"), IMAGE_MANIFEST, 2000), Err(Refused::Reader));
    std::os::unix::fs::symlink(dir.join("good.squashfs"), dir.join("link")).unwrap();
    assert!(store::file_of_image(tool, &dir.join("link"), IMAGE_MANIFEST, 2000).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
