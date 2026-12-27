use super::*;

const LOCK: &str = r#"version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = [
 "builder",
 "helper",
 "real",
 "tester",
]

[[package]]
name = "builder"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "deep"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "helper"
version = "0.1.0"
dependencies = [
 "both 1.0.0",
]

[[package]]
name = "both"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "both"
version = "2.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "real"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "tester"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
dependencies = [
 "both 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)",
 "both 2.0.0",
 "deep",
 "real",
]
"#;

const APP: &str = r#"
[package]
name = "app"
version = "0.1.0"
[dependencies]
helper = { path = "helper" }
[target.'cfg(windows)'.dependencies]
real = "1"
[build-dependencies]
renamed = { package = "builder", version = "1" }
[dev-dependencies]
tester = "1"
"#;

const HELPER: &str = "[package]\nname = \"helper\"\nversion = \"0.1.0\"\n[dependencies]\nboth = \"1\"\n";

struct Tree(PathBuf);

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tree(files: &[(&str, &str)]) -> Tree {
    let root = std::env::temp_dir().join(format!("koval_testparts_{}", uuid::Uuid::new_v4()));
    for (name, text) in files {
        let file = root.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    Tree(root)
}

/// The names with versions; "-" when it could not be told.
fn told(files: &[(&str, &str)], lock: &str) -> String {
    let t = tree(files);
    match find(&t.0, lock) {
        None => "-".to_string(),
        Some(s) => s.into_iter().map(|p| format!("{} {}", p.0, p.1)).collect::<Vec<_>>().join(", "),
    }
}

#[test]
fn only_what_no_built_crate_reaches_is_for_tests() {
    // `real` and `both 1.0.0` are used by tests too, and by the program;
    // `builder` runs during the build.
    assert_eq!(told(&[("Cargo.toml", APP), ("helper/Cargo.toml", HELPER)], LOCK), "both 2.0.0, deep 1.0.0, tester 1.0.0");
}

#[test]
fn a_workspace_with_inherited_names() {
    let top = "[workspace]\nmembers = [\"app\", \"libs/*\"]\n[workspace.dependencies]\nhelper = { path = \"libs/helper\" }\nt = { package = \"tester\", version = \"1\" }\nreal = \"1\"\nbuilder = \"1\"\n";
    let app = "[package]\nname = \"app\"\n[dependencies]\nhelper.workspace = true\nreal = { workspace = true, optional = true }\n[build-dependencies]\nbuilder.workspace = true\n[dev-dependencies]\nt.workspace = true\n";
    let files = [("Cargo.toml", top), ("app/Cargo.toml", app), ("libs/helper/Cargo.toml", HELPER), ("libs/README", "")];
    assert_eq!(told(&files, LOCK), "both 2.0.0, deep 1.0.0, tester 1.0.0");
    // The same crate named in both ways is an ordinary one.
    let both = app.replace("[build-dependencies]", "tester = \"1\"\n[build-dependencies]");
    assert_eq!(told(&[files[0], ("app/Cargo.toml", &both), files[2]], LOCK), "");
}

/// A project that wants an ordinary crate to pass for a test part.
#[test]
fn a_project_cannot_pass_off_an_ordinary_crate() {
    let good = [("Cargo.toml", APP), ("helper/Cargo.toml", HELPER)];
    let with = |more: &[(&str, &str)]| told(&[&good[..], more].concat(), LOCK);
    let app = |from: &str, to: &str| {
        assert!(APP.contains(from), "{from}");
        told(&[("Cargo.toml", &APP.replace(from, to)), good[1]], LOCK)
    };
    // Named as a dev-dependency beside its real use, in any table and spelling.
    for table in ["[dependencies]\ntester = \"1\"", "[build-dependencies]\nx = { package = \"tester\", version = \"1\" }", "[target.x86_64-unknown-linux-gnu.dependencies]\ntester = \"1\"", "[build_dependencies]\ntester = \"1\""] {
        let text = match table.split_once('\n') {
            Some((head, line)) if APP.contains(head) => APP.replace(head, &format!("{head}\n{line}")),
            _ => format!("{APP}\n{table}\n"),
        };
        assert_eq!(told(&[("Cargo.toml", &text), good[1]], LOCK), "", "{table}");
    }
    // Through the manifest of another crate of its own.
    assert_eq!(told(&[good[0], ("helper/Cargo.toml", &format!("{HELPER}tester = \"1\"\n"))], &LOCK.replace(" \"both 1.0.0\",\n]", " \"both 1.0.0\",\n \"tester\",\n]")), "");
    // Ways to bring in a crate that the manifests do not show.
    for text in ["[patch.crates-io]\nreal = { path = \"hidden\" }", "[replace]\n\"real:1.0.0\" = { path = \"hidden\" }"] {
        assert_eq!(told(&[("Cargo.toml", &format!("{APP}\n{text}\n")), good[1]], LOCK), "-");
    }
    assert_eq!(app("[package]\n", "[package]\nworkspace = \"..\"\n"), "-");
    assert_eq!(app("path = \"helper\"", "path = \"../helper\""), "-");
    assert_eq!(app("path = \"helper\"", "path = \"helper\", base = \"x\""), "-");
    assert_eq!(app("tester = \"1\"", "tester = 1"), "-");
    assert_eq!(with(&[(".cargo/config.toml", "[build]\njobs = 2\n")]), "both 2.0.0, deep 1.0.0, tester 1.0.0");
    for config in ["paths = [\"hidden\"]", "[patch.crates-io]\nreal = { path = \"hidden\" }", "include = \"other.toml\"", "not toml"] {
        assert_eq!(with(&[(".cargo/config.toml", config)]), "-", "{config}");
        assert_eq!(with(&[(".cargo/config", config)]), "-", "{config}");
    }
    // Two manifests of one name, one that is missing, one of another workspace.
    let members = |list: &str| format!("{APP}\n[workspace]\nmembers = [{list}]\n");
    let decoy = "[package]\nname = \"app\"\n";
    assert_eq!(told(&[("Cargo.toml", &members("\"decoy\"")), good[1], ("decoy/Cargo.toml", decoy)], LOCK), "-");
    assert_eq!(told(&[("Cargo.toml", &members("\"a/*/b\"")), good[1]], LOCK), "-");
    assert_eq!(told(&[good[0]], LOCK), "-");
    assert_eq!(told(&[good[0], ("helper/Cargo.toml", &format!("{HELPER}[workspace]\n"))], LOCK), "-");
    // Lock files that say something else than the manifests, or of an old form.
    assert_eq!(told(&good, &LOCK.replace(" \"real\",\n \"tester\",\n]", " \"real\",\n \"deep\",\n \"tester\",\n]")), "-");
    assert_eq!(told(&good, &LOCK.replace("version = 4\n", "version = 4\n[root]\nname = \"x\"\n")), "-");
    assert_eq!(told(&good, &LOCK.replace(" \"deep\",\n", " \"nobody\",\n")), "-");
    // A crate that nothing leads to stays an ordinary one.
    assert_eq!(told(&good, &LOCK.replace(" \"deep\",\n", "")), "both 2.0.0, tester 1.0.0");
}

/// `KOVAL_TESTPARTS=<project>`: to be compared with `cargo tree`.
#[test]
#[ignore = "prints what it finds in a project"]
fn of_a_real_project() {
    let Some(root) = std::env::var_os("KOVAL_TESTPARTS").map(PathBuf::from) else { return };
    match find(&root, &std::fs::read_to_string(root.join("Cargo.lock")).unwrap()) {
        None => println!("TESTPART cannot be told"),
        Some(all) => all.iter().for_each(|p| println!("TESTPART {} v{}", p.0, p.1)),
    }
}
