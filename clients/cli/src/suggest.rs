//! The server's build suggestions (`build_metadata.suggestions`) for people:
//! what to build again with, as a `koval build` line and as `koval.toml`.
//! Both are made here from the fields; no line of the server's is run or shown
//! as a command, and every value is quoted.

use koval_client::lang::plain::{invisible, shell_word as quoted};
use koval_client::tr;
use serde_json::Value;

/// Whether [`block`] says the suggestions of this status, so that the server's
/// English paragraph of them is left out.
pub fn shown(s: &koval_client::JobStatusView) -> bool {
    s.build_metadata.as_ref().is_some_and(|m| block(&m["suggestions"], "ID").is_some())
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
    for (member, name) in [("cmake_args", "--cmake-arg"), ("configure_args", "--configure-arg"), ("make_args", "--make-arg"), ("meson_args", "--meson-arg"), ("blocks", "--block"), ("binaries", "--bin")] {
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

/// The tables that ask for the same: with what the file has now, when the
/// server says it.
fn toml(s: &Value) -> Vec<String> {
    let r = if s["tables"]["c"].is_object() { &s["tables"]["c"] } else { &s["request"] };
    // A JSON string without control characters is a TOML basic string.
    let text = |v: &str| Value::from(v.chars().filter(|c| !c.is_control()).collect::<String>()).to_string();
    let mut lines = Vec::new();
    if let Some(dir) = r["source_dir"].as_str() {
        lines.push(format!("source_dir = {}", text(dir)));
    }
    for member in ["cmake_args", "configure_args", "make_args", "meson_args"] {
        let list: Vec<String> = strings(&r[member]).iter().map(|v| text(v)).collect();
        if !list.is_empty() {
            lines.push(format!("{member} = [{}]", list.join(", ")));
        }
    }
    if !lines.is_empty() {
        lines.insert(0, "[c]".to_string());
    }
    if let Some(on) = s["request"]["submodules"].as_bool() {
        lines.extend(["[source]".to_string(), format!("submodules = {on}")]);
        if let Some(depth) = s["tables"]["source"]["submodule_depth"].as_u64() {
            lines.push(format!("submodule_depth = {depth}"));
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
            ("c", "cmake_args" | "configure_args" | "make_args" | "meson_args") => list(v, &|_| true)?,
            ("image", "blocks") if request["blocks"].is_array() => list(v, &opt_in)?,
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

/// `tables.fetch` as it may stand in a recipe: entries of the known keys only,
/// each with an https address and a digest or a full commit.
fn fetch_of(list: &Value) -> Option<toml::Value> {
    let hex = |v: &str, lengths: &[usize]| lengths.contains(&v.len()) && v.bytes().all(|b| b.is_ascii_hexdigit());
    let word = |v: &str, more: &[u8]| !v.is_empty() && v.len() <= ENTRY_MAX && v.bytes().all(|b| b.is_ascii_alphanumeric() || more.contains(&b));
    let entry = |e: &Value| -> Option<toml::Value> {
        let mut out = toml::Table::new();
        for (key, v) in e.as_object()? {
            let v = v.as_str()?;
            let ok = match key.as_str() {
                "name" => word(v, b"_.+-"),
                "url" | "git" => v.starts_with("https://") && v.len() <= 2048 && v.bytes().all(|b| b.is_ascii_graphic()),
                "sha256" => hex(v, &[64]),
                "sha384" => hex(v, &[96]),
                "sha512" => hex(v, &[128]),
                "commit" => hex(v, &[40, 64]),
                "subdir" => word(v, b"_.+-/"),
                _ => false,
            };
            if !ok {
                return None;
            }
            out.insert(key.clone(), v.into());
        }
        let digests = ["sha256", "sha384", "sha512"].iter().filter(|k| out.contains_key(**k)).count();
        let whole = match (out.contains_key("url"), out.contains_key("git")) {
            (true, false) => digests == 1 && !out.contains_key("commit"),
            (false, true) => digests == 0 && out.contains_key("commit"),
            _ => false,
        };
        (whole && out.contains_key("name")).then_some(out.into())
    };
    let all = list.as_array().filter(|l| !l.is_empty() && l.len() <= 32)?;
    all.iter().map(entry).collect::<Option<Vec<_>>>().map(toml::Value::Array)
}

/// The text of a recipe with the suggested options, over the other tables of
/// the recipe the job had (`earlier`), and the command that builds with it.
/// Nothing when the server's tables hold what no recipe should, or when the
/// text is longer than a recipe may be.
pub fn recipe(s: &Value, earlier: Option<&str>, file: &str) -> Option<(String, String)> {
    let mut all: toml::Table = toml::from_str(earlier.unwrap_or_default()).ok()?;
    let tables = s["tables"].as_object()?;
    let mut opt_ins = Vec::new();
    for name in ["c", "image", "source", "swarog"] {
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
    // Sources only when the answer says that the build wanted to download some.
    if let Some(list) = tables.get("fetch") {
        downloads(s).next()?;
        all.insert("fetch".to_string(), fetch_of(list)?);
    }
    let project = koval_client::text::one_line(s["project"].as_str()?);
    let git_ref = koval_client::text::one_line(s["git_ref"].as_str().unwrap_or("HEAD"));
    let text = format!("# {}\n\n{}", tr!("Suggested by KOVAL for {project} ({git_ref}). Not proven until a build with it passes.", project, git_ref), toml::to_string(&all).ok()?);
    if text.len() as u64 > crate::MAX_RECIPE_BYTES {
        return None;
    }
    Some((text, command_with(s, Some(file), &opt_ins)?))
}

fn downloads(s: &Value) -> impl Iterator<Item = &Value> {
    s["downloads"].as_array().into_iter().flatten().take(32)
}

/// The first download whose digest or commit only `--pin` can work out.
pub fn incomplete(s: &Value) -> Option<String> {
    downloads(s).find(|d| matches!(d["problem"].as_str(), Some("no_digest" | "no_commit"))).and_then(|d| d["name"].as_str()).map(koval_client::text::one_line)
}

/// What the build wanted to download, the entries of `[[fetch]]` that the
/// project's own words are enough for, and how to get a recipe.
/// `true`: a recipe is offered.
fn fetch_block(s: &Value, job: &str) -> Option<(Vec<(usize, String)>, bool)> {
    let mut out = vec![(2, tr!("The build downloads sources, and the build machine has no network. When [[fetch]] names them, the server fetches them before the build:"))];
    let (mut usable, mut to_pin) = (false, false);
    for d in downloads(s) {
        let text = |k: &str| d[k].as_str().map(koval_client::text::one_line);
        let why = match d["problem"].as_str() {
            None => tr!("address and digest are the project's own words"),
            Some("no_digest") => tr!("the project names no digest that is strong enough"),
            Some("no_commit") => tr!("the project names no commit, only {git_ref}", git_ref = text("git_ref").unwrap_or_else(|| "?".to_string())),
            Some("address") => tr!("the server cannot fetch from this address (https only, without a user name or a query): find another one of the same source"),
            Some("zip") => tr!("a zip archive: the server unpacks tar archives only; name the tar archive, or git and commit"),
            Some("no_extract") => tr!("a single file that is not unpacked (DOWNLOAD_NO_EXTRACT): the server hands over unpacked archives and git repositories only"),
            Some("external_project") => tr!("ExternalProject_Add, or FetchContent_Populate with an address: Koval cannot hand it over; only when the project has an option for a source on the disk, name it in [[fetch]] and give that option /run/in/fetched/NAME"),
            Some(other) => other.to_string(),
        };
        usable |= matches!(d["problem"].as_str(), None | Some("no_digest" | "no_commit"));
        to_pin |= matches!(d["problem"].as_str(), Some("no_digest" | "no_commit")) || (d["problem"].is_null() && d["git"].as_bool() != Some(true));
        let at = match (text("file"), d["line"].as_u64()) {
            (Some(f), Some(l)) => format!(" ({f}:{l})"),
            _ => String::new(),
        };
        out.push((4, format!("{} {} - {why}{at}", text("name")?, text("url")?)));
        if d["patched"].as_bool() == Some(true) {
            out.push((6, tr!("the project patches this source after its own download; that step is left out")));
        }
        // Not in the recipe: without an option of the project it would be fetched for nothing.
        if let (Some("external_project"), Some((algorithm, hex))) = (d["problem"].as_str(), d["digest"].as_str().and_then(|x| x.split_once(':'))) {
            let (address, digest) = if algorithm == "gitCommit" { ("git", "commit") } else { ("url", algorithm) };
            out.extend(table(&serde_json::json!({ "name": d["name"], address: d["url"], digest: hex }))?);
        }
    }
    for entry in s["tables"]["fetch"].as_array().into_iter().flatten().take(32) {
        out.extend(table(entry)?);
    }
    if usable {
        let earlier = if s["recipe"].is_object() { format!(" --recipe={EARLIER}") } else { String::new() };
        let pin = if to_pin { " --pin" } else { "" };
        out.push((4, match to_pin {
            true => tr!("To write a recipe with them. With --pin, koval downloads each archive once on this computer, works out what is missing and writes the final address; compare the digest with one the makers publish, if there is one:"),
            false => tr!("To write a recipe with them:"),
        }));
        out.push((6, format!("koval job status {}{earlier} --write-recipe=FILE{pin}", quoted_job(job)?)));
    }
    Some((out, usable))
}

/// One entry of `[[fetch]]` as `koval.toml` writes it.
fn table(entry: &Value) -> Option<Vec<(usize, String)>> {
    let text = |v: &str| Value::from(v.chars().filter(|c| !c.is_control()).collect::<String>()).to_string();
    let mut out = vec![(6, "[[fetch]]".to_string())];
    for (key, value) in entry.as_object()? {
        out.push((6, format!("{key} = {}", text(value.as_str()?))));
    }
    Some(out)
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
            "submodules_not_fetched" => {
                let name = koval_client::text::one_line(n["name"].as_str()?);
                Some(tr!("the source {name} of [[fetch]] has git submodules, which are not fetched: their directories were empty", name))
            }
            "cpu_of_build_machine" => Some(tr!("the project chooses its code by processor name, and the name was left to the build machine or does not fit the target's CPU")),
            _ => None,
        })
        .collect()
}

/// An item as a person types it: the value of `submodules` says nothing alone.
fn value_of(item: &Value) -> String {
    let value = item["value"].as_str().unwrap_or("?");
    if item["field"] == "submodules" { format!("--submodules={value}") } else { value.to_string() }
}

/// `(indent, line)`, or nothing for a document this client cannot make a
/// command from.
/// `job`: as it is typed after `koval job status`.
pub fn block(s: &Value, job: &str) -> Option<Vec<(usize, String)>> {
    let bare: Vec<(usize, String)> = strings(&s["without_submodules"])
        .into_iter()
        .take(32)
        .map(|name| (2, tr!("The source {name} of [[fetch]] has git submodules, which are not fetched: their directories were empty. That may be why the build failed; an archive that holds them would help.", name = koval_client::text::one_line(name))))
        .collect();
    let (mut fetch, recipe) = if downloads(s).next().is_some() { fetch_block(s, job)? } else { (Vec::new(), false) };
    fetch.splice(0..0, bare);
    let Some(items) = s["items"].as_array().filter(|i| !i.is_empty()) else { return (!fetch.is_empty()).then_some(fetch) };
    if recipe {
        // One recipe holds both; a command with options could not say [[fetch]].
        let mut out = fetch;
        out.push((4, tr!("The recipe also holds these options (not proven until such a build passes):")));
        out.extend(items.iter().take(32).map(|i| (6, koval_client::text::one_line(&value_of(i)))));
        return Some(out);
    }
    let command = command(s, None)?;
    let mut out = fetch;
    out.push((2, tr!("To build again with these options (not proven until such a build passes):")));
    for i in items.iter().take(32) {
        let reason = match i["reason"].as_str().unwrap_or("") {
            "feature_switch" => tr!("leaves out code for instructions the target CPU lacks"),
            "dispatch_switch" => tr!("turns off the choice of code while the program runs"),
            "cpu_variable" => tr!("names the target's processor, so that the build machine does not choose"),
            "wrong_cpu" => tr!("the target cannot run code for the processor named now, or the build machine chose it"),
            "configuration_name" => tr!("./configure wants a configuration named"),
            "build_file_below_root" => tr!("the project is in this directory, not at the root"),
            "library_not_returned" => tr!("puts the library into the program, which did not come with it"),
            "assembly_switch" => tr!("leaves out the project's own assembly, which SWARog cannot change"),
            "submodules_not_fetched" => tr!("fetches the project's git submodules: their directories were empty"),
            other => other.to_string(),
        };
        let at = match (i["file"].as_str(), i["line"].as_u64()) {
            (Some(f), Some(l)) => format!(" ({f}:{l})"),
            _ => String::new(),
        };
        out.push((4, format!("{} - {reason}{at}", value_of(i))));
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

    /// The error of a status with these suggestions, as `koval` says it.
    fn said_with(error: &str, suggestions: &Value) -> String {
        let status = json!({"status": "failed", "queued_at": "t", "started_at": null, "finished_at": null, "error_msg": error, "position": null, "build_metadata": {"suggestions": suggestions}});
        let status: koval_client::JobStatusView = serde_json::from_value(status).unwrap();
        status.reason(super::shown(&status)).unwrap().english()
    }

    #[test]
    fn the_command_and_the_table_say_the_same_request() {
        let s = doc("https://example.invalid/p", json!({"cmake_args": ["-DX_AVX2=OFF"], "source_dir": "source"}));
        assert_eq!(command(&s, None).unwrap(), "koval build https://example.invalid/p --ref=v1 --source-dir=source --cmake-arg=-DX_AVX2=OFF");
        assert_eq!(toml(&s), ["[c]", "source_dir = \"source\"", "cmake_args = [\"-DX_AVX2=OFF\"]"]);
        assert!(block(&s, "j1").unwrap().iter().any(|(_, l)| l.contains("CMakeLists.txt:3")));
    }

    #[test]
    fn submodules_are_said_as_an_option_and_as_the_table_source() {
        let mut s = doc("https://example.invalid/p", json!({"submodules": true}));
        s["items"] = json!([{"field": "submodules", "value": "true", "reason": "submodules_not_fetched", "file": ".gitmodules", "line": 2}]);
        s["tables"] = json!({"c": {}, "source": {"submodules": true}});
        let all = block(&s, "j1").unwrap();
        let has = |line: &str| all.iter().any(|(_, l)| l.starts_with(line));
        assert!(has("--submodules=true - fetches the project's git submodules") && has("koval build https://example.invalid/p --ref=v1 --submodules=true"), "{all:?}");
        assert_eq!(toml(&s), ["[source]", "submodules = true"]);
        assert!(recipe(&s, None, "r.toml").unwrap().0.contains("[source]\nsubmodules = true"));
        let asm = json!({"field": "meson_args", "value": "-Denable_asm=false", "reason": "assembly_switch"});
        assert!(value_of(&asm) == "-Denable_asm=false");
        s["items"] = json!([asm]);
        s["request"] = json!({"meson_args": ["-Denable_asm=false"]});
        s["tables"] = json!({"c": {"meson_args": ["-Denable_asm=false"]}});
        let all = block(&s, "j1").unwrap();
        assert!(all.iter().any(|(_, l)| l.contains("which SWARog cannot change")) && toml(&s) == ["[c]", "meson_args = [\"-Denable_asm=false\"]"], "{all:?}");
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
    fn downloads_are_shown_with_the_way_to_a_recipe() {
        let sha = "1".repeat(64);
        let mut s = doc("https://example.invalid/p", json!({}));
        s["items"] = json!([]);
        s["tables"] = json!({"c": {}, "fetch": [{"name": "a", "url": "https://example.com/a.tgz", "sha256": sha}]});
        s["downloads"] = json!([{"name": "a", "url": "https://example.com/a.tgz", "git": false, "digest": format!("sha256:{sha}"), "file": "CMakeLists.txt", "line": 7}]);
        let shown = |s: &Value| block(s, "j1").unwrap().into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n");
        let t = shown(&s);
        assert!(t.contains("[[fetch]]\n") && t.contains(&format!("sha256 = \"{sha}\"")) && t.contains("CMakeLists.txt:7"), "{t}");
        assert!(t.contains("koval job status j1 --write-recipe=FILE --pin") && !t.contains("koval build"), "{t}");
        assert_eq!(incomplete(&s), None);
        let (text, line) = recipe(&s, Some("[[fetch]]\nname = \"old\"\n[cache]\ndefines = true\n"), "r.toml").unwrap();
        let got: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!((got["fetch"].as_array().unwrap().len(), got["fetch"][0]["name"].as_str(), got["cache"]["defines"].as_bool()), (1, Some("a"), Some(true)), "{text}");
        assert_eq!(line, "koval build https://example.invalid/p --ref=v1 --recipe=r.toml");
        // What only the person's computer can work out, and what nobody can.
        s["downloads"][0] = json!({"name": "b", "url": "https://example.com/b", "git": true, "git_ref": "v1\u{1b}[2J", "problem": "no_commit"});
        assert_eq!(incomplete(&s).as_deref(), Some("b"));
        assert!(!shown(&s).contains('\u{1b}'));
        s["downloads"][0]["problem"] = json!("external_project");
        s["tables"]["fetch"] = Value::Null;
        assert!(!shown(&s).contains("--write-recipe"), "{}", shown(&s));
        // An entry to copy by hand; and options beside it keep their command.
        s["downloads"][0]["digest"] = json!(format!("gitCommit:{}", "a".repeat(40)));
        s["items"] = doc("https://example.invalid/p", json!({}))["items"].clone();
        s["request"] = json!({"cmake_args": ["-DX_AVX2=OFF"]});
        let t = shown(&s);
        assert!(t.contains(&format!("commit = \"{}\"", "a".repeat(40))) && t.contains("--cmake-arg=-DX_AVX2=OFF") && !t.contains("The recipe also holds"), "{t}");
        // A failed build whose fetched source has submodules: said, though nothing else is.
        let only = json!({"project": "https://example.invalid/p", "items": [], "downloads": [], "without_submodules": ["lib"]});
        assert!(shown(&only).starts_with("The source lib of [[fetch]] has git submodules"), "{}", shown(&only));
        assert_eq!(said_with("KV-X: no\nKoval suggests to look", &only), "KV-X: no");
        // Only whole entries of known keys are ever written.
        let (sha, commit) = ("1".repeat(64), "a".repeat(40));
        let good = json!({"name": "a", "url": "https://example.com/a", "sha256": sha, "subdir": "x/y"});
        let of = |s: &Value, list: Value| {
            let mut s = s.clone();
            s["tables"]["fetch"] = list;
            recipe(&s, None, "f").is_some()
        };
        assert!(of(&s, json!([good, {"name": "b", "git": "https://example.com/b", "commit": commit}])));
        for bad in [
            json!({"name": "a"}), json!([]), json!([{"name": "a"}]), json!([{"name": "a", "url": "https://example.com/a"}]), json!([{"url": "https://example.com/a", "sha256": sha}]),
            json!([{"name": "a", "url": "http://example.com/a", "sha256": sha}]), json!([{"name": "a", "url": "https://example.com/\u{202e}a", "sha256": sha}]),
            json!([{"name": "a/b", "url": "https://example.com/a", "sha256": sha}]), json!([{"name": "a", "url": "https://example.com/a", "sha256": "12"}]),
            json!([{"name": "a", "git": "https://example.com/a", "commit": "main"}]), json!([{"name": "a", "git": "https://example.com/a", "commit": commit, "sha256": sha}]),
            json!([{"name": "a", "url": "https://example.com/a", "sha256": sha, "run": "x"}]), Value::Array(vec![good.clone(); 33]),
        ] {
            assert!(!of(&s, bad.clone()), "{bad}");
        }
        // Not when the build wanted to download nothing.
        let mut silent = s.clone();
        silent["downloads"] = json!([]);
        assert!(!of(&silent, json!([good])));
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
        assert_eq!(said_with(error, &s), "KV-B0002: no");
        assert_eq!(said_with(error, &json!(null)), error);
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
