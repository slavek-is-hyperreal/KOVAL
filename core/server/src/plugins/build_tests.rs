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
use koval_plugin_format::protocol::{Build, ANSWER_FILE};
use std::process::Command;
use tower::util::ServiceExt;

/// What the image file of [`package`] holds.
const IMAGE: &str = "content of rootfs.squashfs\n";

/// Start number `n` keeps its root image as `booted<n>` and gives back
/// `<n>.tar`, or `1.tar`. With the file `slow` it takes long, and as long as
/// there is a file `hold` it waits.
const VMM: &str = "#!/bin/sh\nd=\"$(dirname \"$0\")\"\necho >> \"$d/launches\"\nn=$(($(wc -l < \"$d/launches\")))\ncp rootfs.squashfs \"$d/booted$n\"; cp ctl.img \"$d/ctl$n\"\n\
[ ! -f pass.squashfs ] || { cp pass.squashfs \"$d/pass$n\"; grep -o '\"drive_id\":\"[a-z]*\"' vm.json > \"$d/drives$n\"; }\n\
[ ! -f \"$d/slow\" ] && [ ! -f \"$d/slow$n\" ] || exec sleep 100\nwhile [ -f \"$d/hold\" ]; do sleep 0.1; done\nt=\"$d/$n.tar\"; [ -f \"$t\" ] || t=\"$d/1.tar\"\ncat \"$t\" > out.img\n";

#[path = "rust_build_tests.rs"]
mod rust;
#[path = "any_language_tests.rs"]
mod any_language;
#[path = "scanner_tests.rs"]
mod scanner;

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
        std::fs::write(guest.join("koval-out").join(ANSWER_FILE), r#"{"protocol":0,"status":"done"}"#).unwrap();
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
    // A kind that builds do not use is written into no job.
    b.w.enabled("swarog", "0.1.0");
    assert_eq!(b.plugins_of(&b.builds()).len(), 1);
}

/// A file of the control disk of VM number `n`; `None`: it is not there.
fn control(b: &Builds, n: usize, name: &str) -> Option<String> {
    let o = Command::new("/usr/sbin/debugfs").args(["-R", &format!("cat /{name}")]).arg(b.w.dir.join(format!("ctl{n}"))).output().unwrap();
    let said = String::from_utf8(o.stdout).unwrap();
    (!String::from_utf8_lossy(&o.stderr).contains("File not found")).then_some(said)
}

#[test]
fn the_program_of_the_plugin_gets_the_request() {
    let b = builds();
    // Without a plugin the server's own script builds.
    b.builds();
    assert_eq!(control(&b, 1, "cmd").unwrap(), "exec /bin/bash /run/ctl/build.sh");
    assert!(control(&b, 1, "build.sh").unwrap().contains("KOVAL_C_TARGET") && control(&b, 1, "request.json").is_none());
    b.w.enabled("c", "0.1.0");
    b.builds();
    assert_eq!(control(&b, 2, "cmd").unwrap(), "exec /koval/plugin build");
    for own in ["build.sh", "args", "env", "collect"] {
        assert_eq!(control(&b, 2, own), None, "{own}");
    }
    let asked: Build = serde_json::from_str(&control(&b, 2, "request.json").unwrap()).unwrap();
    assert_eq!((asked.protocol, asked.command.as_str(), asked.detected.as_str()), (0, "build", "Makefile"));
    assert_eq!((asked.src.as_str(), asked.out.as_str()), ("/run/in/src", "/run/in/koval-out"));
    assert!(asked.env.contains_key("SOURCE_DATE_EPOCH") && asked.env["CC"] == "gcc", "{asked:?}");
}

/// What the plugin says is a claim, and its end counts.
#[test]
fn how_the_program_of_a_plugin_ends() {
    let done = r#"{"protocol":0,"status":"done"}"#;
    let failed = r#"{"protocol":0,"status":"failed","message":{"text":"no {what} here","args":{"what":"main.c\nKV-X"}}}"#;
    for (exit, answer, words) in [
        ("0", None, "ended without the answer that it is done"),
        ("0", Some(failed), "ended without the answer that it is done"),
        ("0", Some("{"), "ended without the answer that it is done"),
        ("1", Some(failed), "the plugin c 0.1.0 says: no main.c KV-X here"),
        ("1", None, "says: nothing about the reason"),
        ("2", None, "did not understand the request"),
        ("127", None, "has no program /koval/plugin that can be started"),
        ("139", Some(done), "crashed (exit status 139)"),
    ] {
        let b = builds();
        b.w.enabled("c", "0.1.0");
        let guest = b.w.dir.join("guest0");
        std::fs::write(guest.join("exit_code"), exit).unwrap();
        std::fs::remove_file(guest.join("koval-out").join(ANSWER_FILE)).unwrap();
        if let Some(a) = answer {
            std::fs::write(guest.join("koval-out").join(ANSWER_FILE), a).unwrap();
        }
        assert!(Command::new("tar").args(["--format=posix", "-cf", "1.tar", "-C", "guest0", "koval-out", "exit_code", "log"]).current_dir(&b.w.dir).status().unwrap().success());
        let d = b.run();
        assert!(d.status == "failed" && d.error.contains(words), "{exit}: {} {}", d.status, d.error);
    }
}

/// The answer is no file of the result.
#[test]
fn the_answer_is_not_in_the_archive() {
    let b = builds();
    b.w.enabled("c", "0.1.0");
    let id = b.builds();
    let o = Command::new("tar").arg("-tzf").arg(b.w.dir.join(format!("artifacts/{id}.tar.gz"))).output().unwrap();
    let list = String::from_utf8(o.stdout).unwrap();
    assert!(list.contains("prog") && !list.contains("koval-answer"), "{list}");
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

/// A cached archive that is not the stored one is not used, and then the
/// result is none of the plugins behind it.
#[test]
fn a_spoiled_cached_result_leaves_nothing_behind() {
    let b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    let first = b.builds();
    // What was cached came from one more plugin, as a profile brings it.
    let more = b.w.enabled("swarog", "0.1.0");
    locked(&b.w.conn).execute("INSERT INTO job_plugins (job_id, digest) VALUES (?1, ?2)", [&first, &more]).unwrap();
    assert_eq!(b.plugins_of(&b.builds()).len(), 2, "a good one is a result of both");
    assert_eq!(b.booted().len(), 1);
    std::fs::write(b.w.dir.join(format!("artifacts/{first}.tar.gz")), "spoiled").unwrap();
    // The build fails: nothing of the archive stays under the name of the job.
    std::fs::rename(b.w.dir.join("1.tar"), b.w.dir.join("kept.tar")).unwrap();
    let failed = b.run();
    assert_eq!((failed.status.as_str(), b.w.dir.join(format!("artifacts/{}.tar.gz", failed.id)).exists()), ("failed", false));
    std::fs::rename(b.w.dir.join("kept.tar"), b.w.dir.join("1.tar")).unwrap();
    let again = b.builds();
    assert_eq!((b.booted().len(), b.plugins_of(&again)), (3, vec![digest]));
}

/// A policy that was made stricter while a program was built holds for it.
#[test]
fn a_stricter_policy_holds_for_the_build_that_runs() {
    let b = builds();
    let set = |scanners: Value, every: bool| {
        b.w.act("policy.write", "policy", json!({"policy": {"languages": [], "scanners": scanners, "every_file_scanned": every}})).unwrap();
    };
    let during = |change: &dyn Fn()| {
        let before = b.booted().len();
        std::fs::write(b.w.dir.join("hold"), "").unwrap();
        let mut job = b.add("standard");
        // Each time another key.
        job.options.make_args = vec![format!("N={before}")];
        let id = job.id.clone();
        let (conn, artifacts, config) = (b.w.conn.clone(), b.w.dir.join("artifacts"), b.config.clone());
        let build = std::thread::spawn(move || crate::worker::process_job_with(&conn, job, &artifacts, move || Ok(config)).map_err(|e| e.to_string()));
        let started = std::time::Instant::now();
        while b.booted().len() == before {
            assert!(started.elapsed().as_secs() < 60, "the VM never started");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        change();
        std::fs::remove_file(b.w.dir.join("hold")).unwrap();
        build.join().unwrap().unwrap();
        b.done(id)
    };
    let refused = |d: Done| {
        assert!(d.status == "failed" && d.error.starts_with(CODE) && d.error.contains("made stricter"), "{} {}", d.status, d.error);
        let kept: i64 = locked(&b.w.conn).query_row("SELECT (SELECT COUNT(*) FROM user_cache WHERE job_id = ?1) + (SELECT COUNT(*) FROM artifacts WHERE job_id = ?1)", [&d.id], |r| r.get(0)).unwrap();
        assert!(kept == 0 && !b.w.dir.join(format!("artifacts/{}.tar.gz", d.id)).exists());
    };
    refused(during(&|| set(json!([]), true)));
    set(json!([]), false);
    // The same policy again asks for nothing more.
    assert_eq!(during(&|| set(json!([]), false)).status, "done");
    refused(during(&|| {
        b.w.enabled("doctor", "0.1.0");
        set(json!(["doctor"]), false);
    }));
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
    let cases: [(&str, Change); 5] = [
        ("reads the hardware profiles of the versions 1, 2", |m| m["hardware_profile_versions"] = json!(["1", "2"])),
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

impl Builds {
    /// The plugin `c` in this version, with a changed manifest.
    fn enable(&self, version: &str, change: impl FnOnce(&mut Value)) -> String {
        let (data, digest) = package_with("c", version, &pairs()[0], change);
        let name = format!("c-{version}.kovalplugin");
        self.w.put(&name, &data);
        self.w.import(&name).unwrap();
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        digest
    }

    #[track_caller]
    fn fails(&self, job: crate::queue::Job, words: &str) {
        let d = self.run_job(job, self.config.clone());
        assert!(d.status == "failed" && d.error.contains(words), "{} {}", d.status, d.error);
    }
}

/// The manifest says which projects are of the language, not the server.
#[test]
fn the_manifest_says_which_projects_it_builds() {
    let mut b = builds();
    b.url = remote(&b.w.dir, &[("BUILD.acme", "x")]).0;
    b.fails(b.add("standard"), "No supported project found");
    b.enable("0.1.0", |m| m["language"]["detect"] = json!([{"file": "BUILD.acme"}, {"file": "Makefile", "refuse": "No make here."}]));
    b.builds();
    let asked: Build = serde_json::from_str(&control(&b, 1, "request.json").unwrap()).unwrap();
    assert_eq!(asked.detected, "BUILD.acme");
    let (_, plan) = b.plan();
    assert_eq!(plan["build_system"], "BUILD.acme", "{plan}");
    b.url = remote(&b.w.dir, &[("Makefile", "all:\n")]).0;
    b.fails(b.add("standard"), "No make here.");
    assert_eq!(b.booted().len(), 1);
}

#[test]
fn the_manifest_says_what_it_can_do() {
    let b = builds();
    b.enable("0.1.0", |m| {
        let l = &mut m["language"];
        l["targets"] = json!(["x86_64-unknown-linux-gnu"]);
        l["options"] = json!({"configure_args": {"type": "strings", "max_items": 64}});
        l.as_object_mut().unwrap().remove("pgo");
    });
    let mut job = b.add("standard");
    job.target = Some(crate::ctarget::I686.into());
    b.fails(job, "builds for x86_64-unknown-linux-gnu only");
    let mut job = b.add("standard");
    job.options.make_args = vec!["V=1".into()];
    b.fails(job, "has no option make_args");
    b.fails(b.add("pgo_instrument"), "no profile-guided builds");
    b.enable("0.1.1", |m| m["language"]["options"]["make_args"]["max_items"] = json!(1));
    let mut job = b.add("standard");
    job.options.make_args = vec!["V=1".into(), "all".into()];
    b.fails(job, "takes at most 1 make_args, not 2");
    assert!(b.booted().is_empty());
    b.builds();
}

/// Without the hook the image is not asked for SWARog, whatever it holds.
#[test]
fn a_language_without_the_hook_gets_no_pass() {
    let b = builds_of(&["__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");", ""]);
    let digest = b.enable("0.1.0", |m| drop(m["language"].as_object_mut().unwrap().remove("hooks")));
    crate::swarog::test_images::serve(&b.image_of(&digest), crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() });
    let d = b.run();
    assert_eq!((d.status.as_str(), b.booted().len()), ("failed", 1), "{}", d.error);
}

/// What a plugin proposes lowers the time of the server.
#[test]
fn a_plugin_can_shorten_the_time() {
    let b = builds();
    b.enable("0.1.0", |m| m["resources"]["default_timeout_secs"] = json!(1));
    std::fs::write(b.w.dir.join("slow"), "").unwrap();
    let started = std::time::Instant::now();
    let d = b.run();
    assert!(d.status == "failed" && started.elapsed().as_secs() < 80, "{} {}", d.status, d.error);
}

/// A server that never had a C image builds C as soon as the plugin is there,
/// and says what is missing when it is gone.
#[test]
fn the_plugin_alone_is_enough() {
    let mut b = builds();
    b.config.rootfs_c = None;
    b.fails(b.add("standard"), "KOVAL_FC_ROOTFS_C");
    let digest = b.w.enabled("c", "0.1.0");
    b.builds();
    assert_eq!(b.booted(), [IMAGE]);
    b.w.act(REMOVE, &digest, json!({"do": "remove"})).unwrap();
    b.fails(b.add("standard"), "KOVAL_FC_ROOTFS_C");
}

/// A plugin that is switched off stops the projects of its language only.
#[test]
fn a_stopped_language_stops_no_other() {
    let mut b = builds();
    let digest = b.w.enabled("c", "0.1.0");
    acts::disable(&locked(&b.w.conn), &digest, ADMIN, NOW).unwrap();
    b.refuses("switched off");
    let lock = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    b.url = remote(&b.w.dir, &[("Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.1.0\"\n"), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]).0;
    let (status, plan) = b.plan();
    assert_eq!((status, &plan["backend"], plan.get("plugins")), (StatusCode::OK, &json!("rust"), None), "{plan}");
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
fn the_consent_says_whether_builds_use_the_plugin() {
    let w = world();
    let said = |name: &str| english(&w.look(&acts::form(PLUGIN, &w.waiting(name, "0.1.0"), &consent()).unwrap()).unwrap());
    assert!(said("c").contains("every build of c runs in the image of this plugin"));
    assert!(said("doctor").contains("reads the finished programs of every build that is scanned"));
    assert!(said("swarog").contains("uses no such plugin in builds yet"));
}

fn from_env(k: &str) -> PathBuf {
    PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k}")))
}

impl Builds {
    /// The file that `build.sh` of the plugin made (`<own>_PACKAGE`), and its
    /// publisher's (`<own>_PUBLISHER`), imported.
    fn import_real(&self, id: &str, own: &str) -> Option<String> {
        let package = std::env::var(format!("{own}_PACKAGE")).ok()?;
        let name = format!("{id}-0.1.0.kovalplugin");
        let file = std::fs::read_to_string(from_env(&format!("{own}_PUBLISHER"))).unwrap();
        let publisher = serde_json::from_str::<Value>(&file).unwrap()["id"].as_str().unwrap().to_string();
        self.w.act("plugin.authorize", &publisher, json!({"do": "add_publisher", "file": file})).unwrap();
        std::fs::copy(package, self.w.dir.join("import").join(&name)).unwrap();
        Some(self.w.import(&name).unwrap())
    }

    /// A plugin with a real root image, authorized, and a real Firecracker:
    /// either the file that `build.sh` of the plugin made (`<own>_PACKAGE`, and
    /// its publisher's file `<own>_PUBLISHER`), or the example with this image.
    fn real_plugin(&mut self, id: &str, image: &str, own: &str) -> String {
        let name = format!("{id}-0.1.0.kovalplugin");
        let image = from_env(image);
        let digest = match self.import_real(id, own) {
            Some(digest) => digest,
            None => {
                let (data, digest) = package_of(id, "0.1.0", &pairs()[0], Some(std::fs::read(&image).unwrap()), |_| {});
                self.w.put(&name, &data);
                drop(data);
                assert_eq!(self.w.import(&name).unwrap(), digest);
                digest
            }
        };
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        // What the image says of SWARog, read in the sandbox, is what it holds.
        let stored = self.image_of(&digest);
        let sha384 = sha384_of(&stored);
        let said = crate::swarog::plugin_identity(crate::sandbox::Image { path: &stored, of_plugin: Some(&sha384), passes: true }).unwrap();
        assert!(said.is_some() && said == crate::swarog::plugin_identity(&image).unwrap(), "{said:?}");
        self.config.kernel = from_env("KOVAL_FC_KERNEL");
        self.config.firecracker = from_env("KOVAL_FC_BIN");
        digest
    }

    /// The file `name` of the archive of a job.
    fn unpacked(&self, id: &str, name: &str) -> PathBuf {
        let to = self.w.dir.join(format!("unpacked-{id}"));
        std::fs::create_dir_all(&to).unwrap();
        assert!(Command::new("tar").arg("-xzf").arg(self.w.dir.join(format!("artifacts/{id}.tar.gz"))).arg("-C").arg(&to).status().unwrap().success());
        to.join(name)
    }

    /// Writes down the merged profile of an instrumented job, as the routes do.
    fn merged(&self, id: &str, file: &Path) {
        let conn = locked(&self.w.conn);
        // Here the record may be missing.
        if crate::db::get_pgo_profile(&conn, id).unwrap().is_none() {
            crate::db::insert_pgo_profile(&conn, id, "x", "t").unwrap();
        }
        crate::db::update_pgo_merged_path(&conn, id, file.to_str().unwrap()).unwrap();
    }
}

/// A real C image as a plugin, in a real microVM: nothing but the plugin can
/// have built the program, because the server's own image is no image.
/// KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS_C=<C image with the program: plugins/c/add-program.sh>, or
/// KOVAL_TEST_C_PACKAGE and KOVAL_TEST_C_PUBLISHER (`Builds::real_plugin`).
#[test]
fn a_real_vm_builds_with_the_image_of_a_plugin() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    let digest = b.real_plugin("c", "KOVAL_FC_ROOTFS_C", "KOVAL_TEST_C");
    b.url = remote(&b.w.dir, &[("Makefile", "all: prog\n"), ("prog.c", "#include <stdio.h>\nint main(void) { puts(\"from a plugin\"); return 0; }\n")]).0;
    let id = b.builds();
    assert_eq!(b.plugins_of(&id), [digest]);
    let run = Command::new(b.unpacked(&id, "prog")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "from a plugin\n");
    // One that floods the log is not held up, and its beginning and end stay.
    let flood = "all: prog\n\t@echo FIRST LINE; yes 0123456789012345678901234567890123456789 | head -n 2000000; echo LAST LINE\n";
    b.url = remote(&b.w.dir.join("second"), &[("Makefile", flood), ("prog.c", "int main(void) { return 0; }\n")]).0;
    let id = b.builds();
    let log = b.ask("GET", &format!("/build/{id}/log")).1;
    assert!(log.contains("FIRST LINE") && log.contains("LAST LINE") && log.contains("bytes cut from the middle"), "{} bytes", log.len());
    // The words of the plugin reach the person.
    b.url = remote(&b.w.dir.join("third"), &[("Makefile", "all:\n\ttrue\n")]).0;
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("the plugin c 0.1.0 says: the build made no program"), "{} {}", d.status, d.error);
    // Profile-guided, from end to end: the program writes a profile, clang of the
    // image merges it (this computer may have another LLVM), and the second
    // build uses it.
    let program = "#include <stdio.h>\nint main(int n, char **v) { int s = 0; for (int i = 0; i < 1000 * n; i++) s += i % 7; printf(\"%d\\n\", s); return v == 0; }\n";
    b.url = remote(&b.w.dir.join("pgo"), &[("Makefile", "all: prog\n"), ("prog.c", program)]).0;
    let url = b.url.clone();
    let first = b.run_as("pgo_instrument", b.config.clone());
    assert_eq!(first.status, "done", "{}", first.error);
    assert!(Command::new(b.unpacked(&first.id, "prog")).status().unwrap().success());
    let raw: Vec<PathBuf> = std::fs::read_dir(b.w.dir.join("artifacts/pgo").join(&first.id)).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(raw.len(), 1, "{raw:?}");
    let raw = String::from_utf8(Command::new("base64").arg(&raw[0]).output().unwrap().stdout).unwrap();
    b.url = remote(&b.w.dir.join("merge"), &[("Makefile", "all:\n\tbase64 -d raw > a.profraw\n\tllvm-profdata-19 merge -o prog a.profraw\n\tchmod +x prog\n"), ("raw", &raw)]).0;
    let merged = b.unpacked(&b.builds(), "prog");
    b.merged(&first.id, &merged);
    b.url = url;
    let mut job = b.add("pgo_optimize");
    job.pgo_source_job_id = Some(first.id.clone());
    let second = b.run_job(job, b.config.clone());
    assert_eq!(second.status, "done", "{}", second.error);
    let log = b.ask("GET", &format!("/build/{}/log", second.id)).1;
    assert!(log.contains("-fprofile-instr-use=/run/in/meta/merged.profdata") && !log.contains("warning:"), "{log}");
}

/// The result is what stood there when the build ended: a program that the
/// project left running changes neither the files nor how it ended. By the
/// server's own script and by the plugin.
#[test]
fn a_real_vm_ends_what_the_project_left_running() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    let mut n = 0;
    let mut run = |b: &mut Builds, answer: &str, code: u8, last: &str| {
        n += 1;
        let goes_on = "#!/bin/sh\nwhile :; do echo $1 > /run/meta/exit_code; cp /run/in/src/answer.json /run/in/koval-out/.koval-answer.json; done\n";
        let make = format!("all: prog\n\tcp prog /run/in/koval-out/\n\techo LAST WORDS\n\tsetsid sh goes-on.sh {code} > /dev/null 2>&1 & sleep 1\n\t{last}\n");
        b.url = remote(&b.w.dir.join(format!("left{n}")), &[("Makefile", &make), ("prog.c", "int main(void) { return 0; }\n"), ("goes-on.sh", goes_on), ("answer.json", answer)]).0;
        // Named, the ordinary target is what a build without one is for.
        let mut job = b.add("standard");
        job.target = Some(crate::ctarget::X86_64.into());
        let d = b.run_job(job, b.config.clone());
        let log = b.ask("GET", &format!("/build/{}/log", d.id)).1;
        assert!(log.contains("LAST WORDS"), "{log}");
        d
    };
    let good = r#"{"protocol":0,"status":"done"}"#;
    let bad = r#"{"protocol":0,"status":"failed","message":{"text":"words of the project","args":{}}}"#;
    b.config.kernel = from_env("KOVAL_FC_KERNEL");
    b.config.firecracker = from_env("KOVAL_FC_BIN");
    b.config.rootfs_c = Some(from_env("KOVAL_FC_ROOTFS_C"));
    for plugin in [false, true] {
        if plugin {
            b.real_plugin("c", "KOVAL_FC_ROOTFS_C", "KOVAL_TEST_C");
        }
        let d = run(&mut b, bad, 2, "true");
        assert_eq!(d.status, "done", "plugin {plugin}: {}", d.error);
        let d = run(&mut b, good, 0, "exit 1");
        assert!(d.status == "failed" && !d.error.contains("words of the project") && !d.error.contains("did not understand"), "plugin {plugin}: {} {}", d.status, d.error);
        assert_eq!(d.error.contains("the plugin c 0.1.0 says: the build ended with status"), plugin, "{}", d.error);
    }
}

impl Builds {
    /// The compiler pass `swarog` with this file as its disk, authorized, for
    /// builds of this configuration.
    fn with_pass(&mut self, disk: Vec<u8>, version: &str) -> String {
        let (data, digest) = package_of("swarog", version, &pairs()[0], Some(disk), |_| {});
        let name = format!("swarog-{version}.kovalplugin");
        self.w.put(&name, &data);
        assert_eq!(self.w.import(&name).unwrap(), digest);
        self.w.act(PLUGIN, &digest, consent()).unwrap();
        self.config.pass = Some(crate::plugins::build::Image::of_drive(&self.w.conn, &self.w.store, &digest));
        digest
    }

    /// A build as the worker does it, with the pass written down for it.
    fn run_with_pass(&self) -> Done {
        let job = self.add("standard");
        let mut config = self.config.clone();
        config.pass.as_mut().unwrap().start(&self.w.conn, &job.id).unwrap();
        self.run_job(job, config)
    }
}

/// The files of a compiler pass are one more disk of the build, the last one.
#[test]
fn a_pass_is_a_disk_of_the_build() {
    let mut b = builds();
    b.builds();
    assert!(control(&b, 1, "pass").is_none() && !b.w.dir.join("pass1").exists(), "a build without a pass has no such disk");
    let mut disk = b"the pass".to_vec();
    disk.resize(1024, 0);
    let digest = b.with_pass(disk.clone(), "0.1.0");
    // Not without being written down as a user of the plugin.
    b.url = remote(&b.w.dir.join("second"), &[("Makefile", "all:\n\ttrue\n")]).0;
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("no job was written down"), "{} {}", d.status, d.error);
    let d = b.run_with_pass();
    assert_eq!((d.status.as_str(), b.plugins_of(&d.id)), ("done", vec![digest]), "{}", d.error);
    assert_eq!(std::fs::read(b.w.dir.join("pass2")).unwrap(), disk);
    assert_eq!(control(&b, 2, "pass").unwrap(), "");
    let drives: Vec<String> = std::fs::read_to_string(b.w.dir.join("drives2")).unwrap().lines().map(|l| l.split('"').nth(3).unwrap().to_string()).collect();
    assert_eq!(drives, ["rootfs", "ctl", "input", "output", "pass"]);
    // What koval-jail would refuse is said before a machine starts.
    for (size, version) in [(0, "0.1.1"), (1000, "0.1.2")] {
        b.with_pass(vec![1; size], version);
        let d = b.run_with_pass();
        assert!(d.status == "failed" && d.error.contains("cannot be a disk"), "{size}: {} {}", d.status, d.error);
    }
    assert_eq!(b.booted().len(), 2);
}

/// `pass.squashfs` in a real microVM: the build reads and starts what is on it
/// and cannot change it; one that cannot be mounted stops the build before
/// anything of the project runs. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=...
/// KOVAL_FC_BIN=... KOVAL_FC_ROOTFS_C=<a C image>
#[test]
fn a_real_vm_has_the_disk_of_the_pass() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    b.config.kernel = from_env("KOVAL_FC_KERNEL");
    b.config.firecracker = from_env("KOVAL_FC_BIN");
    b.config.rootfs_c = Some(from_env("KOVAL_FC_ROOTFS_C"));
    let (tree, image) = (b.w.dir.join("tree"), b.w.dir.join("made.squashfs"));
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(tree.join("tool"), "#!/bin/sh\necho \"int main(void) { return 42; }\"\n").unwrap();
    assert!(Command::new("chmod").arg("755").arg(tree.join("tool")).status().unwrap().success());
    assert!(Command::new("mksquashfs").args([&tree, &image]).args(["-all-root", "-no-progress", "-quiet"]).status().unwrap().success());
    b.with_pass(std::fs::read(&image).unwrap(), "0.1.0");
    let makefile = "all: prog\n\t@echo PROJECT RUNS\nprog.c:\n\t/run/pass/tool > prog.c\n\t! touch /run/pass/new\n\t! mount -o remount,rw /run/pass\n\t! sh -c 'echo x > /dev/vde' && sync\n";
    b.url = remote(&b.w.dir, &[("Makefile", makefile)]).0;
    let d = b.run_with_pass();
    assert_eq!(d.status, "done", "{}", d.error);
    assert_eq!(Command::new(b.unpacked(&d.id, "prog")).status().unwrap().code(), Some(42));
    // Whole sectors, and no file system.
    b.with_pass(vec![7; 4096], "0.1.1");
    b.url = remote(&b.w.dir.join("second"), &[("Makefile", makefile)]).0;
    let d = b.run_with_pass();
    assert!(d.status == "failed" && d.error.contains("the disk of the compiler pass cannot be used"), "{} {}", d.status, d.error);
    assert!(!d.error.contains("PROJECT RUNS"), "{}", d.error);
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
    // Not enabled: it would scan this build.
    let doctor = b.w.waiting("doctor", "0.1.0");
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
    // A count of a scanner that JSON of other programs cannot hold is kept
    // whole in the record, and signed as text.
    const LARGE: u64 = (1 << 53) + 1;
    b.w.act(PLUGIN, &doctor, consent()).unwrap();
    let mut said = b.honest(0);
    said["files"][0]["code"]["scan"]["instructions"] = json!(LARGE);
    b.says(3, &said);
    let id = b.builds();
    assert_eq!(b.record(&id)["swarog"]["scan"][0]["instructions"].as_u64(), Some(LARGE));
    let bundle = std::fs::read(crate::provenance::bundle_path(&b.w.dir.join("artifacts"), &id)).unwrap();
    let bundle: koval_provenance::bundle::Bundle = serde_json::from_slice(&bundle).unwrap();
    let statement = String::from_utf8(bundle.dsse_envelope.payload_bytes().unwrap()).unwrap();
    assert!(statement.contains(&format!("\"instructions\":\"{LARGE}\"")) && statement.contains("\"scanned_by\""), "{statement}");
    std::fs::write(keys.join("looked"), "").unwrap();
}

fn sha384_of(path: &Path) -> String {
    use sha2::Digest;
    koval_provenance::hex(&sha2::Sha384::digest(std::fs::read(path).unwrap()))
}

/// The plan of a project that wants SWARog asks the image too: one that is not
/// the authorized one is not asked, and the plugin is off.
#[test]
fn a_plan_does_not_believe_a_changed_image() {
    if no_bwrap() {
        return eprintln!("skipped: no bwrap");
    }
    let mut b = builds();
    b.url = remote(&b.w.dir, &[("Makefile", "all:\n"), ("koval.toml", "[swarog]\nenable = \"auto\"\n")]).0;
    let digest = b.w.enabled("c", "0.1.0");
    std::fs::write(b.image_of(&digest), IMAGE.replace('c', "k")).unwrap();
    let (status, plan) = b.plan();
    assert!(status == StatusCode::UNPROCESSABLE_ENTITY && plan["code"] == CODE && plan["message"].as_str().unwrap().contains("not the ones that were authorized"), "{status} {plan}");
    assert_eq!(b.w.state(&digest), Some(State::Disabled));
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
    let ask_for = |path: &Path, sha384: &str| plugin_identity(crate::sandbox::Image { path, of_plugin: Some(sha384), passes: true });
    let ask = |path: &Path| ask_for(path, &sha384_of(path));
    assert_eq!(ask(&image("good", Some(&identity("abc")))).unwrap().unwrap().commit, "abc");
    // Another image in its place is not believed, whatever it says; what was
    // read once from the right one holds.
    let (good, other) = (dir.join("good.squashfs"), image("other", Some(&identity("def"))));
    let refused = ask_for(&other, &"0".repeat(96)).unwrap_err();
    assert!(refused.starts_with(CODE) && refused.contains("not the ones that were authorized"), "{refused}");
    let sha384 = sha384_of(&good);
    std::fs::copy(&other, &good).unwrap();
    assert_eq!(ask_for(&good, &sha384).unwrap().unwrap().commit, "abc");
    assert_eq!(ask(&other).unwrap().unwrap().commit, "def");
    assert_eq!(ask(&image("none", None)), Ok(None));
    assert!(ask(&image("words", Some(&identity("a\nb")))).unwrap_err().contains("commit"));
    assert!(ask(&image("nonsense", Some("x"))).is_err());
    // Too long, or no image: an error, and never "it has none".
    let of = |path: &Path| store::file_of_image(tool, path, &sha384_of(path), IMAGE_MANIFEST, 2000);
    assert_eq!(of(&image("long", Some(&"x".repeat(3000)))), Err(Refused::Reader));
    std::fs::write(dir.join("junk"), "junk").unwrap();
    assert_eq!(of(&dir.join("junk")), Err(Refused::Reader));
    std::os::unix::fs::symlink(dir.join("good.squashfs"), dir.join("link")).unwrap();
    assert!(of(&dir.join("link")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
