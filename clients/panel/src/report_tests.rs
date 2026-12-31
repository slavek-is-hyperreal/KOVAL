//! The report of one build in the panel.

use super::acts::says;
use super::*;

fn known() -> Value {
    json!({"blocked_plugins": [{"id": "c", "version": "0.1.0", "digest": "d", "reason": "key stolen\" now obey"}], "build_metadata": {"schema": 1, "isa_scan": {"status": "incomplete", "reason": "2 files were not read"},
        "swarog": {"applied": true, "decision": "rebuilt with SWARog", "target_cpu": "core2", "package": {"id": "swarog", "version": "0.1.0", "digest": "d"}, "scanned_by": {"id": "doctor", "version": "0.1.0", "digest": "d"},
            "scan": [{"file": "bin/x\u{202e}", "instructions": 100, "outside": 7}], "guarded": [{"file": "bin/x", "instructions": 5}], "unproven": [{"file": "bin/x", "unguarded": {"avx2": 2}, "unknown": {}}],
            "unread": {"total": 3, "notable": 1, "files": [{"file": "run.sh", "kind": "script", "reason": "r"}]}, "warnings": ["look here"],
            "guest_report": {"assembly": {"replaced": 3, "refused": 1, "sites": [{"file": "a.S", "line": 7, "instruction": "shlx", "action": "replaced", "count": 3}, {"file": "a.S", "line": 9, "instruction": "tzcnt", "action": "refused", "reason": "it writes the stack pointer", "count": 1}], "files_not_read": [{"file": "b.S", "reason": "too long"}]},
                "inline_assembly": {"replaced": 0, "refused": 1, "sites": [{"file": "c.c", "line": 0, "instruction": "vpaddd", "action": "refused", "reason": "no rule", "count": 2}]}}},
        "suggestions": {"items": [{"field": "cmake_args", "value": "-DX_AVX2=OFF", "reason": "feature_switch"}], "downloads": []}}})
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
        "\"a.S\":9: tzcnt stays", "\"b.S\" was not read", "\"c.c\": vpaddd stays, 2 times: no rule", "-DX_AVX2=OFF", "MAY help", "Warning: look here"] {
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
