//! What a command or a helper process answers is read by scripts and by other
//! parts of KOVAL: every byte of it is pinned, also where the command runs
//! code that the server runs too and that says something there.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// What differs from run to run: the folder, the port, digests, tokens, codes
/// and times.
fn steady(bytes: &[u8], dir: &Path) -> String {
    let mut text = String::from_utf8(bytes.to_vec()).expect("UTF-8").replace(dir.to_str().unwrap(), "DIR");
    if let Some((_, port)) = text.split_once("address there: http://127.0.0.1:") {
        let port = port.split_whitespace().next().unwrap().to_string();
        text = text.replace(&port, "PORT");
    }
    let mut out = String::new();
    for word in text.split_inclusive(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '+'))) {
        let end = word.chars().last().filter(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '+')));
        let body = end.map_or(word, |c| &word[..word.len() - c.len_utf8()]);
        let long_hex = body.rsplit(':').next().is_some_and(|h| h.len() >= 32 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let time = body.len() >= 19 && body.as_bytes()[10] == b'T' && body.starts_with("20");
        out += match body {
            _ if long_hex => "HEX",
            _ if time => "TIME",
            _ if body.len() >= 9 && body.split('-').all(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())) => "CODE",
            _ if body.starts_with("koval_") && body.len() > 30 => "TOKEN",
            _ => body,
        };
        out.extend(end);
    }
    // The fraction of a second has as many digits as it needs.
    let mut from = 0;
    while let Some(at) = out[from..].find("TIME.").map(|n| from + n + 4) {
        let rest = &out[at + 1..];
        let n = rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, '+' | ':'))).unwrap_or(rest.len());
        if n > 0 {
            out.replace_range(at..at + 1 + n, "");
        }
        from = at;
    }
    out
}

#[test]
fn what_commands_and_helpers_answer_stays_as_it_is() {
    let dir = Dir(std::env::temp_dir().join(format!("koval_commands_{}", uuid::Uuid::new_v4())));
    let d = &dir.0;
    for sub in ["db", "tmp", "bin", "empty", "out"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    std::fs::write(d.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n").unwrap();
    std::fs::write(d.join("file"), "no folder\n").unwrap();
    std::fs::write(d.join("roles.json"), "{}\n").unwrap();
    // A sandbox that cannot be made.
    std::fs::write(d.join("bin/bwrap"), "#!/bin/sh\necho 'bwrap: no permission' >&2\nexit 5\n").unwrap();
    std::fs::set_permissions(d.join("bin/bwrap"), std::fs::Permissions::from_mode(0o755)).unwrap();
    {
        // The database a stopped server left.
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        let mut server = c
            .env_clear()
            .envs([("PATH", "/usr/bin:/bin"), ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval"), ("KOVAL_BIND", "127.0.0.1"), ("KOVAL_PORT", "0"), ("KOVAL_PUBLIC_URL", "https://builds.example.org")])
            .envs([("TMPDIR", d.join("tmp")), ("KOVAL_DB", d.join("db/koval.db")), ("KOVAL_ARTIFACTS_DIR", d.join("artifacts")), ("KOVAL_FC_JOBS_DIR", d.join("jobs"))])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // Its socket for root is the last thing it makes before it serves.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !std::fs::read_dir(d.join("db")).unwrap().flatten().any(|e| std::os::unix::fs::FileTypeExt::is_socket(&e.file_type().unwrap())) {
            assert!(std::time::Instant::now() < end && server.try_wait().unwrap().is_none(), "the server does not serve");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        server.kill().unwrap();
        server.wait().unwrap();
        // A blocked account.
        let c = rusqlite::Connection::open(d.join("db/koval.db")).unwrap();
        c.execute(
            "INSERT INTO tokens (id, token_hash, name, created_at, is_active, issuer, subject, kind) VALUES (77, 'x', 'oidc:bob', '2026-12-31T10:00:00+00:00', 0, 'http://127.0.0.1:1/realms/koval', 'bob', 'person')",
            [],
        )
        .unwrap();
    }
    let at = |sub: &str| d.join(sub).display().to_string();
    let issuer = ("KOVAL_OIDC_ISSUER", "http://127.0.0.1:1/realms/koval");
    let (lock, empty, file, out, roles, keys) = (at("Cargo.lock"), at("empty"), at("file"), at("out"), at("roles.json"), at("keys"));
    type Case<'a> = (Vec<&'a str>, Vec<(&'a str, &'a str)>);
    let cases: Vec<Case> = vec![
        (vec!["--check-config"], vec![]),
        (vec!["--check-config"], vec![issuer]),
        (vec!["--check-config"], vec![issuer, ("KOVAL_PUBLIC_URL", "koval.example.org")]),
        (vec!["--check-config"], vec![issuer, ("KOVAL_LOG_FILE_MIB", "much")]),
        (vec!["--check-config"], vec![issuer, ("KOVAL_GUARD_POLICY", "maybe")]),
        (vec!["admin"], vec![]),
        (vec!["admin", "break-glass", "--ttl", "1y"], vec![]),
        (vec!["admin", "break-glass", "--ttl", "30m", "--print"], vec![]),
        (vec!["admin", "break-glass"], vec![("KOVAL_DB", "file")]),
        (vec!["admin", "factor", "code", "--person", "nobody"], vec![]),
        (vec!["admin", "provenance-keys"], vec![]),
        (vec!["admin", "provenance-keys", "list", "--dir", &keys], vec![]),
        (vec!["admin", "provenance-keys", "generate", "--dir", &keys], vec![]),
        (vec!["admin", "provenance-keys", "list", "--dir", &keys], vec![]),
        (vec!["admin", "provenance-keys", "revoke", "unknown", "--dir", &keys], vec![]),
        (vec!["admin", "roles", "check"], vec![]),
        (vec!["admin", "roles", "check", &roles], vec![]),
        (vec!["admin", "log", "check"], vec![]),
        (vec!["admin", "log", "check", &empty], vec![("KOVAL_LANG", "pl")]),
        (vec!["admin", "plugin", "list"], vec![]),
        (vec!["admin", "plugin", "import", "none.kovalplugin"], vec![]),
        (vec!["admin", "record"], vec![]),
        (vec!["admin", "account", "unblock", "78", "--show"], vec![]),
        (vec!["admin", "account", "unblock", "77", "--digest", "sha384:0"], vec![]),
        // Here the message comes from the event log of the server.
        (vec!["admin", "plugin", "import", "again.kovalplugin"], vec![("KOVAL_LANG", "en")]),
        (vec!["advisories-update"], vec![]),
        (vec!["advisories-update", "folder"], vec![]),
        (vec!["advisories-check"], vec![]),
        // Here the message comes from the Guard of the server.
        (vec!["advisories-check", &lock, &empty], vec![]),
        (vec!["__isa-guard"], vec![]),
        (vec!["__isa-guard", &file, "sse2"], vec![]),
        (vec!["__isa-guard", "--outputs", &empty, "what"], vec![]),
        (vec!["__isa-judge"], vec![]),
        (vec!["__isa-judge", &empty, "sse2"], vec![]),
        (vec!["__unpack", &file, &out, "1000", "10"], vec![]),
        (vec!["__unpack-apart", &file, &out, "1000", "10"], vec![("PATH", &empty)]),
        // Here the message comes from the fetching of a build.
        (vec!["__unpack-apart", &file, &out, "1000", "10"], vec![("PATH", "BIN")]),
    ];
    let mut said = String::new();
    for (args, env) in cases {
        if args.contains(&"again.kovalplugin") {
            std::fs::rename(d.join("db/log"), d.join("db/log-before")).unwrap();
            std::fs::write(d.join("db/log"), "no folder\n").unwrap();
        }
        let mut c = Command::new(env!("CARGO_BIN_EXE_server"));
        c.env_clear().current_dir(d).env("PATH", "/usr/bin:/bin").env("KOVAL_LANG", "en").env("TMPDIR", d.join("tmp"));
        // Not the whole path: the red frame breaks its lines by length.
        c.env("KOVAL_DB", "db/koval.db");
        for (k, v) in &env {
            c.env(k, if *v == "BIN" { format!("{}:/usr/bin:/bin", at("bin")) } else { v.to_string() });
        }
        let o = c.args(&args).stdin(Stdio::null()).output().unwrap();
        let set: String = env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
        said += &steady(format!("$ {set}{}\n", args.join(" ")).as_bytes(), d);
        said += &format!("exit {:?}\n", o.status.code());
        for (name, bytes) in [("stdout", &o.stdout), ("stderr", &o.stderr)] {
            for line in steady(bytes, d).split_inclusive('\n') {
                said += &format!("{name} {line:?}\n");
            }
        }
    }
    println!("{said}");
    let pinned = include_str!("commands_pinned.txt");
    for (n, (now, before)) in said.lines().zip(pinned.lines()).enumerate() {
        assert_eq!(now, before, "line {}", n + 1);
    }
    assert_eq!(said, pinned);
}
