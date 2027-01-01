//! Words of the server that people read: job states and what SWARog decided.
//! `--json` carries the server's own text.

use koval_client::client::said;
use koval_client::{lang, tr, word};
use serde_json::Value;

/// A job state (`done`, `failed`, ...) in the chosen language.
pub fn state(s: &str) -> &str {
    match s {
        "done" => word!("done"),
        "failed" => word!("failed"),
        "queued" => word!("queued"),
        "building" => word!("building"),
        "cancelling" => word!("cancelling"),
        "cancelled" => word!("cancelled"),
        other => other,
    }
}

/// The server's reason for using SWARog or not, for a reader who does not
/// know what an ISA scan is. A text this version does not know is shown as is.
/// `metadata`: where the server's own Polish stands.
pub fn swarog(decision: &str, metadata: &Value) -> String {
    const UNREAD: &str = "; some returned files were not read";
    if let Some(rest) = decision.strip_suffix(UNREAD) {
        let said = swarog(rest, metadata);
        return tr!("{said}; some returned files were not checked", said);
    }
    // With a reason in it, which is the server's own sentence too: its
    // translation of the whole then, where there is one.
    let whole = || Some(said(metadata, decision).show(lang::current())).filter(|w| w != decision);
    const NOT_APPLIED: &str = "auto: instructions outside the target, SWARog not applied: ";
    if let Some(why) = decision.strip_prefix(NOT_APPLIED) {
        return whole().unwrap_or_else(|| tr!("not used, although the program has instructions the target processor does not know: {why}", why));
    }
    const NOT_DONE: &str = "auto: the rebuild with SWARog did not happen: ";
    if let Some(why) = decision.strip_prefix(NOT_DONE) {
        return whole().unwrap_or_else(|| tr!("not used, because the second build did not finish; this result is not kept, so build again: {why}", why));
    }
    match decision {
        "enable = true: built with SWARog" => word!("used, because the settings ask for it: newer instructions were replaced"),
        "scan only: no verdict" => word!("not used; it is not clear whether the target processor knows every instruction of the program"),
        "every instruction outside the target is guarded by CPUID: SWARog not needed" => word!("not needed: the program uses newer instructions only after asking the processor"),
        "scan clean: SWARog not needed" => word!("not needed: the target processor knows every instruction of the program"),
        "scan only: instructions outside the target, SWARog not enabled" => word!("not used, although the program has instructions the target processor does not know"),
        "auto: the plain build had instructions outside the target; rebuilt with SWARog, scan clean" => word!("used: the target processor did not know some instructions; they were replaced and none are left"),
        "auto: rebuilt with SWARog; part of the result could not be checked" => word!("used: newer instructions were replaced, but part of the program could not be checked"),
        "auto: only static libraries had instructions outside the target; SWARog not applied" => word!("not needed: only static libraries, which were left out, had instructions the target processor does not know"),
        "auto: rebuilt with SWARog; only static libraries still have instructions outside the target" => word!("used: unknown instructions were replaced; static libraries that still have some were left out"),
        other => other,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts matched here are written by the server; a changed text there
    /// would silently bring the raw one back.
    #[test]
    fn the_server_still_uses_these_texts() {
        let server = include_str!("../../../core/server/src/worker.rs");
        let here = include_str!("words.rs").split("#[cfg(test)]").next().unwrap().split("pub fn swarog").nth(1).unwrap();
        let mut seen = 0;
        for line in here.lines().map(str::trim) {
            let Some((text, _)) = line.strip_prefix('"').and_then(|l| l.split_once("\" => word!(")) else { continue };
            assert!(server.contains(text), "not in the server: {text}");
            assert_ne!(swarog(text, &Value::Null), text);
            seen += 1;
        }
        assert_eq!(seen, 9);
        assert!(server.contains("auto: instructions outside the target, SWARog not applied: "));
        assert!(server.contains("auto: the rebuild with SWARog did not happen: "));
        assert_ne!(swarog("auto: the rebuild with SWARog did not happen: x", &Value::Null), "auto: the rebuild with SWARog did not happen: x");
        assert!(server.contains("; some returned files were not read"));
        let clean = "scan clean: SWARog not needed";
        let both = swarog(&format!("{clean}; some returned files were not read"), &Value::Null);
        assert!(both.starts_with(&swarog(clean, &Value::Null)) && both.ends_with("some returned files were not checked"), "{both}");
        assert_eq!(swarog("something new", &Value::Null), "something new");
    }
}
