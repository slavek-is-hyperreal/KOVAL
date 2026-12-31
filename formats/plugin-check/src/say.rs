//! Findings in words, for the command line and for the consent on the server.

use crate::Finding;
use koval_lang::{text, Text};
use koval_plugin_format::text::clean_line;

/// What was found, as one sentence. Words of the package are cleaned, short and
/// in quotes they cannot close.
pub fn sentence(f: &Finding) -> Text {
    let file = match f.line {
        Some(n) => format!("{}:{n}", quoted_path(&f.file)),
        None => quoted_path(&f.file),
    };
    let value = quoted(&f.value);
    match f.code {
        "refused" => match &f.text {
            Some(why) => text!("KOVAL does not take this package: {why}", why = why.clone()),
            None => text!("KOVAL does not take this package: {why}", why = koval_lang::plain::contained(&clean_line(&f.value, 300))),
        },
        "private_key" => text!("a private key is inside: {file}", file),
        "entry_missing" => text!("the program that KOVAL would start is not in the image: {file}", file),
        "no_pass_hook" => text!("no file on the drive is an LLVM pass plugin, though the plugin promises one for LLVM {value}", value),
        "wrong_llvm" => text!("the pass plugin {file} is for another LLVM than promised (promised / found: {value})", file, value),
        "unknown_llvm" => text!("it cannot be told for which LLVM the pass plugin {file} was built (promised: {value})", file, value),
        "other_plugin" => text!("this is another plugin than the one compared with, {value}", value),
        "publisher_changed" => text!("ANOTHER PUBLISHER than before, which was {value}: an id belongs to its first publisher", value),
        "new_keys" => text!("signed with other keys than the older version"),
        "older_version" => text!("NOT NEWER than the version compared with, {value}", value),
        "unsigned" => text!("not signed"),
        "signer_not_checked" => text!("the signer was not checked"),
        "not_read" => match f.value.as_str() {
            "older" => text!("the older version was not fully looked at, so \"new\" may be wrong"),
            "not_squashfs" => text!("NOT LOOKED AT, it is not a squashfs image: {file}", file),
            "no_tools" => text!("NOT LOOKED AT, bwrap and unsquashfs are needed (packages bubblewrap, squashfs-tools): {file}", file),
            "no_sandbox" => text!("NOT LOOKED AT, the sandbox (bwrap) cannot start here: {file}", file),
            "too_large" => text!("NOT LOOKED AT, it is too large to unpack here: {file}", file),
            "time" => text!("NOT LOOKED AT, there was no time left for it: {file}", file),
            "partly" => text!("only PARTLY LOOKED AT, some of it could not be unpacked or read: {file}", file),
            _ => text!("NOT LOOKED AT, it could not be unpacked: {file}", file),
        },
        "not_judged" => match f.value.as_str() {
            "too_large" => text!("NOT JUDGED, too large to read here: {file}", file),
            "total" => text!("NOT JUDGED, the package holds more than is read; from here: {file}", file),
            "limit" => text!("NOT JUDGED, the reading stopped at a limit of memory or time: much was not looked at"),
            "format" => text!("NOT JUDGED, a program of a form that cannot be read: {file}", file),
            "symbols" => text!("NOT JUDGED, the program's symbol tables disagree or are cut: {file}", file),
            "overlap" => text!("NOT JUDGED, the program's executable parts overlap or are cut: {file}", file),
            "trailing" => text!("NOT JUDGED, there are bytes after the end of the file system: {file}", file),
            "attributes" => text!("NOT JUDGED, extended file attributes (such as capabilities) are not read: {file}", file),
            _ => text!("NOT JUDGED, it could not be read: {file}", file),
        },
        "entry_network" => text!("the program that KOVAL starts uses the network: {file}", file),
        "preload" => text!("every program is made to load a library named in {file}", file),
        "no_package_list" => text!("the image has no list of its packages"),
        "script_address" => text!("a script that uses the network names {value}, not in sends_to: {file}", value, file),
        "fetch_script" => text!("a script starts {value}: {file}", value, file),
        "eval_decoded" => text!("a script runs text that it decodes: {file}", file),
        "raw_syscall" => text!("network system call past the C library, number {value}: {file}", value = koval_lang::plain::contained(&clean_line(&f.value, 60)), file),
        "packed" => text!("packed, or without section table, so it cannot be read: {file}", file),
        "c_library" if f.package == Some(false) => {
            text!("not examined: system calls in a file that exports what a C library exports, and that the image's own list of packages does NOT name: {file}", file)
        }
        "c_library" => text!("not examined: system calls in a file that exports what a C library exports: {file}", file),
        "new_permission" => text!("asks for a new permission: {value}", value),
        "new_destination" => text!("sends to a new or wider place: {value}", value),
        "new_action" => text!("a new or wider action: {value}", value),
        "new_route" => text!("a new or changed route: {value}", value),
        "changed_field" => text!("the manifest changed in: {value}", value),
        "removed_file" => text!("a file of the older version is gone: {value}", value),
        "omitted" => text!("more than are listed ({value}) in {file}", value, file),
        "network_imports" => text!("imports network functions: {file}", file),
        "dlopen" => text!("loads code while running: {file}", file),
        "ptrace" => text!("can trace other programs: {file}", file),
        "mount" => text!("can mount file systems: {file}", file),
        "unknown_syscall" => text!("system calls with a number that cannot be read: {file}", file),
        "other_machine" => text!("code for another processor: {file}", file),
        "setid" => text!("set-user-id or set-group-id: {file}", file),
        "fetcher" => text!("fetches from the network: {file}", file),
        "unpackaged" => text!("in no distribution package: {file}", file),
        "address" => text!("address {value} in {file}", value, file),
        "key_in_program" => text!("private key text inside a program: {file}", file),
        "changed_file" => text!("new or changed: {file}", file),
        _ => text!("a finding of the kind {kind}: {file}", kind = f.code, file),
    }
}

/// The name of a counted kind.
pub fn counted(kind: &str) -> Text {
    match kind {
        "network_imports" => text!("import network functions"),
        "dlopen" => text!("load code (dlopen)"),
        "ptrace" => text!("trace programs (ptrace)"),
        "mount" => text!("mount file systems"),
        "unknown_syscall" => text!("unreadable system calls"),
        "other_machine" => text!("for another processor, not examined"),
        "key_in_program" => text!("private key text inside a program"),
        "setid" => text!("set-user-id or set-group-id"),
        "fetcher" => text!("fetch from the network"),
        "unpackaged" => text!("in no distribution package"),
        "omitted" => text!("files with more findings than listed"),
        "changed_file" => text!("new or changed files"),
        _ => text!("servers not in sends_to"),
    }
}

/// A value from outside, short, in quotes it cannot close.
pub fn quoted(s: &str) -> String {
    let s = s.replace('"', "'");
    let count = s.chars().count();
    let short = if count > 60 {
        // The end of a path says more than its start.
        let tail: String = s.chars().skip(count - 28).collect();
        format!("{}...{}", clean_line(&s, 28), clean_line(&tail, 28))
    } else {
        clean_line(&s, 60)
    };
    // Last of all, so that it turns and covers nothing around it, and a person can sign a text that holds it.
    format!("\"{}\"", koval_lang::plain::contained(&short))
}

/// A path of an image: what is not ASCII is shown by its number, so that no
/// name looks like another.
pub fn quoted_path(s: &str) -> String {
    let plain: String = s.chars().map(|c| if c.is_ascii() { c.to_string() } else { c.escape_unicode().to_string() }).collect();
    quoted(&plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Level, SINGLE};

    /// These sentences stand in the text of a consent, which is signed only when all of it can be seen.
    #[test]
    fn what_was_found_can_be_seen_whole() {
        let long = "\u{5d0}".repeat(80);
        for value in ["plain", "\u{5d0}\u{5d1} 12", "a\u{301}\u{302}\u{303}\u{304}b", "\u{628}\u{64b}\u{64c}\u{64d} 7", "x\u{202e}y\u{200b}\n\u{1b}[2J", &long] {
            for code in SINGLE {
                let f = Finding { line: Some(3), value: value.into(), ..Finding::new(Level::Warning, code, value, "") };
                for lang in ["en", "pl"] {
                    let said = sentence(&f).show(koval_lang::Lang::find(lang).unwrap());
                    assert!(koval_lang::plain::is_seen_whole(&said), "{code} {lang}: {said:?}");
                }
            }
        }
    }
}
