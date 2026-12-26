//! The server's build suggestions (`build_metadata.suggestions`) for people:
//! what to build again with, as a `koval build` line and as `koval.toml`.
//! Both are made here from the fields; no line of the server's is run or shown
//! as a command, and every value is quoted.

use koval_client::lang::plain::{invisible, shell_word as quoted};
use koval_client::tr;
use serde_json::Value;

/// How the server's English paragraph at the end of `error_msg` starts.
pub const PREFIX: &str = "\nKoval suggests";

/// `error_msg` without that paragraph, when this client shows its own.
pub fn without_server_text<'a>(error: &'a str, suggestions: &Value) -> &'a str {
    match (block(suggestions, "ID"), error.rfind(PREFIX)) {
        (Some(_), Some(at)) => &error[..at],
        _ => error,
    }
}

/// A job as the person named it (`ID` or `ID --all`), or nothing to be typed.
fn quoted_job(job: &str) -> Option<&str> {
    job.bytes().all(|b| b.is_ascii_alphanumeric() || b"- _".contains(&b)).then_some(job)
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// The line that asks for the suggested build: with its options, or with a
/// recipe that holds them (then only what no recipe can say is an option).
fn command(s: &Value, recipe: Option<&str>) -> Option<String> {
    command_with(s, recipe, &[])
}

/// `opt_ins`: those of SWARog that the recipe does not hold.
fn command_with(s: &Value, recipe: Option<&str>, opt_ins: &[String]) -> Option<String> {
    let r = &s["request"];
    let mut words = vec!["koval".to_string(), "build".to_string(), quoted(s["project"].as_str().filter(|p| !p.starts_with('-'))?)?];
    let mut flag = |name: &str, value: &str| -> Option<()> {
        // `--name=value`: a value that starts with a dash stays a value.
        words.push(format!("{name}={}", quoted(value)?));
        Some(())
    };
    if let Some(git_ref) = s["git_ref"].as_str().filter(|r| *r != "HEAD") {
        flag("--ref", git_ref)?;
    }
    for (member, name) in [("target", "--target"), ("binary", "--binary"), ("source_dir", "--source-dir")] {
        if recipe.is_some() && member == "source_dir" {
            continue;
        }
        if let Some(v) = r[member].as_str() {
            flag(name, v)?;
        }
    }
    if let Some(file) = recipe {
        for v in strings(&r["binaries"]) {
            flag("--bin", v)?;
        }
        flag("--recipe", file)?;
        for v in opt_ins {
            flag("--swarog-allow", v)?;
        }
        return Some(words.join(" "));
    }
    if s["recipe"].is_object() {
        flag("--recipe", EARLIER)?;
    }
    if let Some(on) = r["submodules"].as_bool() {
        flag("--submodules", if on { "true" } else { "false" })?;
    }
    for (member, name) in [("cmake_args", "--cmake-arg"), ("configure_args", "--configure-arg"), ("make_args", "--make-arg"), ("binaries", "--bin")] {
        for v in strings(&r[member]) {
            flag(name, v)?;
        }
    }
    let enable = &r["swarog"]["enable"];
    if enable == &Value::Bool(true) || enable == "auto" {
        flag("--swarog", if enable == "auto" { "auto" } else { "true" })?;
    }
    for v in strings(&r["swarog"]["allow"]) {
        flag("--swarog-allow", v)?;
    }
    Some(words.join(" "))
}

/// Stands for the recipe a job had: the server does not know its path.
const EARLIER: &str = "RECIPE";

/// The `[c]` table that asks for the same: with what the file has now, when
/// the server says it.
fn toml(s: &Value) -> Vec<String> {
    let r = if s["tables"]["c"].is_object() { &s["tables"]["c"] } else { &s["request"] };
    // A JSON string without control characters is a TOML basic string.
    let text = |v: &str| Value::from(v.chars().filter(|c| !c.is_control()).collect::<String>()).to_string();
    let mut lines = vec!["[c]".to_string()];
    if let Some(dir) = r["source_dir"].as_str() {
        lines.push(format!("source_dir = {}", text(dir)));
    }
    for member in ["cmake_args", "configure_args", "make_args"] {
        let list: Vec<String> = strings(&r[member]).iter().map(|v| text(v)).collect();
        if !list.is_empty() {
            lines.push(format!("{member} = [{}]", list.join(", ")));
        }
    }
    lines
}

/// Most entries of a list and longest entry of one, as the server has them for
/// a request.
const LIST_MAX: usize = 64;
const ENTRY_MAX: usize = 256;

/// A key of `[swarog] allow`, such as `fma-unfused`.
pub fn opt_in(s: &str) -> bool {
    s.len() <= 40 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// One of the server's `tables` as it may stand in a recipe; `None` when it
/// holds a key, a kind of value or a character that has no place there, or a
/// `[source]` or `[swarog]` that is not about the request.
fn table_of(name: &str, table: &Value, request: &Value) -> Option<toml::Table> {
    let text = |v: &Value| v.as_str().filter(|s| s.len() <= ENTRY_MAX && !s.chars().any(invisible)).map(|s| toml::Value::from(s.to_string()));
    let list = |v: &Value, ok: &dyn Fn(&str) -> bool| {
        let all = v.as_array().filter(|l| l.len() <= LIST_MAX)?;
        all.iter().map(|v| text(v).filter(|t| t.as_str().is_some_and(ok))).collect::<Option<Vec<_>>>().map(toml::Value::Array)
    };
    let mut out = toml::Table::new();
    for (key, v) in table.as_object()? {
        let value = match (name, key.as_str()) {
            ("c", "source_dir") => text(v)?,
            ("c", "cmake_args" | "configure_args" | "make_args") => list(v, &|_| true)?,
            ("source", "submodules") => toml::Value::from(v.as_bool().filter(|_| *v == request["submodules"])?),
            ("source", "submodule_depth") => toml::Value::from(v.as_i64().filter(|d| (1..=64).contains(d))?),
            ("swarog", "enable") if request["swarog"].is_object() => match v {
                Value::Bool(true) => toml::Value::from(true),
                _ => text(v).filter(|t| t.as_str() == Some("auto"))?,
            },
            ("swarog", "allow") if request["swarog"].is_object() => list(v, &opt_in)?,
            // A recipe may only add checking.
            ("swarog", "on_violation") if request["swarog"].is_object() => text(v).filter(|t| t.as_str() == Some("error"))?,
            _ => return None,
        };
        out.insert(key.clone(), value);
    }
    Some(out)
}

/// The text of a recipe with the suggested options, over the other tables of
/// the recipe the job had (`earlier`), and the command that builds with it.
/// Nothing when the server's tables hold what no recipe should, or when the
/// text is longer than a recipe may be.
pub fn recipe(s: &Value, earlier: Option<&str>, file: &str) -> Option<(String, String)> {
    let mut all: toml::Table = toml::from_str(earlier.unwrap_or_default()).ok()?;
    let tables = s["tables"].as_object()?;
    let mut opt_ins = Vec::new();
    for name in ["c", "source", "swarog"] {
        let Some(t) = tables.get(name) else { continue };
        let mut table = table_of(name, t, &s["request"])?;
        // An opt-in can change what the program does. One that the person's
        // own recipe does not have is asked for in the command, where it shows.
        let had = all.get(name).and_then(|t| t.get("allow")).cloned();
        if let Some(allow) = table.get("allow").filter(|a| Some(*a) != had.as_ref()) {
            opt_ins = allow.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            table.remove("allow");
            if let Some(had) = had {
                table.insert("allow".to_string(), had);
            }
        }
        all.insert(name.to_string(), table.into());
    }
    let project = koval_client::text::one_line(s["project"].as_str()?);
    let git_ref = koval_client::text::one_line(s["git_ref"].as_str().unwrap_or("HEAD"));
    let text = format!("# {}\n\n{}", tr!("Suggested by KOVAL for {project} ({git_ref}). Not proven until a build with it passes.", project, git_ref), toml::to_string(&all).ok()?);
    if text.len() as u64 > crate::MAX_RECIPE_BYTES {
        return None;
    }
    Some((text, command_with(s, Some(file), &opt_ins)?))
}

/// `build_metadata.notes` in the person's language; nothing when one of them is
/// of a kind this client does not know (the server's English then stays).
pub fn notes(v: &Value) -> Option<Vec<String>> {
    let list = v.as_array().filter(|l| !l.is_empty())?;
    list.iter()
        .map(|n| match n["kind"].as_str()? {
            "library_not_returned" => {
                let (file, library) = (n["file"].as_str()?, n["library"].as_str()?);
                Some(tr!("{file} needs {library}, which is not in the result: it runs only where that library is installed", file, library))
            }
            "cpu_of_build_machine" => Some(tr!("the project chooses its code by processor name, and the name was left to the build machine or does not fit the target's CPU")),
            _ => None,
        })
        .collect()
}

/// `(indent, line)`, or nothing for a document this client cannot make a
/// command from.
/// `job`: as it is typed after `koval job status`.
pub fn block(s: &Value, job: &str) -> Option<Vec<(usize, String)>> {
    let items = s["items"].as_array().filter(|i| !i.is_empty())?;
    let command = command(s, None)?;
    let mut out = vec![(2, tr!("To build again with these options (not proven until such a build passes):"))];
    for i in items.iter().take(32) {
        let reason = match i["reason"].as_str().unwrap_or("") {
            "feature_switch" => tr!("leaves out code for instructions the target CPU lacks"),
            "dispatch_switch" => tr!("turns off the choice of code while the program runs"),
            "cpu_variable" => tr!("names the target's processor, so that the build machine does not choose"),
            "wrong_cpu" => tr!("the target cannot run code for the processor named now, or the build machine chose it"),
            "configuration_name" => tr!("./configure wants a configuration named"),
            "build_file_below_root" => tr!("the project is in this directory, not at the root"),
            "library_not_returned" => tr!("puts the library into the program, which did not come with it"),
            other => other.to_string(),
        };
        let at = match (i["file"].as_str(), i["line"].as_u64()) {
            (Some(f), Some(l)) => format!(" ({f}:{l})"),
            _ => String::new(),
        };
        out.push((4, format!("{} - {reason}{at}", i["value"].as_str().unwrap_or("?"))));
    }
    out.push((4, match s["recipe"].is_object() {
        true => tr!("The command (RECIPE is the recipe you built with; add --profile FILE if you gave one):"),
        false => tr!("The command (add --profile FILE if you gave one):"),
    }));
    out.push((6, command));
    out.push((4, tr!("Or in the project's koval.toml:")));
    out.extend(toml(s).into_iter().map(|l| (6, l)));
    if s["tables"]["c"].is_object() {
        out.push((4, tr!("Or in a recipe of your own, for `koval build --recipe FILE`. To write it:")));
        let earlier = if s["recipe"].is_object() { format!(" --recipe={EARLIER}") } else { String::new() };
        out.push((6, format!("koval job status {}{earlier} --write-recipe=FILE", quoted_job(job)?)));
    }
    if s["incomplete"].as_bool() == Some(true) {
        out.push((4, tr!("The project is large and was not searched in full.")));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(project: &str, request: Value) -> Value {
        json!({"project": project, "git_ref": "v1", "proven": false, "request": request,
               "items": [{"field": "cmake_args", "value": "-DX_AVX2=OFF", "reason": "feature_switch", "file": "CMakeLists.txt", "line": 3}]})
    }

    #[test]
    fn the_command_and_the_table_say_the_same_request() {
        let s = doc("https://example.invalid/p", json!({"cmake_args": ["-DX_AVX2=OFF"], "source_dir": "source"}));
        assert_eq!(command(&s, None).unwrap(), "koval build https://example.invalid/p --ref=v1 --source-dir=source --cmake-arg=-DX_AVX2=OFF");
        assert_eq!(toml(&s), ["[c]", "source_dir = \"source\"", "cmake_args = [\"-DX_AVX2=OFF\"]"]);
        assert!(block(&s, "j1").unwrap().iter().any(|(_, l)| l.contains("CMakeLists.txt:3")));
    }

    #[test]
    fn the_command_is_read_back_as_the_same_request() {
        use clap::Parser;
        let request = json!({"cmake_args": ["-DA=OFF", "-DB=x,y"], "configure_args": ["--enable-x", "sandybridge"], "make_args": ["MORE=-DZ=0"],
                             "source_dir": "source", "binaries": ["a", "b"], "submodules": false, "swarog": {"enable": "auto"}});
        let line = command(&doc("https://example.invalid/p", request.clone()), None).unwrap();
        // None of these needs quoting, so words are what spaces separate.
        let crate::Commands::Build { request: args, .. } = crate::Cli::try_parse_from(line.split(' ')).unwrap().command else { panic!("{line}") };
        let hardware = serde_json::from_value(json!({
            "cpu": {"flags": [], "cache_topology": "", "core_count": 1},
            "memory": {"total_bytes": 1, "available_bytes": 1, "bandwidth_mbs": 1.0},
            "storage": {"io_uring": true, "o_direct": true, "read_speed_mbs": 1.0, "write_speed_mbs": 1.0},
            "gpu": {"devices": []}
        }));
        let body = serde_json::to_value(args.into_request(hardware.unwrap())).unwrap();
        for (member, value) in request.as_object().unwrap() {
            assert_eq!(&body[member], value, "{member} of {line}");
        }
    }

    #[test]
    fn notes_are_said_here_only_when_all_are_known() {
        let known = json!({"kind": "library_not_returned", "file": "prog", "library": "libx.so.1"});
        assert!(notes(&json!([known])).unwrap()[0].starts_with("prog needs libx.so.1"));
        assert_eq!(notes(&json!([known, {"kind": "of a newer server"}])), None);
        assert_eq!((notes(&json!([])), notes(&Value::Null)), (None, None));
    }

    #[test]
    fn a_hostile_value_is_one_quoted_word_or_no_command() {
        let s = doc("https://x.invalid/a';reboot;'", json!({"make_args": ["X=$(id)"]}));
        assert_eq!(command(&s, None).unwrap(), "koval build 'https://x.invalid/a'\\'';reboot;'\\''' --ref=v1 --make-arg='X=$(id)'");
        assert!(block(&doc("https://x.invalid/\u{1b}[2J", json!({})), "j1").is_none());
        assert!(block(&doc("--config=/tmp/x", json!({})), "j1").is_none());
        let error = "KV-B0002: no\nKoval suggests to build again";
        assert_eq!(without_server_text(error, &s), "KV-B0002: no");
        assert_eq!(without_server_text(error, &json!(null)), error);
    }

    #[test]
    fn a_word_that_a_shell_or_a_reader_takes_for_another_is_quoted_or_refused() {
        for bad in ["https://example.invalid/\u{61c}x", "a\u{2060}b", "a\u{feff}b", "a\u{9b}b"] {
            assert!(command(&doc(bad, json!({})), None).is_none(), "{bad:?}");
        }
        assert_eq!(command(&doc("=sh", json!({"make_args": ["=sh"]})), None).unwrap(), "koval build '=sh' --ref=v1 --make-arg='=sh'");
    }

    #[test]
    fn a_recipe_is_written_only_from_what_a_recipe_may_hold() {
        let of = |tables: Value, request: Value| {
            let mut s = doc("https://example.invalid/p", request);
            s["tables"] = tables;
            recipe(&s, None, "r.toml").map(|r| r.0)
        };
        assert!(of(json!({"c": {"make_args": ["V=1"], "source_dir": "b"}}), json!({})).is_some());
        for c in [
            json!({"make_args": ["V=1\u{202e}x"]}), json!({"make_args": ["V=\u{9b}31m"]}), json!({"make_args": ["a\nb"]}), json!({"source_dir": "\u{61c}"}),
            json!({"unknown": true}), json!({"make_args": "V=1"}), json!({"make_args": [1]}), json!({"source_dir": ["b"]}),
            json!({"make_args": vec!["A=1"; 65]}), json!({"make_args": ["x".repeat(257)]}),
        ] {
            assert!(of(json!({"c": c}), json!({})).is_none(), "{c}");
        }
        // The other tables only as far as the request has them.
        let on = json!({"submodules": true});
        assert!(of(json!({"source": {"submodules": true, "submodule_depth": 3}}), on.clone()).unwrap().contains("submodule_depth = 3"));
        assert!(of(json!({"source": {"submodules": true}}), json!({})).is_none());
        assert!(of(json!({"source": {"submodules": true, "url": "x"}}), on).is_none());
        let auto = json!({"swarog": {"enable": "auto"}});
        assert!(of(json!({"swarog": {"enable": "auto", "on_violation": "error"}}), auto.clone()).is_some());
        assert!(of(json!({"swarog": {"enable": "auto"}}), json!({})).is_none());
        for swarog in [json!({"enable": false}), json!({"enable": "scan"}), json!({"enable": "auto", "on_violation": "warn"}), json!({"enable": "auto", "exception": []})] {
            assert!(of(json!({"swarog": swarog}), auto.clone()).is_none(), "{swarog}");
        }
        // No larger than a recipe that `koval build` reads.
        let big = format!("[cache]\nx = \"{}\"\n", "y".repeat(65_500));
        let mut s = doc("https://example.invalid/p", json!({}));
        s["tables"] = json!({"c": {"make_args": ["V=1"]}});
        assert!(recipe(&s, Some(&big), "r.toml").is_none());
    }

    /// An opt-in can change results: one that the earlier recipe does not have
    /// stands in the command, where it is seen.
    #[test]
    fn an_opt_in_of_the_job_is_in_the_command_and_not_hidden_in_the_recipe() {
        let mut s = doc("https://example.invalid/p", json!({"swarog": {"enable": "auto", "allow": ["fma-unfused"]}}));
        s["tables"] = json!({"c": {"make_args": ["V=1"]}, "swarog": {"enable": "auto", "allow": ["fma-unfused"]}});
        let (text, line) = recipe(&s, None, "r.toml").unwrap();
        assert!(!text.contains("fma-unfused") && text.contains("enable = \"auto\""), "{text}");
        assert!(line.ends_with("--recipe=r.toml --swarog-allow=fma-unfused"), "{line}");
        let (text, line) = recipe(&s, Some("[swarog]\nenable = true\nallow = [\"fma-unfused\"]\n"), "r.toml").unwrap();
        assert!(text.contains("allow = [\"fma-unfused\"]") && line.ends_with("--recipe=r.toml"), "{text}{line}");
        s["tables"]["swarog"]["allow"] = json!(["fma-unfused; reboot"]);
        assert!(recipe(&s, None, "r.toml").is_none());
    }

    #[test]
    fn a_written_recipe_keeps_the_other_tables_of_the_earlier_one() {
        let mut s = doc("https://example.invalid/p", json!({"make_args": ["V=1"], "binary": "x", "target": "i686-unknown-linux-gnu", "source_dir": "b", "swarog": {"enable": true}}));
        s["tables"] = json!({"c": {"make_args": ["R=1", "V=1"], "source_dir": "b"}, "swarog": {"enable": true}, "rules": [{"cflags": ["-Dx"]}]});
        s["recipe"] = json!({"sha384": "ab"});
        let earlier = "[c]\nmake_args = [\"R=1\"]\n[[rules]]\ncflags = [\"-O3\"]\nodd = 1\n[cache]\ndefines = true\n";
        let (text, line) = recipe(&s, Some(earlier), "my recipe.toml").unwrap();
        let got: toml::Table = toml::from_str(&text).unwrap();
        let want = "[c]\nmake_args = [\"R=1\", \"V=1\"]\nsource_dir = \"b\"\n[swarog]\nenable = true\n[[rules]]\ncflags = [\"-O3\"]\nodd = 1\n[cache]\ndefines = true\n";
        assert_eq!(got, toml::from_str::<toml::Table>(want).unwrap(), "{text}");
        let line_of = recipe(&s, None, "my recipe.toml").unwrap().1;
        assert_eq!(line_of, "koval build https://example.invalid/p --ref=v1 --target=i686-unknown-linux-gnu --binary=x --recipe='my recipe.toml'");
        assert!(line.contains("--recipe="), "{line}");
        let shown: Vec<String> = block(&s, "j1 --all").unwrap().into_iter().map(|(_, l)| l).collect();
        assert!(shown.contains(&"koval job status j1 --all --recipe=RECIPE --write-recipe=FILE".to_string()), "{shown:?}");
        assert!(shown.iter().any(|l| l.starts_with("koval build") && l.contains("--recipe=RECIPE") && l.contains("--make-arg=V=1")), "{shown:?}");
        assert!(shown.contains(&"make_args = [\"R=1\", \"V=1\"]".to_string()), "{shown:?}");
        // A server that gives no tables: nothing that could be wrong is written.
        s.as_object_mut().unwrap().remove("tables");
        assert!(recipe(&s, None, "f").is_none() && !block(&s, "j1").unwrap().iter().any(|(_, l)| l.contains("--write-recipe")));
    }
}
