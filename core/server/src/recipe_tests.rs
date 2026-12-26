//! A recipe (`recipe` of the request) against `POST /plan`, `POST /build` and
//! real jobs. Bodies are JSON, as a client sends them.

use super::*;

const MAKE: (&str, &str) = ("Makefile", "all:\n");

fn sha384(s: &str) -> String {
    use sha2::{Digest, Sha384};
    format!("{:x}", Sha384::digest(s))
}

pub(super) fn cooked(url: &str, recipe: &str) -> Value {
    with_fields(url, json!({ "recipe": recipe }))
}

/// The `sources` of one table in the plan's `settings`.
pub(super) fn sources(plan: &Value, table: &str) -> Vec<String> {
    let all = plan["settings"].as_array().unwrap_or_else(|| panic!("no settings: {plan}"));
    let one = all.iter().find(|s| s["table"] == table).unwrap_or_else(|| panic!("no {table}: {plan}"));
    serde_json::from_value(one["sources"].clone()).unwrap()
}

pub(super) async fn plan_json(s: &Server, body: &Value) -> Value {
    let (status, v) = send(s, Some("alice"), body.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

/// Request, then recipe, then the project's file; a table is taken whole, and
/// the tables the recipe does not have stay the project's.
#[tokio::test]
async fn a_table_of_the_recipe_stands_for_the_project_s_and_the_others_stay() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let project = "[c]\nmake_args = [\"V=1\", \"W=1\"]\nsource_dir = \"a\"\n\n[[rules]]\ncflags = [\"-DPROJECT\"]\n\n[cache]\ndefines = true\n";
    let (url, _) = remote(&d.0, &[MAKE, ("a/Makefile", "all:\n"), ("koval.toml", project)]);
    let mut body = cooked(&url, "[c]\nmake_args = [\"V=2\"]\n");
    body["make_args"] = json!(["libs"]);
    let v = plan_json(&s, &body).await;
    let plan: BuildPlan = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(of_kind(&plan, "make_arg"), [pair("V=2", "recipe [c] make_args"), pair("libs", "build request (make_args)")]);
    assert!(of_kind(&plan, "source_dir").is_empty(), "[c] of the project is not used: {:?}", plan.flags);
    assert!(joined(&plan, "cflags").contains("-DPROJECT") && plan.cache_defines, "{:?}", plan.flags);
    for (table, want) in [("c", &["request", "recipe"][..]), ("rules", &["koval.toml"]), ("cache", &["koval.toml"]), ("time_travel", &["default"])] {
        assert_eq!(sources(&v, table), want, "{table}");
    }
    // The project's own [c] is gone, and that is said; nothing else is.
    let gone: Vec<&String> = plan.warnings.iter().filter(|w| w.contains("replaces the project's")).collect();
    assert!(gone.len() == 1 && gone[0].starts_with("the recipe's [c] replaces"), "{:?}", plan.warnings);
    assert_eq!(v["recipe"]["sha384"], sha384("[c]\nmake_args = [\"V=2\"]\n").as_str());

    // Rules and their flags come from the same file; an empty list is a table too.
    let v = plan_json(&s, &cooked(&url, "[[rules]]\ncpu_flags = [\"avx\"]\ncflags = [\"-DRECIPE\"]\n\n[defaults]\nhardware = false\n")).await;
    let plan: BuildPlan = serde_json::from_value(v.clone()).unwrap();
    let flags = joined(&plan, "cflags");
    assert!(flags.contains("-DRECIPE") && !flags.contains("-DPROJECT") && !flags.contains("-mavx"), "{flags}");
    assert!(of_kind(&plan, "cflags").contains(&pair("-DRECIPE", "recipe [[rules]] #1 (cpu_flags=[\"avx\"])")), "{:?}", plan.flags);
    assert_eq!((sources(&v, "rules"), sources(&v, "defaults")), (vec!["recipe".to_string()], vec!["recipe".to_string()]));
    let v = plan_json(&s, &cooked(&url, "rules = []\n")).await;
    assert!(!v.to_string().contains("-DPROJECT"), "{v}");

    // Nobody says anything: the defaults; and no recipe is named.
    let (bare, _) = remote(&d.0, &[MAKE]);
    let v = plan_json(&s, &request(&bare)).await;
    assert_eq!(sources(&v, "c"), ["default"]);
    assert!(v.get("recipe").is_none_or(Value::is_null), "{v}");
    assert_eq!(left_behind(&s), 0);
}

/// Every table works from outside, and none needs a `koval.toml` in the project.
#[tokio::test]
async fn a_recipe_alone_sets_every_table() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("code/Makefile", "all:\n")]);
    let recipe = "[c]\nsource_dir = \"code\"\nmake_args = [\"V=1\"]\n[source]\nsubmodules = true\nsubmodule_depth = 2\n[cache]\ndefines = true\n\
        [swarog]\nenable = \"auto\"\nallow = [\"fma-unfused\"]\n[swarog_ext]\nlink = [\"ct-memcmp\"]\n[time_travel]\nrun = [\"prog\"]\n[defaults]\nhardware = true\n[[rules]]\nenv = { FOO = \"1\" }\n";
    let v = plan_json(&s, &cooked(&url, recipe)).await;
    for table in ["rules", "defaults", "c", "source", "cache", "swarog", "swarog_ext", "time_travel"] {
        assert_eq!(sources(&v, table), ["recipe"], "{table}");
    }
    assert_eq!((v["link_rules"][0].as_str(), v["time_travel"]["run"][0].as_str(), v["swarog"]["allow"][0].as_str()), (Some("ct-memcmp"), Some("prog"), Some("fma-unfused")), "{v}");
}

/// `[swarog]` of a recipe only adds checking.
#[tokio::test]
async fn a_recipe_cannot_switch_the_check_off() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (strict, _) = remote(&d.0, &[MAKE, ("koval.toml", "[swarog]\nenable = \"auto\"\n")]);
    for off in [
        "enable = false",
        "enable = \"scan\"",
        "on_violation = \"warn\"",
        "enable = true\non_violation = \"warn\"",
        "exception = [{ file = \"a\", features = [\"avx2\"], reason = \"roadmap\", until = \"roadmap\" }]",
    ] {
        let (status, v) = send(&s, Some("alice"), cooked(&strict, &format!("[swarog]\n{off}\n")).to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{off}: {v}");
        assert!(v["message"].as_str().unwrap().contains("recipe [swarog]"), "{off}: {v}");
    }
    // A recipe with other tables leaves the project's policy alone.
    let (warns, _) = remote(&d.0, &[MAKE, ("koval.toml", "[swarog]\non_violation = \"warn\"\n")]);
    let key = |v: &Value| v["cache"]["key"].as_str().unwrap().to_string();
    let as_is = plan_json(&s, &request(&warns)).await;
    assert_eq!(key(&plan_json(&s, &cooked(&warns, "[cache]\ndefines = false\n")).await), key(&as_is));
    // "error" is stricter than the project's "warn"; a project's check stays on.
    assert_ne!(key(&plan_json(&s, &cooked(&warns, "[swarog]\non_violation = \"error\"\n")).await), key(&as_is));
    let (off, _) = remote(&d.0, &[MAKE, ("koval.toml", "[swarog]\nenable = false\n")]);
    let v = plan_json(&s, &cooked(&off, "[swarog]\n")).await;
    assert_eq!((v["swarog"]["mode"].as_str(), v["swarog"]["isa_scan"].as_str()), (Some("auto"), Some("after_build")), "{v}");
    assert_eq!(sources(&v, "swarog"), ["recipe", "koval.toml"]);
}

/// Every key of `[swarog]` with its value and the one that decided it.
#[tokio::test]
async fn the_plan_says_who_decided_each_key_of_swarog() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let warn = "[swarog]\non_violation = \"warn\"\nallow = [\"rtm-abort\"]\n";
    for (project, recipe, request_says, want) in [
        ("", "[cache]\n", Value::Null, "enable=auto:default on_violation=error:default"),
        (warn, "[cache]\n", Value::Null, "enable=auto:default allow=rtm-abort:koval.toml on_violation=warn:koval.toml"),
        (warn, "[swarog]\nenable = \"auto\"\non_violation = \"error\"\n", Value::Null, "enable=auto:recipe allow=rtm-abort:koval.toml on_violation=error:recipe"),
        ("[swarog]\nenable = false\n", "[swarog]\n", Value::Null, "enable=auto:recipe on_violation=error:default"),
        // The request's list wins; its "auto" changes nothing here.
        ("[swarog]\nenable = \"auto\"\n", "[swarog]\nallow = [\"rtm-abort\"]\n", json!({ "enable": "auto", "allow": ["fma-unfused"] }), "enable=auto:koval.toml allow=fma-unfused:request on_violation=error:default"),
    ] {
        let (url, _) = remote(&d.0, &[MAKE, ("koval.toml", project)]);
        let mut body = cooked(&url, recipe);
        if !request_says.is_null() {
            body["swarog"] = request_says;
        }
        let v = plan_json(&s, &body).await;
        let one = v["settings"].as_array().unwrap().iter().find(|s| s["table"] == "swarog").unwrap();
        let said: Vec<String> =
            one["keys"].as_array().unwrap().iter().map(|k| ["key", "value", "source"].map(|m| k[m].as_str().unwrap().to_string())).map(|[k, v, s]| format!("{k}={v}:{s}")).collect();
        assert_eq!(said.join(" "), want, "{project:?} {recipe:?}");
    }
}

/// Refused before anything is fetched or stored, by `/plan` and `/build` alike.
#[tokio::test]
async fn a_hostile_recipe_is_refused_at_the_door() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[MAKE]);
    let deep = |open: &str, close: &str| format!("[time_travel]\nrun = {}1{}\n", open.repeat(20_000), close.repeat(20_000 / open.len()));
    let cases: Vec<(&str, String, &str)> = vec![
        ("huge", format!("# {}\n", "x".repeat(64 * 1024)), "at most 65536 bytes"),
        ("nothing", "# only a remark\n".into(), "no table"),
        ("empty", String::new(), "no table"),
        ("not toml", "[c\n".into(), "recipe"),
        ("a table of the server", "[server]\nadmin = true\n".into(), "unknown table \"server\""),
        ("Guard switched off", "[guard]\npolicy = \"off\"\n".into(), "can only add checking"),
        ("an advisory accepted", "[guard]\nallow = [\"RUSTSEC-2026-0707\"]\n".into(), "never by a file"),
        ("a key at the top", "KOVAL_DB = \"/x\"\n".into(), "unknown table \"KOVAL_DB\""),
        ("the same table twice", "[c]\n[c]\n".into(), "recipe"),
        ("the same key twice", "[c]\nsource_dir = \"a\"\nsource_dir = \"b\"\n".into(), "recipe"),
        ("a control character", "[c]\nsource_dir = \"a\u{1b}[2J\"\n".into(), "recipe"),
        ("an escaped control character", "[c]\nsource_dir = \"a\\u001b[2J\"\n".into(), "source_dir"),
        ("out of the project", "[c]\nsource_dir = \"../x\"\n".into(), "recipe [c]: invalid source_dir"),
        ("an absolute path", "[c]\nsource_dir = \"/etc\"\n".into(), "recipe [c]: invalid source_dir"),
        ("the compiler", "[c]\nmake_args = [\"CC=/x\"]\n".into(), "recipe [c]: invalid make_args"),
        ("a prefix", "[c]\nconfigure_args = [\"--prefix=/x\"]\n".into(), "recipe [c]: invalid configure_args"),
        ("a CMAKE_ variable", "[c]\ncmake_args = [\"-DCMAKE_C_COMPILER=/x\"]\n".into(), "recipe [c]"),
        ("an unknown key of [c]", "[c]\nmake_arg = [\"V=1\"]\n".into(), "the nearest known key is \"make_args\""),
        ("a rule file", "[swarog_ext]\nlink = [\"../../etc/passwd\"]\n".into(), "recipe [swarog_ext]: link: unknown rule"),
        ("a program with a path", "[time_travel]\nrun = [\"/bin/sh\"]\n".into(), "recipe [time_travel]"),
        ("two flags in one", "[[rules]]\nmin_cores = 9999\ncflags = [\"-O2 -g\"]\n".into(), "recipe [[rules]] #1: invalid CFLAGS"),
        ("an empty flag", "[[rules]]\n[[rules]]\nldflags = [\"\"]\n".into(), "recipe [[rules]] #2: invalid LDFLAGS"),
        ("too deep a tree", "[source]\nsubmodules = true\nsubmodule_depth = 99\n".into(), "recipe [source]"),
        ("the wrong shape", "c = 3\n".into(), "recipe"),
        ("rules of the wrong shape", "rules = 3\n".into(), "recipe"),
        ("nested lists", deep("[", "]"), "recipe"),
        ("nested tables", deep("{a=", "}"), "recipe"),
        ("a long header", format!("[time_travel{}]\n", ".a".repeat(30_000)), "recipe"),
        ("a long key", format!("[time_travel]\na{} = 1\n", ".a".repeat(30_000)), "recipe"),
    ];
    for (what, recipe, want) in cases {
        for path in ["/plan", "/build"] {
            let mut r = http(Some("alice"), cooked(&url, &recipe).to_string());
            *r.uri_mut() = path.parse().unwrap();
            let answer = s.app.clone().oneshot(r).await.unwrap();
            let status = answer.status();
            let bytes = axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap();
            let v: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {what}: {v}");
            let message = v["message"].as_str().unwrap();
            assert!(message.contains(want), "{path} {what}: {message}");
            assert!(message.len() < 1000 && !message.contains('\u{1b}'), "{path} {what}: {message}");
        }
    }
    let jobs: i64 = s.state.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap();
    assert_eq!((jobs, left_behind(&s)), (0, 0));
}

/// Lists are joined: a request cannot quietly change what the recipe says. A
/// single value of the request wins.
#[tokio::test]
async fn a_name_in_the_request_and_in_the_recipe_is_refused() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[("a/Makefile", "all:\n"), ("b/Makefile", "all:\n")]);
    let mut body = cooked(&url, "[c]\nmake_args = [\"V=1\"]\nsource_dir = \"a\"\n");
    body["make_args"] = json!(["V=2"]);
    let (status, v) = send(&s, Some("alice"), body.to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("V is given more than once"), "{v}");
    body["make_args"] = json!(["W=2"]);
    body["source_dir"] = json!("b");
    let plan: BuildPlan = serde_json::from_value(plan_json(&s, &body).await).unwrap();
    assert_eq!(of_kind(&plan, "source_dir"), [pair("b", "build request (source_dir)")]);
    assert_eq!(joined(&plan, "make_arg"), "V=1 W=2");
}

/// What a project's file may not set, a recipe may not either.
#[tokio::test]
async fn the_blocked_variables_stay_blocked() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[MAKE]);
    let v = plan_json(&s, &cooked(&url, "[[rules]]\nenv = { PATH = \"/x\", LD_PRELOAD = \"/x\", KOVAL_DB = \"/x\", SWAROG_ALLOW = \"x\", OWN = \"1\" }\n")).await;
    let plan: BuildPlan = serde_json::from_value(v).unwrap();
    assert_eq!(joined(&plan, "env"), "OWN=1");
    assert_eq!(plan.warnings.iter().filter(|w| w.starts_with("recipe [[rules]] #1: the environment variable")).count(), 4, "{:?}", plan.warnings);
    // A directory that is not there is the project's side of it: found after the fetch.
    let (status, v) = send(&s, Some("alice"), cooked(&url, "[c]\nsource_dir = \"missing\"\n").to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    // So is a policy that this project's build cannot follow; it is no fault of the server.
    let plugin = swarog::PluginIdentity { swarog_version: "t".into(), commit: "t".into(), ..Default::default() };
    swarog::test_images::serve(vm_sandbox(&d.0).rootfs_c.as_deref().unwrap(), plugin);
    let (cc, _) = remote(&d.0, &[MAKE, ("koval.toml", "[[rules]]\nenv = { CC = \"tcc\" }\n")]);
    let (status, v) = send(&s, Some("alice"), cooked(&cc, "[swarog]\nenable = true\n").to_string()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert!(v["message"].as_str().unwrap().contains("[[rules]] env sets CC itself"), "{v}");
}

/// The key covers what a recipe does, not the text.
#[tokio::test(flavor = "multi_thread")]
async fn a_recipe_is_in_the_key_by_its_effect() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let (url, _) = remote(&d.0, &[MAKE]);
    let key = |v: Value| v["cache"]["key"].as_str().unwrap().to_string();
    let bare = key(plan_json(&s, &request(&url)).await);
    let by_request = key(plan_json(&s, &with_fields(&url, json!({ "make_args": ["V=1"] }))).await);
    let first = key(plan_json(&s, &cooked(&url, "[c]\nmake_args = [\"V=1\"]\n")).await);
    let remark = key(plan_json(&s, &cooked(&url, "# mine\n[c]\nmake_args = [\"V=1\"]\n")).await);
    assert_ne!(first, bare);
    assert_eq!((&first, &first), (&remark, &by_request));
    // The job itself builds with it: it ends with the artifact of that key.
    let mut job = job(&url);
    job.options = serde_json::from_value(json!({ "recipe": "# job\n[c]\nmake_args = [\"V=1\"]\n" })).unwrap();
    let (root, sandbox) = (d.0.clone(), vm_sandbox(&d.0));
    tokio::task::spawn_blocking(move || assert_job_uses_key(&root, sandbox, job, &first)).await.unwrap();
}

/// The answer to a build and the state of the job name the recipe by its digest.
#[tokio::test]
async fn the_job_says_that_a_recipe_was_used() {
    let d = Dir::new();
    let mut s = vm_server(&d.0);
    // A queue that somebody holds the other end of.
    let (queue, _jobs) = crate::queue::JobQueue::new(5);
    s.state.queue = Arc::new(queue);
    s.app = crate::router(s.state.clone());
    let recipe = "[c]\nmake_args = [\"V=1\"]\n# koval.toml from outside\n";
    let ask = |method: &str, path: String, body: String| {
        let r = Request::builder().method(method).uri(path).header(header::CONTENT_TYPE, "application/json").header(header::AUTHORIZATION, "Bearer alice");
        let app = s.app.clone();
        let r = r.body(Body::from(body)).unwrap();
        async move {
            let bytes = axum::body::to_bytes(app.oneshot(r).await.unwrap().into_body(), 1 << 20).await.unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };
    let digest = sha384(recipe);
    for (body, want) in [(cooked("https://example.invalid/p", recipe), json!(digest)), (request("https://example.invalid/p"), Value::Null)] {
        let answer = ask("POST", "/build".into(), body.to_string()).await;
        assert_eq!(answer["recipe"]["sha384"], want, "{answer}");
        let status = ask("GET", format!("/build/{}/status", answer["id"].as_str().unwrap()), String::new()).await;
        assert_eq!((status["status"].as_str(), &status["recipe"]["sha384"]), (Some("queued"), &want), "{status}");
    }
}

/// The tables KOVAL gives for a recipe ask for the same build as the options
/// they come from, also beside the project's own file and an earlier recipe.
#[tokio::test]
async fn the_tables_for_a_recipe_make_the_same_build() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let project = "[c]\nmake_args = [\"OWN=1\"]\nsource_dir = \"a\"\n[swarog]\nallow = [\"rtm-abort\"]\n[source]\nsubmodules = true\nsubmodule_depth = 2\n";
    let files = [MAKE, ("a/Makefile", "all:\n"), ("b/Makefile", "all:\n")];
    for (own, earlier, asked) in [
        ("", None, json!({ "make_args": ["V=1"], "source_dir": "b" })),
        (project, None, json!({ "make_args": ["V=1"] })),
        (project, None, json!({ "make_args": ["V=1"], "source_dir": "b", "submodules": false, "swarog": { "allow": ["fma-unfused"] } })),
        (project, None, json!({ "submodules": true, "swarog": { "enable": "auto" } })),
        (project, Some("[c]\nmake_args = [\"R=1\"]\n[swarog]\nenable = \"auto\"\non_violation = \"error\"\n"), json!({ "make_args": ["V=1"], "swarog": { "enable": "auto", "allow": ["fma-unfused"] } })),
    ] {
        let (url, _) = remote(&d.0, &[&files[..], &[("koval.toml", own)]].concat());
        let mut body = with_fields(&url, asked.clone());
        if let Some(text) = earlier {
            body["recipe"] = json!(text);
        }
        let by_options = plan_json(&s, &body).await;
        let options: schema::BuildOptions = serde_json::from_value(body.clone()).unwrap();
        let tables = crate::recipe::tables_for(&crate::recipe::Files::new(own.into(), earlier).unwrap(), &[], &options);
        let text = toml::to_string(&tables).unwrap();
        let by_recipe = plan_json(&s, &cooked(&url, &text)).await;
        assert_eq!(by_recipe["cache"]["key"], by_options["cache"]["key"], "{asked} {earlier:?}:\n{text}");
    }
}

/// What Koval or its build script sets is not a rule's to set, and the plan
/// says so; names of the project's own stay.
#[tokio::test]
async fn the_environment_of_a_rule_leaves_koval_s_own_variables_alone() {
    let d = Dir::new();
    let s = vm_server(&d.0);
    let own = "[[rules]]\nenv = { KOVAL_SOURCE_DIR = \"b\", KOVAL_AS = \"/x\", KOVAL_FETCHED_DIR = \"/x\", OUT = \"/x\", AS = \"/x\", BASH_ENV = \"x\", COMPILER_PATH = \"/x\", MAKEFLAGS = \"-n\", CFLAGS = \"-mfma\", CXXFLAGS = \"-mfma\", LDFLAGS = \"-s\", OWN = \"1\" }\n[defaults]\nhardware = false\n";
    let (c, _) = remote(&d.0, &[MAKE]);
    let v = plan_json(&s, &cooked(&c, own)).await;
    let plan: BuildPlan = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(joined(&plan, "env"), "OWN=1");
    assert_eq!(plan.warnings.iter().filter(|w| w.contains("will not be set")).count(), 11, "{:?}", plan.warnings);
    // They change nothing, so they are not in the key either.
    let same = plan_json(&s, &cooked(&c, "[[rules]]\nenv = { OWN = \"1\" }\n[defaults]\nhardware = false\n")).await;
    assert_eq!(v["cache"]["key"], same["cache"]["key"]);
    // In a Rust build nothing else gives C flags to the build scripts.
    let (rust, _) = remote(&d.0, &[("Cargo.toml", RUST_MANIFEST), ("src/main.rs", "fn main() {}\n")]);
    let plan: BuildPlan = serde_json::from_value(plan_json(&s, &cooked(&rust, "[[rules]]\nenv = { CFLAGS = \"-DX\" }\n")).await).unwrap();
    assert_eq!(joined(&plan, "env"), "CFLAGS=-DX");
}

/// A `[c]` that a build would refuse is not passed on as a recipe.
#[test]
fn no_tables_are_made_from_a_table_that_is_refused() {
    let tables = |own: &str| crate::recipe::tables_for(&crate::recipe::Files::new(own.into(), None).unwrap(), &["-DB=1".to_string()], &Default::default());
    assert_eq!(tables("[c]\ncmake_args = [\"-DA=1\"]\n"), json!({ "c": { "cmake_args": ["-DA=1", "-DB=1"] } }));
    for bad in ["cmake_args = [\"-DCMAKE_C_COMPILER=/x\"]", "make_args = [\"CC=/x\"]", "configure_args = [\"--prefix=/x\"]", "source_dir = \"..\"", "unknown = 1"] {
        assert!(tables(&format!("[c]\n{bad}\n")).is_null(), "{bad}");
    }
}
