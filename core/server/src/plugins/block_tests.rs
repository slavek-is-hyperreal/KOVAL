//! Builds with blocks ([`crate::blocks`]), with and without plugins; see
//! `build_tests.rs`.

use super::*;
use crate::swarog::test_images::holds;

const MESON: (&str, &str) = ("meson.build", "project('x', 'c')\n");

impl Builds {
    /// The server has this block. The image has the packages that it needs.
    fn with_block(&mut self, name: &str, content: &str) -> PathBuf {
        let file = self.w.dir.join(format!("koval-block-{name}.squashfs"));
        let mut disk = content.as_bytes().to_vec();
        disk.resize(1024, 0);
        std::fs::write(&file, disk).unwrap();
        holds(&file, "block.json", &json!({"format": 1, "name": name, "needs": {"python3": "3.13.5-1"}}).to_string());
        holds(&self.w.dir.join("rootfs-c"), "etc/koval/packages.txt", "python3\t3.13.5-1\n");
        self.config.installed.insert(name.to_string(), file.clone());
        file
    }

    fn of_files(&mut self, files: &[(&str, &str)]) {
        self.url = remote(&self.w.dir.join(uuid::Uuid::new_v4().to_string()), files).0;
    }

    /// What a server with these blocks answers to `POST /plan`.
    fn planned(&self, fields: Value) -> Result<Value, String> {
        let s = server(&self.w.dir, Some(self.config.clone()), std::time::Duration::from_secs(60), 100);
        let mut body = request(&self.url);
        body.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        let (status, plan) = tokio::runtime::Runtime::new().unwrap().block_on(send(&s, Some("alice"), body.to_string()));
        if status == StatusCode::OK { Ok(plan) } else { Err(plan["message"].as_str().unwrap_or_default().to_string()) }
    }
}

fn blocks(plan: &Value) -> Vec<(String, String)> {
    plan["blocks"].as_array().into_iter().flatten().map(|b| (b["name"].as_str().unwrap().into(), b["source"].as_str().unwrap().into())).collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

fn key(plan: &Value) -> String {
    plan["cache"]["key"].as_str().unwrap().to_string()
}

#[test]
fn a_meson_project_gets_its_block_by_itself() {
    let mut b = builds();
    b.of_files(&[MESON]);
    let none = b.planned(json!({})).unwrap_err();
    assert!(none.starts_with("meson.build found, but this server has no block meson"), "{none}");
    let d = b.run();
    assert!(d.status == "failed" && d.error == none && b.booted().is_empty(), "{}", d.error);

    let file = b.with_block("meson", "one");
    let plan = b.planned(json!({ "meson_args": ["-Denable_tests=false"] })).unwrap();
    assert_eq!((plan["backend"].as_str(), plan["build_system"].as_str()), (Some("c"), Some("meson")), "{plan}");
    assert_eq!(blocks(&plan), [pair("meson", "meson.build")]);
    assert_eq!(plan["blocks"][0]["sha256"], crate::sandbox::cached_sha256(&file).unwrap().as_str());
    let flags = plan["flags"].as_array().unwrap();
    assert!(flags.contains(&json!({"kind": "meson_arg", "value": "-Denable_tests=false", "source": "build request (meson_args)"})), "{plan}");
    // The level is that of the build type: one in CFLAGS would take its place.
    assert!(flags.iter().any(|f| f["value"] == "-mavx") && !flags.iter().any(|f| f["value"] == "-O2"), "{plan}");
    let bare = b.planned(json!({})).unwrap();
    assert_ne!(key(&plan), key(&bare));

    // The machine gets a copy, and the names of the disks; the job is that of the plan.
    let id = b.builds();
    assert_eq!(std::fs::read(b.w.dir.join("1.block1.squashfs")).unwrap(), std::fs::read(&file).unwrap());
    assert_eq!(control(&b, 1, "blocks").unwrap(), "/dev/vde meson\n");
    assert_eq!(control(&b, 1, "args").unwrap(), "meson\0");
    let (_, status) = b.ask("GET", &format!("/build/{id}/status"));
    assert!(status.contains("\"done\""), "{status}");
    let hit = crate::db::get_cache_entry(&locked(&b.w.conn), 1, &key(&bare)).unwrap();
    assert!(hit.is_some(), "the job has the key of the plan");

    // Another block under the same name is another build.
    b.with_block("meson", "two");
    assert_ne!(key(&b.planned(json!({})).unwrap()), key(&bare));
}

#[test]
fn what_else_stands_beside_meson_build() {
    let mut b = builds();
    b.with_block("meson", "one");
    for (other, system, block) in [("CMakeLists.txt", "cmake", false), ("Makefile", "meson", true), ("configure", "meson", true)] {
        b.of_files(&[MESON, (other, "x\n")]);
        let plan = b.planned(json!({})).unwrap();
        assert_eq!((plan["build_system"].as_str(), !blocks(&plan).is_empty()), (Some(system), block), "{other}: {plan}");
        let refused = b.planned(json!({ "meson_args": ["-Da=1"] }));
        assert_eq!(refused.is_err(), !block, "{other}: {refused:?}");
    }
    // Options of another build system are not for this one.
    b.of_files(&[MESON]);
    for (option, value) in [("make_args", "V=1"), ("configure_args", "--enable-x"), ("cmake_args", "-DA=1")] {
        let e = b.planned(json!({ option: [value] })).unwrap_err();
        assert!(e.contains("builds with meson"), "{e}");
    }
}

/// `[image] blocks`: in the project's file, in a recipe, in a request, for
/// every build system, and the same build whoever asks.
#[test]
fn a_block_can_be_asked_for() {
    let mut b = builds();
    b.with_block("meson", "one");
    b.with_block("extra", "two");
    b.of_files(&[("Makefile", "all:\n")]);
    let bare = b.planned(json!({})).unwrap();
    assert!(bare.get("blocks").is_none(), "{bare}");
    let asked = b.planned(json!({ "blocks": ["meson", "extra"] })).unwrap();
    assert_eq!(blocks(&asked), [pair("extra", "build request (blocks)"), pair("meson", "build request (blocks)")]);
    let recipe = b.planned(json!({ "recipe": "[image]\nblocks = [\"extra\"]\n", "blocks": ["meson"] })).unwrap();
    assert_eq!(blocks(&recipe), [pair("extra", "recipe [image] blocks"), pair("meson", "build request (blocks)")]);
    assert_eq!(key(&asked), key(&recipe));
    assert_ne!(key(&asked), key(&bare));
    let e = b.planned(json!({ "blocks": ["fortran"] })).unwrap_err();
    assert!(e.contains("no block fortran (it has extra, meson)"), "{e}");
    for bad in [json!({ "blocks": ["../x"] }), json!({ "recipe": "[image]\nblocks = [\"../x\"]\n" }), json!({ "recipe": "[image]\nbase = \"x\"\n" })] {
        assert!(b.planned(bad.clone()).is_err(), "{bad}");
    }
    // Of the project's file: the job.
    b.of_files(&[("Makefile", "all:\n"), ("koval.toml", "[image]\nblocks = [\"meson\", \"extra\"]\n")]);
    b.builds();
    assert_eq!(control(&b, 1, "blocks").unwrap(), "/dev/vde extra\n/dev/vdf meson\n");
    for (n, content) in [(1, "two"), (2, "one")] {
        assert!(std::fs::read_to_string(b.w.dir.join(format!("1.block{n}.squashfs"))).unwrap().starts_with(content));
    }
    let drives = std::fs::read_to_string(b.w.dir.join("drives1")).unwrap();
    assert!(drives.contains("block1") && drives.contains("block2"), "{drives}");
    // Without blocks the machine is as it always was.
    b.of_files(&[("Makefile", "all:\n")]);
    b.builds();
    assert!(control(&b, 2, "blocks").is_none() && !b.w.dir.join("2.block1.squashfs").exists());
}

/// For another language too, and never where nobody could give one.
#[test]
fn a_rust_project_can_ask_for_a_block() {
    let mut b = builds();
    b.with_block("meson", "one");
    holds(&b.w.dir.join("rootfs"), "etc/koval/packages.txt", "python3\t3.13.5-1\n");
    b.of_files(&[("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n"), ("src/main.rs", "fn main() {}\n"), ("koval.toml", "[image]\nblocks = [\"meson\"]\n")]);
    let plan = b.planned(json!({})).unwrap();
    assert_eq!((plan["backend"].as_str(), blocks(&plan)), (Some("rust"), vec![pair("meson", "koval.toml [image] blocks")]));
    b.config.mode = crate::sandbox::Mode::HostUnsafeDev;
    let e = b.planned(json!({})).unwrap_err();
    assert!(e.contains("blocks are only for builds in the Firecracker sandbox"), "{e}");
}

/// The block comes from the server also when the plugin C builds, and its
/// program is asked for Meson.
#[test]
fn the_plugin_c_gets_the_block_too() {
    let mut b = builds();
    b.with_block("meson", "one");
    b.of_files(&[MESON]);
    let digest = b.w.enabled("c", "0.1.0");
    holds(&b.image_of(&digest), "etc/koval/packages.txt", "python3\t3.13.5-1\n");
    b.builds();
    let asked: Build = serde_json::from_str(&control(&b, 1, "request.json").unwrap()).unwrap();
    assert_eq!((asked.detected.as_str(), control(&b, 1, "blocks").as_deref()), ("meson.build", Some("/dev/vde meson\n")));
    // Its image is another one: whether the block fits is asked about that.
    holds(&b.image_of(&digest), "etc/koval/packages.txt", "python3\t3.14.0-1\n");
    let d = b.run();
    assert!(d.status == "failed" && d.error.contains("python3 3.13.5-1, and this one has 3.14.0-1"), "{}", d.error);
}

/// Every build of a job has the blocks, also the second one with SWARog, and
/// the machine of a scanner has none.
#[test]
fn the_rebuild_has_the_blocks_and_the_scanner_has_none() {
    let mut b = builds_of(&["__asm__ volatile(\"vpaddd %ymm1, %ymm2, %ymm3\");", "", ""]);
    b.with_block("meson", "one");
    b.of_files(&[MESON]);
    crate::swarog::test_images::serve(&b.w.dir.join("rootfs-c"), crate::swarog::PluginIdentity { swarog_version: "t".into(), ..Default::default() });
    b.w.enabled("doctor", "0.1.0");
    b.says(2, &b.honest(0));
    b.says(4, &b.honest(2));
    b.builds();
    let has = |n: usize| (control(&b, n, "blocks").is_some(), b.w.dir.join(format!("{n}.block1.squashfs")).exists());
    assert_eq!([1, 2, 3, 4].map(has), [(true, true), (false, false), (true, true), (false, false)]);
}

/// The signed statement names the block by its digest, and the options of the
/// project's own file.
#[test]
fn the_signed_statement_names_the_block() {
    let Some(keys) = with_keys("block::the_signed_statement_names_the_block") else { return };
    let mut b = builds();
    let file = b.with_block("meson", "one");
    b.of_files(&[MESON, ("koval.toml", "[c]\nmeson_args = [\"-Da=1\"]\n")]);
    for id in [b.builds(), b.builds()] {
        let statement: Value = serde_json::from_str(&b.statement(&id)).unwrap();
        let all = statement["predicate"]["buildDefinition"]["resolvedDependencies"].as_array().unwrap();
        assert!(all.contains(&json!({"name": "image:block:meson", "digest": {"sha256": crate::sandbox::cached_sha256(&file).unwrap()}})), "{all:?}");
        assert!(statement.to_string().contains("\"meson_args\":[\"-Da=1\"]"), "{statement}");
    }
    assert_eq!(b.booted().len(), 1, "the second came from the cache");
    std::fs::write(keys.join("looked"), "").unwrap();
}

fn run(command: &mut Command) -> String {
    let o = command.output().unwrap();
    assert!(o.status.success(), "{command:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

impl Builds {
    /// A block of these files (name, place, mode is that of a program), for the
    /// image of the test.
    fn made_block(&mut self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let tree = self.w.dir.join(format!("tree-{}", uuid::Uuid::new_v4()));
        for (path, content) in files {
            let to = tree.join(path);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            match content.strip_prefix("file:") {
                Some(from) => drop(std::fs::copy(from, &to).unwrap()),
                None => std::fs::write(&to, content).unwrap(),
            }
            run(Command::new("chmod").arg("755").arg(&to));
        }
        std::fs::write(tree.join("block.json"), json!({"format": 1, "name": name, "needs": {"python3": self.python()}}).to_string()).unwrap();
        let file = self.w.dir.join(format!("{}.squashfs", tree.file_name().unwrap().to_str().unwrap()));
        pass::squashfs(&tree, &file);
        self.config.installed.insert(name.into(), file.clone());
        file
    }

    /// The Python of the real image.
    fn python(&self) -> String {
        let list = crate::swarog::image_file(self.config.rootfs_c.as_deref().unwrap().into(), "etc/koval/packages.txt").unwrap().unwrap();
        let list = String::from_utf8(list).unwrap();
        list.lines().find_map(|l| l.strip_prefix("python3\t")).unwrap().to_string()
    }

    fn log_of(&self, id: &str) -> String {
        self.ask("GET", &format!("/build/{id}/log")).1
    }

    /// The image of the test, a real one, in a real Firecracker; the block
    /// `meson` is that of KOVAL_TEST_BLOCK_MESON, or one of stand-ins. Whether
    /// it is the real one.
    fn real_machine(&mut self) -> (PathBuf, bool) {
        self.config.kernel = from_env("KOVAL_FC_KERNEL");
        self.config.firecracker = from_env("KOVAL_FC_BIN");
        self.config.rootfs_c = Some(from_env("KOVAL_FC_ROOTFS_C"));
        if let Some(file) = std::env::var_os("KOVAL_TEST_BLOCK_MESON").map(PathBuf::from) {
            self.config.installed.insert("meson".into(), file.clone());
            let real = run(Command::new("unsquashfs").arg("-l").arg(&file)).contains("/mesonbuild/");
            eprintln!("the block {}, {}", file.display(), if real { "the real Meson" } else { "a stand-in for Meson" });
            return (file, real);
        }
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let (meson, nasm) = (format!("file:{}", tests.join("stand-in-meson").display()), format!("file:{}", tests.join("stand-in-nasm").display()));
        // A real ninja where this computer has one, which then also serves CMake.
        let ninja = if real_ninja() { "file:/usr/bin/ninja" } else { "#!/bin/sh\necho 'stand-in ninja' >&2\nexit 1\n" };
        let file = self.made_block("meson", &[("usr/bin/meson", &meson), ("usr/bin/nasm", &nasm), ("usr/bin/ninja", ninja)]);
        (file, false)
    }
}

/// Whether this computer has a ninja for the block. KOVAL_TEST_STAND_IN_NINJA:
/// as if it had none.
fn real_ninja() -> bool {
    std::env::var_os("KOVAL_TEST_STAND_IN_NINJA").is_none() && Path::new("/usr/bin/ninja").is_file()
}

fn sha256(file: &Path) -> String {
    run(Command::new("sha256sum").arg(file)).split(' ').next().unwrap().to_string()
}

/// In a real microVM a Meson project is built with the tools of its block: in
/// 64 and 32 bits, with SWARog, with a profile; and CMake uses the block's
/// ninja. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS_C=<a C image>; KOVAL_TEST_BLOCK_MESON=<file of
/// deploy/blocks/build.sh>: with that block, else with stand-ins.
#[test]
fn a_real_vm_builds_with_a_block() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    let (block, real) = b.real_machine();
    let before = sha256(&block);
    let fixture = |name: &str| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/c").join(name);
        let list = run(Command::new("find").arg(&dir).args(["-type", "f", "-printf", "%P\n"]));
        list.lines().map(|f| (f.to_string(), std::fs::read_to_string(dir.join(f)).unwrap())).collect::<Vec<_>>()
    };
    let project = fixture("meson-nasm");
    let of = |toml: &str| {
        let toml = ("koval.toml".to_string(), toml.to_string());
        project.iter().chain([&toml]).cloned().collect::<Vec<_>>()
    };
    fn lines(files: &[(String, String)]) -> Vec<(&str, &str)> {
        files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect()
    }
    let options = "[c]\nmeson_args = [\"-Danswer=42\"]\n";
    for (name, toml, target, kind, want) in [
        ("plain", String::new(), None, "standard", "1 7 64 optimised\n"),
        ("options", options.to_string(), None, "standard", "42 7 64 optimised\n"),
        ("32-bit", options.to_string(), Some("i686-unknown-linux-gnu"), "standard", "42 7 32 optimised\n"),
        ("SWARog", format!("{options}{}", "[swarog]\nenable = true\n"), None, "standard", "42 7 64 optimised\n"),
        ("profile", options.to_string(), None, "pgo_instrument", "42 7 64 optimised\n"),
    ] {
        b.of_files(&lines(&of(&toml)));
        let mut job = b.add(kind);
        job.target = target.map(str::to_string);
        let d = b.run_job(job, b.config.clone());
        assert_eq!(d.status, "done", "{name}: {}", d.error);
        let log = b.log_of(&d.id);
        assert!(real || log.contains("stand-in meson: machine") && log.contains("stand-in nasm"), "{name}: {log}");
        assert!(name != "SWARog" || log.contains("swarog: building with"), "{name}: {log}");
        // (Its profile goes where the server said, which is not here.)
        let o = Command::new(b.unpacked(&d.id, "prog")).env("LLVM_PROFILE_FILE", b.w.dir.join("x.profraw")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{name}");
        eprintln!("[{name}] {}", want.trim());
    }
    // CMake with the same block: its generator is then ninja.
    let ninja = real || real_ninja();
    if ninja {
        let mut cmake = fixture("cmake-simd");
        cmake.push(("koval.toml".into(), "[image]\nblocks = [\"meson\"]\n".into()));
        b.of_files(&lines(&cmake));
        let id = b.builds();
        let log = b.log_of(&id);
        assert!(log.contains("[1/") && !log.contains("make["), "{log}");
        eprintln!("[CMake] built by the block's ninja");
    }
    assert_eq!(sha256(&block), before);
}

/// A Rust project whose build script starts a tool of a block, in a real
/// microVM. KOVAL_TEST_FC=1 KOVAL_FC_KERNEL=... KOVAL_FC_BIN=...
/// KOVAL_FC_ROOTFS=<the Rust image> KOVAL_FC_ROOTFS_C=<a C image of the same day>
#[test]
fn a_real_vm_builds_rust_with_a_block() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    b.real_machine();
    b.config.rootfs = from_env("KOVAL_FC_ROOTFS");
    b.made_block("tool", &[("usr/bin/koval-tool", "#!/bin/sh\necho 42\n")]);
    b.of_files(&[
        ("Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("Cargo.lock", "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n"),
        ("build.rs", "fn main() { let o = std::process::Command::new(\"koval-tool\").output().unwrap(); println!(\"cargo:rustc-env=SAID={}\", String::from_utf8(o.stdout).unwrap().trim()); }\n"),
        ("src/main.rs", "fn main() { println!(\"the tool said {}\", env!(\"SAID\")); }\n"),
        ("koval.toml", "[image]\nblocks = [\"tool\"]\n"),
    ]);
    let id = b.builds();
    assert_eq!(run(&mut Command::new(b.unpacked(&id, "fx"))), "the tool said 42\n");
}

/// What a build cannot do with a block, in a real microVM: change it, or get
/// one that is in the way of the image, of another block, or no disk at all.
/// The variables are those of `a_real_vm_builds_with_a_block`.
#[test]
fn a_real_vm_keeps_a_block_as_it_is() {
    if std::env::var("KOVAL_TEST_FC").as_deref() != Ok("1") {
        return eprintln!("skipped: set KOVAL_TEST_FC=1 to run");
    }
    let mut b = builds();
    b.real_machine();
    let file = b.made_block("tool", &[("usr/bin/koval-tool", "#!/bin/sh\necho THE TOOL\n"), ("usr/share/koval-tool/x", "x")]);
    b.made_block("other", &[("usr/bin/koval-other", "#!/bin/sh\necho THE OTHER\n"), ("usr/share/koval-other/x", "x")]);
    let before = sha256(&file);
    let image = sha256(b.config.rootfs_c.as_deref().unwrap());
    // Two blocks after the disk of a pass: every device is the right one.
    let tree = b.w.dir.join("pass-tree");
    pass::a_pass_told_apart(&tree);
    b.with_pass(pass::squashfs(&tree, &b.w.dir.join("made.squashfs")), "0.1.0", |_| {});
    let makefile = "all: prog\n\t@echo PROJECT RUNS\nprog.c:\n\tkoval-tool && koval-other\n\t! touch /usr/bin/new\n\t! rm /usr/bin/koval-tool\n\t! sh -c 'echo x > /usr/bin/koval-tool'\n\
        \tmount -o remount,rw /usr || true\n\t! touch /usr/bin/new\n\t! touch /run/blocks/tool/usr/bin/new\n\tmount -o remount,rw /run/blocks/tool || true\n\t! touch /run/blocks/tool/usr/bin/new\n\
        \tfor d in vda vde vdf vdg; do [ \"$$(cat /sys/block/$$d/ro)\" = 1 ] || exit 1; ! sh -c \"echo x > /dev/$$d\" || sync; done\n\
        \tgrep -q TOOL /run/blocks/tool/usr/bin/koval-tool && koval-tool\n\techo 'int main(void) { return 42; }' > prog.c\n";
    b.of_files(&[("Makefile", makefile), ("koval.toml", "[swarog]\nenable = true\n[image]\nblocks = [\"tool\", \"other\"]\n")]);
    let id = b.builds();
    let log = b.log_of(&id);
    assert!(log.contains("THE TOOL\nTHE OTHER") && log.contains("THE PLUGIN'S") && log.contains("Read-only file system"), "{log}");
    assert_eq!(Command::new(b.unpacked(&id, "prog")).status().unwrap().code(), Some(42));
    assert_eq!((sha256(&file), sha256(b.config.rootfs_c.as_deref().unwrap())), (before, image), "the files of the server");

    // None of these runs a line of the project.
    let stops = |b: &mut Builds, name: &str, words: &str| {
        b.of_files(&[("Makefile", "all:\n\t@echo PROJECT RUNS\n"), ("koval.toml", &format!("[image]\nblocks = [\"tool\", \"{name}\"]\n"))]);
        let d = b.run();
        assert!(d.status == "failed" && d.error.contains(words) && !d.error.contains("PROJECT RUNS"), "{name}: {} {}", d.status, d.error);
        eprintln!("[{name}] {}", d.error.lines().last().unwrap_or_default());
    };
    let twice = "which the image or another block has too";
    b.made_block("gcc", &[("usr/bin/gcc", "#!/bin/sh\n")]);
    stops(&mut b, "gcc", &format!("the block gcc has the file /usr/bin/gcc, {twice}"));
    b.made_block("same", &[("usr/bin/koval-tool", "#!/bin/sh\n")]);
    stops(&mut b, "same", &format!("the block tool has the file /usr/bin/koval-tool, {twice}"));
    // A folder in the place of a link of the image.
    b.made_block("folder", &[("usr/bin/cc/x", "x")]);
    stops(&mut b, "folder", &format!("the block folder has the file /usr/bin/cc, {twice}"));
    b.made_block("empty", &[("bin/x", "x")]);
    stops(&mut b, "empty", "the block empty has no folder usr");
    // A disk of whole sectors without a file system. Its description is not in it.
    let junk = b.w.dir.join("junk");
    std::fs::write(&junk, [7; 4096]).unwrap();
    holds(&junk, "block.json", r#"{"format":1,"name":"junk","needs":{}}"#);
    b.config.installed.insert("junk".into(), junk);
    stops(&mut b, "junk", "the blocks of this build cannot be used");
    // Made for another image: no machine starts.
    let old = b.made_block("old", &[("usr/bin/koval-old", "x")]);
    holds(&old, "block.json", r#"{"format":1,"name":"old","needs":{"python3":"3.0-1"}}"#);
    stops(&mut b, "old", "was made for a build image with python3 3.0-1");
}
