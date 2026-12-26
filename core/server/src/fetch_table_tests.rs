//! `[[fetch]]` of `koval.toml` and of a recipe against `POST /plan` and
//! `POST /build`: what is accepted, and what it changes. Nothing is downloaded
//! for a plan.

use super::recipe::{cooked, plan_json, sources};
use super::*;

const CMAKE: (&str, &str) = ("CMakeLists.txt", "project(x C)\n");
const D1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const D2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn archive(name: &str, digest: &str) -> String {
    format!("[[fetch]]\nname = \"{name}\"\nurl = \"https://example.com/{name}.tar.gz\"\nsha256 = \"{digest}\"\n")
}

fn key(v: &Value) -> String {
    v["cache"]["key"].as_str().unwrap_or_else(|| panic!("{v}")).to_string()
}

/// The plan names what would be fetched, wherever the table stands; the
/// recipe's stands for the project's whole one.
#[tokio::test]
async fn the_plan_names_every_fetched_source() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let project = archive("lib", D1);
    let (url, _) = remote(&d.0, &[CMAKE, ("koval.toml", &project)]);
    let v = plan_json(&s, &request(&url)).await;
    assert_eq!(v["fetch"], json!([{ "name": "lib", "url": "https://example.com/lib.tar.gz", "digest": format!("sha256:{D1}") }]), "{v}");
    assert_eq!(sources(&v, "fetch"), ["koval.toml"]);
    let recipe = format!("[[fetch]]\nname = \"other\"\ngit = \"https://example.com/o.git\"\ncommit = \"{COMMIT}\"\nsubdir = \"a/b\"\n");
    let v = plan_json(&s, &cooked(&url, &recipe)).await;
    assert_eq!(v["fetch"], json!([{ "name": "other", "url": "https://example.com/o.git", "digest": format!("gitCommit:{COMMIT}"), "subdir": "a/b" }]), "{v}");
    assert_eq!(sources(&v, "fetch"), ["recipe"]);
    assert!(v["warnings"].to_string().contains("the recipe's [fetch] replaces"), "{v}");
}

/// Name, address and digest are in the key; without the table it is the old one.
#[tokio::test]
async fn what_is_fetched_is_in_the_cache_key() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[CMAKE]);
    let mut keys = vec![key(&plan_json(&s, &request(&url)).await)];
    for recipe in [
        archive("lib", D1),
        archive("lib", D2),
        archive("lib2", D1),
        archive("lib", D1).replace("example.com", "example.org"),
        format!("{}subdir = \"x\"\n", archive("lib", D1)),
        archive("lib", D1) + &archive("two", D2),
    ] {
        keys.push(key(&plan_json(&s, &cooked(&url, &recipe)).await));
    }
    let different: std::collections::BTreeSet<&String> = keys.iter().collect();
    assert_eq!(different.len(), keys.len(), "{keys:?}");
    let swapped = key(&plan_json(&s, &cooked(&url, &(archive("two", D2) + &archive("lib", D1)))).await);
    assert_eq!(Some(&swapped), keys.last(), "the order changes nothing");
}

/// A recipe may come from a stranger: refused before a job is stored.
#[tokio::test]
async fn a_bad_table_is_refused_with_the_request() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[CMAKE]);
    let of = |lines: &str| format!("[[fetch]]\nname = \"lib\"\n{lines}\n");
    let sha = format!("sha256 = \"{D1}\"");
    let at = |address: &str| of(&format!("url = \"{address}\"\n{sha}"));
    let mut cases = vec![
        ("no digest", of("url = \"https://example.com/a.tgz\"")),
        ("no address", of(&sha)),
        ("a short digest", of("url = \"https://example.com/a.tgz\"\nsha256 = \"1234\"")),
        ("a weak digest", of("url = \"https://example.com/a.tgz\"\nmd5 = \"d41d8cd98f00b204e9800998ecf8427e\"")),
        ("two digests", of(&format!("url = \"https://example.com/a.tgz\"\n{sha}\nsha512 = \"{}\"", D1.repeat(2)))),
        ("a tag alone", of("git = \"https://example.com/a.git\"\ntag = \"v1\"")),
        ("a branch as commit", of("git = \"https://example.com/a.git\"\ncommit = \"main\"")),
        ("a short commit", of("git = \"https://example.com/a.git\"\ncommit = \"0123456\"")),
        ("git and url", of(&format!("git = \"https://example.com/a.git\"\ncommit = \"{COMMIT}\"\nurl = \"https://example.com/a.tgz\"\n{sha}"))),
        ("an unknown key", format!("{}branch = \"main\"\n", archive("lib", D1))),
        ("a name twice", archive("lib", D1) + &archive("LIB", D2)),
        ("a path out", format!("{}subdir = \"../x\"\n", archive("lib", D1))),
        ("an absolute path", format!("{}subdir = \"/etc\"\n", archive("lib", D1))),
    ];
    for name in ["", "a/b", "..", ".git", "-x", "a b", "a;b", "a\\u0000", "${X}", &"n".repeat(65)] {
        cases.push(("a bad name", format!("[[fetch]]\nname = \"{name}\"\nurl = \"https://example.com/a.tgz\"\n{sha}\n")));
    }
    for address in [
        "http://example.com/a.tgz", "file:///etc/passwd", "ftp://example.com/a", "https://u:p@example.com/a.tgz", "https://127.0.0.1/a.tgz",
        "https://10.0.0.1/a.tgz", "https://169.254.169.254/latest", "https://[::1]/a.tgz", "https://[::ffff:10.0.0.1]/a.tgz", "https://2130706433/a.tgz",
        "https://0x7f.1/a.tgz", "https://example.com/a.tgz?token=x", "https://example.com/a.tgz#x", "https://example.com/a b", "-x", "ext::sh -c id", "",
    ] {
        cases.push(("a bad address", at(address)));
        cases.push(("a bad repository", of(&format!("git = \"{address}\"\ncommit = \"{COMMIT}\""))));
    }
    for (what, recipe) in cases {
        let (status, v) = send(&s, Some("alice"), cooked(&url, &recipe).to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {recipe}\n{v}");
        let message = v["message"].as_str().unwrap();
        assert!(message.contains("recipe [[fetch]]") && !message.contains("u:p") && !message.contains("token"), "{what}: {message}");
    }
}

/// Only C and C++ builds in the VM take the table.
#[tokio::test]
async fn other_builds_refuse_the_table() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let lock = "version = 3\n\n[[package]]\nname = \"fx\"\nversion = \"0.1.0\"\n";
    let (url, _) = remote(&d.0, &[("Cargo.toml", RUST_MANIFEST), ("Cargo.lock", lock), ("src/main.rs", "fn main() {}\n")]);
    let (status, v) = send(&s, Some("alice"), cooked(&url, &archive("lib", D1)).to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("C and C++"), "{v}");
}

/// 32 good entries are taken, one more is not, and the message says why.
#[tokio::test]
async fn the_number_of_entries_has_a_limit() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[CMAKE]);
    let many = |n: usize| (0..n).map(|i| archive(&format!("n{i}"), D1)).collect::<String>();
    assert_eq!(plan_json(&s, &cooked(&url, &many(32))).await["fetch"].as_array().unwrap().len(), 32);
    let (status, v) = send(&s, Some("alice"), cooked(&url, &many(33)).to_string()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["message"].as_str().unwrap().contains("33 entries (at most 32)"), "{v}");
}

const SIGNED: &str = "KOVAL_TEST_SIGNED_FETCH";

/// The signed statement of a real job names what `[[fetch]]` gave it. In a
/// process of its own, because the key directory comes from the environment.
#[test]
fn the_signed_statement_of_a_job_names_its_sources() {
    let Some(root) = std::env::var_os(SIGNED).map(PathBuf::from) else {
        let d = Dir::new();
        let o = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "plan_tests::fetch_table::the_signed_statement_of_a_job_names_its_sources", "--nocapture"])
            .env(SIGNED, &d.0)
            .env("KOVAL_PROVENANCE_KEYS_DIR", d.0.join("keys"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(d.0.join("looked").is_file(), "the child ran no test");
        return;
    };
    crate::provenance::generate_keys(&root.join("keys"), false, "t").unwrap();
    let (url, _) = remote(&root, &[CMAKE]);
    let recipe = archive("lib", D1);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let key = runtime.block_on(async { key(&plan_json(&vm_server(&root), &cooked(&url, &recipe)).await) });
    let mut job = job(&url);
    job.options = serde_json::from_value(json!({ "recipe": recipe })).unwrap();
    let id = job.id.clone();
    assert_job_uses_key(&root, vm_sandbox(&root), job, &key);
    let bundle = std::fs::read(crate::provenance::bundle_path(&root.join("artifacts"), &id)).unwrap();
    let bundle: koval_provenance::bundle::Bundle = serde_json::from_slice(&bundle).unwrap();
    let statement: Value = serde_json::from_slice(&bundle.dsse_envelope.payload_bytes().unwrap()).unwrap();
    let all = statement["predicate"]["buildDefinition"]["resolvedDependencies"].as_array().unwrap();
    let want = json!({ "name": "fetch:lib", "uri": "https://example.com/lib.tar.gz", "digest": { "sha256": D1 } });
    assert!(all.contains(&want), "{all:?}");
    std::fs::write(root.join("looked"), "").unwrap();
}
