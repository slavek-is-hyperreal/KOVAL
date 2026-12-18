//! Black-box tests of the `koval` binary. stdout is always a pipe here, so
//! these also cover non-tty detection.

use std::process::{Command, Output};

fn koval(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_koval"));
    c.args(args)
        .env_remove("KOVAL_TOKEN")
        .env_remove("KOVAL_SERVER")
        .env_remove("KOVAL_OUTPUT")
        .env_remove("NO_COLOR")
        .env("KOVAL_CONFIG", "/nonexistent-koval-test/config.json");
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().expect("run koval")
}

fn json(o: &Output) -> serde_json::Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("stdout is not one JSON doc: {e}\n{}", String::from_utf8_lossy(&o.stdout)))
}

#[test]
fn explain_json_document() {
    let o = koval(&["explain", "KV-A0002", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert_eq!(v["schema"], 1);
    assert_eq!(v["type"], "explain");
    assert_eq!(v["exit"], 6);
}

#[test]
fn missing_server_is_usage_error_exit_2() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(2));
    let v = json(&o);
    assert_eq!(v["type"], "error");
    assert_eq!(v["code"], "KV-U0002");
}

#[test]
fn missing_token_is_auth_error_exit_6() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_SERVER", "http://127.0.0.1:1")]);
    assert_eq!(o.status.code(), Some(6));
    assert_eq!(json(&o)["code"], "KV-A0001");
}

#[test]
fn unreachable_server_is_infra_exit_10() {
    let o = koval(&["job", "list", "--json"], &[("KOVAL_SERVER", "http://127.0.0.1:1"), ("KOVAL_TOKEN", "t")]);
    assert_eq!(o.status.code(), Some(10));
    let v = json(&o);
    assert_eq!(v["code"], "KV-I0002");
    assert_eq!(v["retryable"], true);
}

#[test]
fn plan_is_not_yet_implemented() {
    let o = koval(&["plan", "https://example.invalid/p.git", "--json"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-U0003");
}

#[test]
fn bad_flag_in_json_mode_is_json_error_exit_2() {
    let o = koval(&["--json", "job", "bogus"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert_eq!(json(&o)["code"], "KV-U0001");
}

#[test]
fn piped_human_output_has_no_ansi_even_with_color_auto() {
    let o = koval(&["explain", "KV-A0002"], &[("TERM", "xterm-256color")]);
    assert_eq!(o.status.code(), Some(0));
    assert!(!o.stdout.contains(&0x1b), "ANSI escape in non-tty output");
}

#[test]
fn no_color_env_beats_auto_and_color_always_overrides_it() {
    let o = koval(&["explain", "KV-A0002", "--color", "auto"], &[("NO_COLOR", "1")]);
    assert!(!o.stdout.contains(&0x1b));
    let o = koval(&["explain", "KV-A0002", "--color", "always"], &[("NO_COLOR", "1")]);
    assert!(o.stdout.contains(&0x1b));
}

#[test]
fn koval_output_env_selects_json() {
    let o = koval(&["version"], &[("KOVAL_OUTPUT", "json")]);
    assert_eq!(json(&o)["type"], "version");
}

#[test]
fn schema_command_is_a_single_json_document() {
    let o = koval(&["schema", "--json"], &[]);
    assert_eq!(o.status.code(), Some(0));
    let v = json(&o);
    assert!(v["commands"].is_array() && v["errors"].is_array() && v["exit_codes"].is_array());
}
