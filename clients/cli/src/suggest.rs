//! The server's build suggestions (`build_metadata.suggestions`) for people:
//! what to build again with, as a `koval build` line and as `koval.toml`.
//! Both are made here from the fields; no line of the server's is run or shown
//! as a command, and every value is quoted.

use koval_client::tr;
use serde_json::Value;

/// How the server's English paragraph at the end of `error_msg` starts.
pub const PREFIX: &str = "\nKoval suggests";

/// `error_msg` without that paragraph, when this client shows its own.
pub fn without_server_text<'a>(error: &'a str, suggestions: &Value) -> &'a str {
    match (block(suggestions), error.rfind(PREFIX)) {
        (Some(_), Some(at)) => &error[..at],
        _ => error,
    }
}

/// A word of a POSIX shell. `None` for a text no terminal line should hold.
fn quoted(s: &str) -> Option<String> {
    if s.is_empty() || s.len() > 2048 || s.chars().any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return None;
    }
    Some(match s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:=,+@".contains(&b)) {
        true => s.to_string(),
        false => format!("'{}'", s.replace('\'', "'\\''")),
    })
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn command(s: &Value) -> Option<String> {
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
        if let Some(v) = r[member].as_str() {
            flag(name, v)?;
        }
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

/// The `[c]` table that asks for the same.
fn toml(s: &Value) -> Vec<String> {
    let r = &s["request"];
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
pub fn block(s: &Value) -> Option<Vec<(usize, String)>> {
    let items = s["items"].as_array().filter(|i| !i.is_empty())?;
    let command = command(s)?;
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
    out.push((4, tr!("The command (add --profile FILE if you gave one):")));
    out.push((6, command));
    out.push((4, tr!("Or in the project's koval.toml:")));
    out.extend(toml(s).into_iter().map(|l| (6, l)));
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
        assert_eq!(command(&s).unwrap(), "koval build https://example.invalid/p --ref=v1 --source-dir=source --cmake-arg=-DX_AVX2=OFF");
        assert_eq!(toml(&s), ["[c]", "source_dir = \"source\"", "cmake_args = [\"-DX_AVX2=OFF\"]"]);
        assert!(block(&s).unwrap().iter().any(|(_, l)| l.contains("CMakeLists.txt:3")));
    }

    #[test]
    fn the_command_is_read_back_as_the_same_request() {
        use clap::Parser;
        let request = json!({"cmake_args": ["-DA=OFF", "-DB=x,y"], "configure_args": ["--enable-x", "sandybridge"], "make_args": ["MORE=-DZ=0"],
                             "source_dir": "source", "binaries": ["a", "b"], "submodules": false, "swarog": {"enable": "auto"}});
        let line = command(&doc("https://example.invalid/p", request.clone())).unwrap();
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
        assert_eq!(command(&s).unwrap(), "koval build 'https://x.invalid/a'\\'';reboot;'\\''' --ref=v1 --make-arg='X=$(id)'");
        assert!(block(&doc("https://x.invalid/\u{1b}[2J", json!({}))).is_none());
        assert!(block(&doc("--config=/tmp/x", json!({}))).is_none());
        let error = "KV-B0002: no\nKoval suggests to build again";
        assert_eq!(without_server_text(error, &s), "KV-B0002: no");
        assert_eq!(without_server_text(error, &json!(null)), error);
    }
}
