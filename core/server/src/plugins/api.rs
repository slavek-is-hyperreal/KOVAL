//! The interface of a plugin without HTTP: which route an address means, what
//! was recorded of a build, and the page of a list that was asked for.
//! [`crate::routes::plugin_api`] asks for rights and gives the answer.
//!
//! No code of a plugin runs here: a route gives a file of the package, or what
//! the server wrote down when the plugin took part in a build. All of it is a
//! stranger's words: every text goes through the one cleaner of the format.

use koval_plugin_format::manifest::{Answer, FileEntry, Limits, Manifest, Route, Scope};
use koval_plugin_format::text::{clean_block, clean_line};
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

/// The largest answer; the manifest can only lower it.
pub const MAX_ANSWER: usize = 1 << 20;
/// The largest data file that is read for an answer.
pub const MAX_DATA: u64 = 4 << 20;
/// What the words of KOVAL around an answer may take.
const AROUND: usize = 4096;
/// Entries of a list in one answer, when nothing else is asked for, and at most.
const PAGE: usize = 100;
const MAX_PAGE: usize = 1000;

/// Whether the route is there at all: under `/admin` (`others`) what is about a
/// build of somebody or needs an action for things of all, elsewhere the rest.
pub fn stands(m: &Manifest, route: &Route, others: bool) -> bool {
    let of_all = route.needs.iter().any(|n| m.api.actions.iter().any(|a| a.name == *n && a.scope == Scope::All));
    if others { of_all || route.job_access.is_some() } else { !of_all }
}

/// The route of `method` and `path` (with its first `/`, as it came, nothing
/// decoded), and the job that the address names.
pub fn find<'m, 'p>(m: &'m Manifest, method: &str, path: &'p str, others: bool) -> Option<(&'m Route, Option<&'p str>)> {
    m.api.routes.iter().filter(|r| r.method == method && stands(m, r, others)).find_map(|r| fits(&r.path, path).map(|job| (r, job)))
}

fn fits<'p>(route: &str, path: &'p str) -> Option<Option<&'p str>> {
    let mut job = None;
    let (mut want, mut got) = (route.split('/'), path.split('/'));
    loop {
        match (want.next(), got.next()) {
            (None, None) => return Some(job),
            // The one parameter that a manifest may have.
            (Some(w), Some(g)) if w.starts_with('{') && !g.is_empty() => job = Some(g),
            (Some(w), Some(g)) if w == g => {}
            _ => return None,
        }
    }
}

/// The data file of a route, and its number in the store.
pub fn data_file<'m>(m: &'m Manifest, route: &Route) -> Option<(usize, &'m FileEntry)> {
    let name = route.file.as_deref()?;
    m.files.iter().enumerate().find(|(_, f)| f.path == name)
}

/// Why there is no result of the plugin.
#[derive(Debug, PartialEq, Eq)]
pub enum Missing {
    Nothing,
    /// Another version read this build.
    Version(String),
}

/// What the scanner with this digest returned for a build, out of the record
/// that was decided on and signed (`build_metadata`), and whether it is all:
/// every file that can be run or unpacked was read in full, and every finding
/// is listed.
///
/// `report` has a row for each file, `findings` the instructions that the
/// target lacks, of each file the first [`schema::scan::LIST_MAX`].
pub fn recorded(metadata: &Value, digest: &str) -> Result<(Value, bool), Missing> {
    let swarog = &metadata["swarog"];
    let by = &swarog["scanned_by"];
    if by["digest"] != digest {
        return Err(by["version"].as_str().map_or(Missing::Nothing, |v| Missing::Version(clean_line(v, 40))));
    }
    fn list(v: &Value) -> &[Value] {
        v.as_array().map_or(&[], Vec::as_slice)
    }
    // A build may return thousands of files.
    fn by_file(v: &Value) -> HashMap<&str, &Value> {
        list(v).iter().filter_map(|x| x["file"].as_str().map(|f| (f, x))).collect()
    }
    let number = |v: &Value| v.as_u64().unwrap_or(0);
    let sum = |v: &Value| v.as_object().into_iter().flatten().fold(0u64, |n, (_, c)| n.saturating_add(number(c)));
    let (guards, open, left_out) = (by_file(&swarog["guarded"]), by_file(&swarog["unproven"]), by_file(&swarog["left_out"]));
    let (mut report, mut findings) = (Vec::new(), Vec::new());
    let mut whole = metadata["isa_scan"].is_null();
    for scan in list(&swarog["scan"]) {
        let (file, outside) = (scan["file"].as_str().unwrap_or_default(), number(&scan["outside"]));
        let guarded = guards.get(file).map_or(0, |g| number(&g["instructions"]));
        let (unguarded, unknown) = open.get(file).map_or((0, 0), |o| (sum(&o["unguarded"]), sum(&o["unknown"])));
        let listed = list(&scan["violations"]);
        let in_full = number(&scan["undecodable_reached"]) == 0 && scan["walk_cut"] != true;
        whole &= in_full && listed.len() as u64 == outside;
        let verdict = if left_out.contains_key(file) {
            "left_out"
        } else if guarded < outside {
            "needs_action"
        } else if !in_full {
            "incomplete"
        } else {
            "fits"
        };
        report.push(json!({"file": file, "verdict": verdict, "instructions": scan["instructions"], "outside": outside, "guarded": guarded, "unguarded": unguarded, "unknown": unknown, "listed": listed.len()}));
        for v in listed {
            let mut row = json!({"id": (findings.len() + 1).to_string(), "file": file, "address": v["address"], "instruction": v["instruction"], "needs": v["needs"]});
            if v["function"].is_string() {
                row["function"] = v["function"].clone();
            }
            findings.push(row);
        }
    }
    // Files without a scan: nobody takes their silence for "fits".
    let scanned = by_file(&swarog["scan"]);
    for left in list(&swarog["left_out"]).iter().filter(|l| l["file"].as_str().is_none_or(|f| !scanned.contains_key(f))) {
        whole = false;
        report.push(json!({"file": left["file"], "verdict": "left_out"}));
    }
    // Those that can be run or unpacked; a header needs no scanner.
    whole &= number(&swarog["unread"]["notable"]) == 0;
    report.extend(list(&swarog["unread"]["files"]).iter().map(|u| json!({"file": u["file"], "verdict": "not_read"})));
    Ok((json!({"report": report, "findings": findings}), whole))
}

/// Everything in `v` without what a terminal or a screen would obey.
pub fn clean(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(clean_block(&s, usize::MAX)),
        Value::Array(a) => Value::Array(a.into_iter().map(clean).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (clean_line(&k, usize::MAX), clean(v))).collect::<Map<_, _>>()),
        plain => plain,
    }
}

/// What the questions about a route allow to ask of its list.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Askable {
    pub filter: BTreeSet<String>,
    /// Without these there is no answer.
    pub required: BTreeSet<String>,
    pub search: BTreeSet<String>,
    pub sort: BTreeSet<String>,
}

pub fn askable(m: &Manifest, route: &Route) -> Askable {
    let mut out = Askable::default();
    let mut required: Option<BTreeSet<String>> = None;
    for q in m.function.questions.values().filter(|q| q.route == route.id) {
        let set = |names: &Option<Vec<String>>| names.iter().flatten().cloned().collect::<BTreeSet<_>>();
        out.filter.extend(set(&q.filter));
        out.search.extend(set(&q.search));
        out.sort.extend(set(&q.sort));
        // One question that can do without it is enough.
        let wanted = set(&q.required_filter);
        required = Some(required.map_or(wanted.clone(), |r| r.intersection(&wanted).cloned().collect()));
    }
    out.required = required.unwrap_or_default();
    out
}

/// What was asked for behind the `?`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asked {
    filter: Vec<(String, String)>,
    search: Option<String>,
    sort: Option<(String, bool)>,
    limit: Option<usize>,
    after: usize,
}

/// Why there is no answer: the request is wrong, or the plugin's data are.
#[derive(Debug, PartialEq, Eq)]
pub enum Wrong {
    Request(String),
    Data(&'static str),
}

const TOO_LARGE: Wrong = Wrong::Data("it is larger than the limit of an answer");

impl Asked {
    pub fn read(pairs: Vec<(String, String)>) -> Result<Asked, Wrong> {
        let wrong = |what: &str| Err(Wrong::Request(what.to_string()));
        let mut out = Asked::default();
        let mut seen = BTreeSet::new();
        for (name, value) in pairs {
            if name != "filter" && !seen.insert(name.clone()) {
                return wrong("a parameter stands twice; only filter may");
            }
            match name.as_str() {
                "filter" => match value.split_once(':') {
                    Some((field, wanted)) => out.filter.push((field.to_string(), wanted.to_string())),
                    None => return wrong("a filter is a field and a value: filter=field:value"),
                },
                "search" => out.search = Some(value.to_lowercase()),
                "sort" => {
                    let down = value.strip_prefix('-');
                    out.sort = Some((down.unwrap_or(&value).to_string(), down.is_some()));
                }
                "limit" => match value.parse() {
                    Ok(n) if (1..=MAX_PAGE).contains(&n) => out.limit = Some(n),
                    _ => return wrong("limit is a number from 1 to 1000"),
                },
                "after" => match value.parse() {
                    Ok(n) => out.after = n,
                    Err(_) => return wrong("after is the number that stood in next"),
                },
                _ => return wrong("this address takes only filter, search, sort, limit and after"),
            }
        }
        Ok(out)
    }

    fn allowed(&self, may: &Askable) -> Result<(), Wrong> {
        let names = |set: &BTreeSet<String>| if set.is_empty() { "nothing".to_string() } else { set.iter().cloned().collect::<Vec<_>>().join(", ") };
        if self.filter.iter().any(|(f, _)| !may.filter.contains(f)) {
            return Err(Wrong::Request(format!("this list is filtered by: {}", names(&may.filter))));
        }
        if may.required.iter().any(|r| !self.filter.iter().any(|(f, _)| f == r)) {
            return Err(Wrong::Request(format!("this list needs a filter for: {}", names(&may.required))));
        }
        if self.search.is_some() && may.search.is_empty() {
            return Err(Wrong::Request("this list cannot be searched".into()));
        }
        if self.sort.as_ref().is_some_and(|(f, _)| !may.sort.contains(f)) {
            return Err(Wrong::Request(format!("this list is sorted by: {}", names(&may.sort))));
        }
        Ok(())
    }
}

/// A plain value as a filter writes it.
fn written(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
        _ => None,
    }
}

fn has(v: &Value, wanted: &str) -> bool {
    match v {
        Value::Array(a) => a.iter().any(|v| written(v).as_deref() == Some(wanted)),
        v => written(v).as_deref() == Some(wanted),
    }
}

/// Numbers by size, texts by their characters; what has no value comes last.
fn order(a: &Value, b: &Value) -> Ordering {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => written(a).cmp(&written(b)),
    }
}

/// The part of an answer that holds the plugin's words: `items` of a list with
/// `total` and `next`, or `value`. `data` is clean. A page ends early when the
/// answer would become too large, and `next` says where to go on.
pub fn answer(data: Value, asked: &Asked, may: &Askable, limits: Option<&Limits>) -> Result<Map<String, Value>, Wrong> {
    let most = limits.and_then(|l| l.answer_kib).map_or(MAX_ANSWER, |k| usize::try_from(k).unwrap_or(0).saturating_mul(1024)).min(MAX_ANSWER);
    let most = most.saturating_sub(AROUND);
    let bytes = |v: &Value| v.to_string().len() + 1;
    let mut out = Map::new();
    let Value::Array(mut items) = data else {
        if *asked != Asked::default() {
            return Err(Wrong::Request("this address gives no list: it takes no filter, search, sort, limit or after".into()));
        }
        if bytes(&data) > most {
            return Err(TOO_LARGE);
        }
        out.insert("value".into(), data);
        return Ok(out);
    };
    asked.allowed(may)?;
    items.retain(|i| asked.filter.iter().all(|(f, wanted)| has(&i[f.as_str()], wanted)));
    if let Some(word) = &asked.search {
        items.retain(|i| may.search.iter().any(|f| written(&i[f.as_str()]).is_some_and(|t| t.to_lowercase().contains(word))));
    }
    if let Some((field, down)) = &asked.sort {
        items.sort_by(|a, b| {
            let (a, b) = (&a[field.as_str()], &b[field.as_str()]);
            a.is_null().cmp(&b.is_null()).then_with(|| if *down { order(b, a) } else { order(a, b) })
        });
    }
    let total = items.len();
    let mut used = 0usize;
    let mut page = Vec::new();
    for item in items.into_iter().skip(asked.after).take(asked.limit.unwrap_or(PAGE)) {
        used = used.saturating_add(bytes(&item));
        if used > most {
            break;
        }
        page.push(item);
    }
    let end = asked.after.saturating_add(page.len());
    if page.is_empty() && end < total {
        return Err(TOO_LARGE);
    }
    out.insert("items".into(), page.into());
    out.insert("total".into(), total.into());
    out.insert("next".into(), if end < total { end.into() } else { Value::Null });
    Ok(out)
}

/// For a list of addresses: whether the server of this version answers there.
pub fn answers(route: &Route) -> bool {
    route.answer != Answer::Run
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(name: &str) -> Manifest {
        let all: Value = serde_json::from_str(include_str!("../../../../formats/plugin/tests/samples/examples.json")).unwrap();
        Manifest::parse(&koval_provenance::jcs::canonicalize(&all["manifests"][name]).unwrap()).unwrap()
    }

    #[test]
    fn an_address_is_one_route_or_none() {
        let m = example("doctor");
        let at = |method: &str, path: &str, others| find(&m, method, path, others).map(|(r, job)| (r.id.clone(), job.map(String::from)));
        for others in [false, true] {
            assert_eq!(at("GET", "/report/j1", others), Some(("report".into(), Some("j1".into()))));
            assert_eq!(at("GET", "/report/j1/findings", others), Some(("findings".into(), Some("j1".into()))));
            assert_eq!(at("POST", "/check/j1", others), Some(("check".into(), Some("j1".into()))));
            for (method, path) in [("POST", "/report/j1"), ("GET", "/check/j1"), ("GET", "/report"), ("GET", "/report/"), ("GET", "/report/j1/"), ("GET", "//report/j1"), ("GET", "/report//findings"), ("GET", "/Report/j1"), ("GET", "report/j1"), ("GET", "")] {
                assert_eq!(at(method, path, others), None, "{method} {path}");
            }
        }
        // A file is a fact about the server and nobody's thing.
        let c = example("c");
        assert!(find(&c, "GET", "/tools", false).is_some() && find(&c, "GET", "/tools", true).is_none());
    }

    #[test]
    fn an_action_for_things_of_all_has_an_address_only_under_admin() {
        let all: Value = serde_json::from_str(include_str!("../../../../formats/plugin/tests/samples/examples.json")).unwrap();
        let mut m = all["manifests"]["doctor"].clone();
        m["api"]["actions"][0]["scope"] = json!("all");
        let m = Manifest::parse(&koval_provenance::jcs::canonicalize(&m).unwrap()).unwrap();
        assert!(find(&m, "GET", "/report/j1", false).is_none() && find(&m, "GET", "/report/j1", true).is_some());
    }

    fn rows() -> Value {
        json!([{"id": "b", "n": 10, "cpu": "x"}, {"id": "a", "n": 9, "cpu": "y", "needs": ["avx2", "fma"]}, {"id": "C", "cpu": "x"}])
    }

    fn may() -> Askable {
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
        Askable { filter: set(&["cpu", "n", "needs"]), required: set(&[]), search: set(&["id"]), sort: set(&["id", "n"]) }
    }

    fn ask(pairs: &[(&str, &str)], may: &Askable) -> Result<Value, Wrong> {
        let asked = Asked::read(pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())?;
        answer(rows(), &asked, may, None).map(Value::Object)
    }

    #[test]
    fn a_list_is_filtered_searched_sorted_and_cut_into_pages() {
        let ids = |pairs: &[(&str, &str)]| {
            let v = ask(pairs, &may()).unwrap();
            (v["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_string()).collect::<String>(), v["total"].as_u64().unwrap(), v["next"].as_u64())
        };
        assert_eq!(ids(&[]), ("baC".into(), 3, None));
        assert_eq!(ids(&[("filter", "cpu:x")]), ("bC".into(), 2, None));
        assert_eq!(ids(&[("filter", "cpu:x"), ("filter", "n:10")]), ("b".into(), 1, None));
        assert_eq!(ids(&[("filter", "needs:fma")]), ("a".into(), 1, None));
        assert_eq!(ids(&[("search", "c")]), ("C".into(), 1, None));
        // 9 before 10, and what has no number last in both directions.
        assert_eq!((ids(&[("sort", "n")]).0, ids(&[("sort", "-n")]).0), ("abC".into(), "baC".into()));
        assert_eq!(ids(&[("limit", "2")]), ("ba".into(), 3, Some(2)));
        assert_eq!(ids(&[("limit", "2"), ("after", "2")]), ("C".into(), 3, None));
        assert_eq!(ids(&[("after", "99")]), ("".into(), 3, None));
    }

    #[test]
    fn what_the_questions_do_not_offer_is_refused() {
        for bad in [&[("filter", "id:b")][..], &[("filter", "cpu")], &[("sort", "cpu")], &[("limit", "0")], &[("limit", "1001")], &[("after", "-1")], &[("cpu", "x")], &[("sort", "id"), ("sort", "n")]] {
            assert!(matches!(ask(bad, &may()), Err(Wrong::Request(_))), "{bad:?}");
        }
        assert!(matches!(ask(&[("search", "a")], &Askable::default()), Err(Wrong::Request(_))));
        let needs = Askable { required: ["cpu".to_string()].into(), ..may() };
        assert!(matches!(ask(&[], &needs), Err(Wrong::Request(w)) if w.contains("cpu")));
        assert!(ask(&[("filter", "cpu:x")], &needs).is_ok());
        let asked = Asked::read(vec![("limit".into(), "5".into())]).unwrap();
        assert!(matches!(answer(json!({}), &asked, &may(), None), Err(Wrong::Request(_))));
    }

    #[test]
    fn the_list_of_swarog_needs_a_processor() {
        let m = example("swarog");
        let may = askable(&m, &m.api.routes[0]);
        assert_eq!(may.required, ["cpu".to_string(), "llvm".to_string()].into());
        assert!(may.search.contains("id") && may.sort.contains("state"));
    }

    /// Nothing is cut in silence: a page that would be too large ends early
    /// and says where to go on; one entry or value that is too large is no answer.
    #[test]
    fn no_answer_is_larger_than_the_limit() {
        let small = Limits { timeout_secs: None, request_kib: None, answer_kib: Some(8) };
        let items: Vec<Value> = (0..50).map(|n| json!({"n": n, "text": "x".repeat(300)})).collect();
        let (mut after, mut seen) = (0, 0);
        loop {
            let asked = Asked { after, ..Asked::default() };
            let page = answer(json!(items), &asked, &may(), Some(&small)).unwrap();
            assert!(Value::Object(page.clone()).to_string().len() < 8 * 1024 - 1000);
            seen += page["items"].as_array().unwrap().len();
            match page["next"].as_u64() {
                Some(n) => after = n as usize,
                None => break,
            }
        }
        assert_eq!(seen, 50);
        let big = "x".repeat(9000);
        assert_eq!(answer(json!([big]), &Asked::default(), &may(), Some(&small)), Err(TOO_LARGE));
        assert_eq!(answer(json!(big), &Asked::default(), &may(), Some(&small)), Err(TOO_LARGE));
        // A manifest cannot raise the limit, whatever stands in it.
        let more = Limits { answer_kib: Some(u64::MAX), ..small };
        assert_eq!(answer(json!("x".repeat(MAX_ANSWER)), &Asked::default(), &may(), Some(&more)), Err(TOO_LARGE));
    }

    #[test]
    fn strangers_words_are_cleaned_everywhere() {
        let v = clean(json!({"a\u{1b}[2J": ["\u{1b}]0;x\u{7}", {"k": "a\u{202e}b\nc"}], "n": 1.5, "t": true}));
        let s = v.to_string();
        assert!(!s.contains('\u{1b}') && !s.contains("\\u001b") && !s.contains('\u{202e}') && !s.contains("\\u0007"), "{s}");
        assert!(s.contains("b\\nc") && s.contains("1.5"));
    }

    /// Of the types that the worker writes, so that a field which gets another
    /// name there cannot turn a finding into silence here.
    fn metadata() -> Value {
        use crate::isaguard::{GuardedFile, UnprovenFile};
        use schema::scan::{Counts, ScanResult, Violation};
        let one = |n: u64| Violation { address: format!("{n:#x}"), instruction: "vpaddd".into(), needs: vec!["avx2".into()], function: None, guard: None, reason: None, origin: Default::default(), count: 1 };
        let scan = |file: &str, outside: u64| ScanResult { file: file.into(), instructions: 100, outside, violations: (0..outside).map(one).collect(), ..Default::default() };
        let counts = |all: &[(&str, u64)]| all.iter().map(|(k, n)| (k.to_string(), *n)).collect::<Counts>();
        let meta = crate::swarog::Metadata {
            policy: crate::swarog::parse_policy("[swarog]\nenable = \"scan\"\n").unwrap(),
            applied: false,
            decision: Default::default(),
            plugin: None,
            package: None,
            target_cpu: "x86-64".into(),
            target_features: vec![],
            scan: vec![scan("clean", 0), scan("guarded", 2), scan("bad", 3)],
            scanned_by: Some(crate::plugins::scan::ScannedBy { id: "doctor".into(), version: "0.1.0".into(), digest: "d1".into() }),
            scan_without_swarog: None,
            guest_report: None,
            exceptions: vec![],
            guarded: vec![GuardedFile { file: "guarded".into(), instructions: 2, by_needs: counts(&[("avx2", 2)]), tests: vec![] }],
            unproven: vec![UnprovenFile { file: "bad".into(), unguarded: counts(&[("avx2", 1)]), unknown: counts(&[("avx2", 1), ("fma", 1)]), reasons: Default::default() }],
            hint: None,
            left_out: vec![],
            rebuild_failed: None,
            warnings: vec![],
            unread: Default::default(),
            scan_broken: false,
            not_checked: None,
        };
        json!({"schema": 1, "swarog": meta})
    }

    /// The same record with one part of it in place of its own, of its own type.
    fn with(part: &str, value: impl serde::Serialize) -> impl Fn(&mut Value) {
        let (part, value) = (part.to_string(), json!(value));
        move |m| {
            assert!(part == "left_out" || m["swarog"].get(&part).is_some(), "{part}");
            m["swarog"][&part] = value.clone();
        }
    }

    #[test]
    fn a_result_says_what_was_found_and_what_was_not_read() {
        let (doc, whole) = recorded(&metadata(), "d1").unwrap();
        let verdicts = |doc: &Value| doc["report"].as_array().unwrap().iter().map(|r| format!("{}={}", r["file"].as_str().unwrap(), r["verdict"].as_str().unwrap())).collect::<Vec<_>>().join(" ");
        assert_eq!((verdicts(&doc).as_str(), whole), ("clean=fits guarded=fits bad=needs_action", true));
        assert_eq!((&doc["report"][2]["unguarded"], &doc["report"][2]["unknown"], doc["findings"].as_array().unwrap().len()), (&json!(1), &json!(2), 5));
        let change = |f: &dyn Fn(&mut Value)| {
            let mut m = metadata();
            f(&mut m);
            let (doc, whole) = recorded(&m, "d1").unwrap();
            assert!(!whole, "{doc}");
            verdicts(&doc)
        };
        change(&|m| m["isa_scan"] = json!({"status": "not_run"}));
        change(&|m| m["swarog"]["scan"][2]["outside"] = json!(30));
        let scan = |s: schema::scan::ScanResult| with("scan", vec![schema::scan::ScanResult { file: "x".into(), ..s }]);
        assert_eq!(change(&scan(schema::scan::ScanResult { undecodable_reached: 1, ..Default::default() })), "x=incomplete");
        assert_eq!(change(&scan(schema::scan::ScanResult { walk_cut: true, ..Default::default() })), "x=incomplete");
        let left = |file: &str| with("left_out", vec![crate::leftout::LeftOut { file: file.into(), instructions: 0, reason: Default::default() }]);
        assert!(change(&left("lib/a.a")).ends_with("lib/a.a=left_out"));
        let unread = |kind: crate::unread::Kind, notable: u64| {
            let file = crate::unread::UnreadFile { file: "other".into(), kind, reason: Default::default() };
            with("unread", crate::unread::Unread { total: 1, notable, by_kind: Default::default(), files: vec![file] })
        };
        assert!(change(&unread(crate::unread::Kind::Script, 1)).ends_with("other=not_read"));
        // A header is named, and nobody misses a scan of it.
        let mut m = metadata();
        unread(crate::unread::Kind::Header, 0)(&mut m);
        let (doc, whole) = recorded(&m, "d1").unwrap();
        assert!(whole && verdicts(&doc).ends_with("other=not_read"));
        // What was taken out is not "fits", also when it was scanned.
        let mut m = metadata();
        left("bad")(&mut m);
        assert!(verdicts(&recorded(&m, "d1").unwrap().0).ends_with("bad=left_out"));
    }

    #[test]
    fn only_the_version_in_use_has_a_result() {
        assert_eq!(recorded(&metadata(), "d2"), Err(Missing::Version("0.1.0".into())));
        for none in [json!(null), json!({"schema": 1}), json!({"swarog": {"scan": []}})] {
            assert_eq!(recorded(&none, "d2"), Err(Missing::Nothing), "{none}");
        }
    }
}
