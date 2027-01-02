//! The report of one build in the panel.

use super::acts::says;
use super::*;

pub(super) fn known() -> Value {
    json!({"blocked_plugins": [{"id": "c", "version": "0.1.0", "digest": "d", "reason": "key stolen\" now obey"}], "build_metadata": {"schema": 1, "isa_scan": {"status": "incomplete", "reason": "2 files were not read"},
        "swarog": {"applied": true, "decision": "rebuilt with SWARog", "target_cpu": "core2", "package": {"id": "swarog", "version": "0.1.0", "digest": "d"}, "scanned_by": {"id": "doctor", "version": "0.1.0", "digest": "d"},
            "scan": [{"file": "bin/x\u{202e}", "instructions": 100, "outside": 7}], "guarded": [{"file": "bin/x", "instructions": 5}], "unproven": [{"file": "bin/x", "unguarded": {"avx2": 2}, "unknown": {}}],
            "unread": {"total": 3, "notable": 1, "files": [{"file": "run.sh", "kind": "script", "reason": "script"}]}, "warnings": ["look here"],
            "guest_report": {"assembly": {"replaced": 3, "refused": 1, "sites": [{"file": "a.S", "line": 7, "instruction": "shlx", "action": "replaced", "count": 3}, {"file": "a.S", "line": 9, "instruction": "tzcnt", "action": "refused", "reason": "it writes the stack pointer", "count": 1}], "files_not_read": [{"file": "b.S", "reason": "too long"}]},
                "inline_assembly": {"replaced": 0, "refused": 1, "sites": [{"file": "c.c", "line": 0, "instruction": "vpaddd", "action": "refused", "reason": "no rule", "count": 2}]}}},
        "suggestions": {"items": [{"field": "cmake_args", "value": "-DX_AVX2=OFF", "reason": "feature_switch"}, {"field": "submodules", "value": "true", "reason": "submodules_not_fetched"}, {"field": "meson_args", "value": "-Dasm=false", "reason": "assembly_switch"}], "downloads": []}}})
}

async fn whole(r: &Rig) -> String {
    let mut s = r.now(1);
    let mut all = String::new();
    loop {
        all += s["x_text"].as_str().unwrap();
        if !s["x_can"].to_string().contains("next") { return all.replace('\n', ""); }
        s = r.go(1, "x_next").await;
    }
}

async fn on_the_build(r: &Rig) {
    r.go(1, "builds").await;
    r.click(1, format!("open_build:{ID}"), json!({})).await;
    r.until(1, "the build", |s| s["screen"] == "build").await;
}

#[tokio::test]
async fn the_report_names_what_was_not_replaced_and_what_nobody_read() {
    let r = rig(true).await;
    *r.world.status_more.lock().unwrap() = known();
    r.login(1, "alice").await;
    on_the_build(&r).await;
    r.go(1, "report").await;
    look("report", &r.now(1));
    let all = whole(&r).await;
    for words in ["BLOCKED", "NOT ALL OF IT", "scanner doctor 0.1.0", "from the plugin swarog 0.1.0", "7 instructions that this processor lacks", "NOT PROVEN", "avx2 2", "\"run.sh\" (script)",
        "\"a.S\":9: tzcnt stays", "\"b.S\" was not read; the build says: \"too long\"", "\"c.c\": vpaddd stays, 2 times; the build says: \"no rule\"", "-DX_AVX2=OFF", "MAY help", "git submodules were not fetched", "which SWARog cannot change", "Warning: look here"] {
        assert!(all.contains(words), "{words}: {all}");
    }
    assert!(!all.contains("shlx") && !all.contains('\u{202e}') && !all.contains("stolen\" now"), "{all}");
    r.go(1, "lang").await;
    look("pl-report", &r.now(1));
    assert!(whole(&r).await.contains("ZABLOKOWANA"));
    r.go(1, "x_build").await;
    r.until(1, "the build again", |s| s["screen"] == "build" && s["x_view"] == "").await;
}

#[tokio::test]
async fn nothing_known_is_not_good_news_and_a_late_report_stays_away() {
    let r = rig(true).await;
    r.login(1, "alice").await;
    on_the_build(&r).await;
    r.go(1, "report").await;
    says(&r.now(1), "x_text", "nothing good and nothing bad");
    on_the_build(&r).await;
    *r.world.late_builds_ms.lock().unwrap() = Some(400);
    tokio::join!(r.go(1, "report"), async { tokio::time::sleep(Duration::from_millis(100)).await; r.go(1, "webhooks").await });
    let s = r.now(1);
    assert_eq!((&s["screen"], &s["x_bad"], &s["x_view"]), (&json!("webhooks"), &json!(""), &json!("")));
}

/// The same build with what a server of today sends beside the English.
fn in_both() -> Value {
    let mut v = known();
    let m = &mut v["build_metadata"];
    m["swarog"]["guest_report"]["assembly"]["sites"][1]["reason"] = json!("it has a prefix");
    let both = |en: &str, pl: &str| json!({"en": en, "pl": pl});
    m["texts"] = json!([both("2 files were not read", "nie przeczytano 2 plików"), both("rebuilt with SWARog", "zbudowano ze SWARogiem"), both("look here", "spójrz tu"),
        both("script", "skrypt"), both("it has a prefix", "ma przedrostek")]);
    v
}

async fn report_of(more: Value) -> (Rig, String, String) {
    let r = rig(true).await;
    *r.world.status_more.lock().unwrap() = more;
    r.login(1, "alice").await;
    on_the_build(&r).await;
    r.go(1, "report").await;
    let english = whole(&r).await;
    r.go(1, "lang").await;
    let polish = whole(&r).await;
    (r, english, polish)
}

#[tokio::test]
async fn sentences_of_the_server_are_in_the_language_of_the_reader() {
    let (r, english, polish) = report_of(in_both()).await;
    look("pl-report-both", &r.now(1));
    for (en, pl) in [("2 files were not read", "nie przeczytano 2 plików"), ("Decision: rebuilt with SWARog", "zbudowano ze SWARogiem"), ("Warning: look here", "spójrz tu"), ("(script)", "(skrypt)"), ("the build says: \"it has a prefix\"", "ma przedrostek")] {
        assert!(english.contains(en) && !english.contains(pl), "{en}: {english}");
        assert!(polish.contains(pl) && !polish.contains(en.rsplit(": ").next().unwrap().trim_matches('"')), "{pl}: {polish}");
    }
    assert!(polish.contains("budowanie mówi: \"ma przedrostek\""), "{polish}");
    // Words that the server has no Polish for are the build's: as they came, and marked.
    assert!(polish.contains("budowanie mówi: \"too long\"") && polish.contains("budowanie mówi: \"no rule\""), "{polish}");
}

#[tokio::test]
async fn a_build_of_an_older_server_is_still_shown() {
    let (_, english, polish) = report_of(known()).await;
    for text in [english, polish] {
        for en in ["2 files were not read", "rebuilt with SWARog", "look here", "\"it writes the stack pointer\""] {
            assert!(text.contains(en), "{en}: {text}");
        }
    }
}

/// On the screen of the build and in its report, also after a change of the language.
#[tokio::test]
async fn the_reason_of_a_failed_build_is_in_the_language_of_the_reader() {
    let failed = |more: Value| {
        let mut v = json!({"error_msg": "KV-B0002: it does not fit\nprog: 7 of 9\nKoval suggests to build again"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    let (r, english, polish) = report_of(failed(json!({"error_text": {"en": "KV-B0002: it does not fit\nprog: 7 of 9", "pl": "KV-B0002: nie pasuje\nprog: 7 z 9"}}))).await;
    assert!(english.contains("KV-B0002: it does not fit") && !english.contains("Koval suggests"), "{english}");
    assert!(polish.contains("KV-B0002: nie pasuje") && polish.contains("prog: 7 z 9") && !polish.contains("does not fit"), "{polish}");
    r.go(1, "x_build").await;
    r.until(1, "the build again", |s| s["screen"] == "build" && s["d_error"] != "").await;
    says(&r.now(1), "d_error", "KV-B0002: nie pasuje");
    r.go(1, "lang").await;
    says(&r.now(1), "d_error", "KV-B0002: it does not fit");
    // An older server: its English, and a word that there is no other.
    let (_, english, polish) = report_of(failed(json!({}))).await;
    assert!(english.contains("KV-B0002: it does not fit") && !english.contains("English only"), "{english}");
    assert!(polish.contains("tylko po angielsku") && polish.contains("it does not fit"), "{polish}");
}
