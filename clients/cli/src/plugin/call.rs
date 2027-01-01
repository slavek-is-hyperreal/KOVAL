//! `koval plugin call`: asks an address of a plugin on the server. Which
//! addresses there are, and what can be asked of their lists, the server says
//! (`GET /plugins`); nothing here knows a plugin by its name. What comes back
//! are the plugin's words, and KOVAL's only around them.

use crate::render::{table, Output, Painter};
use clap::Args;
use koval_client::client::{check_job_id, PluginQuestion};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text::one_line;
use koval_client::{text, tr, word, ApiClient};
use serde_json::Value;

/// More columns than this do not fit on a screen; `--json` has them all.
const COLUMNS: usize = 8;
const WIDEST: usize = 48;

#[derive(Args, Debug)]
pub struct CallArgs {
    /// The plugin's id; without it: every address that you may call
    plugin: Option<String>,
    /// The address, by the name that the plugin gives it
    #[arg(requires = "plugin")]
    address: Option<String>,
    /// The build it is about
    #[arg(requires = "address")]
    job: Option<String>,
    /// Only entries with this value (repeatable)
    #[arg(long, value_name = "FIELD=VALUE", requires = "address")]
    filter: Vec<String>,
    /// Only entries that hold these words
    #[arg(long, value_name = "WORDS", requires = "address")]
    search: Option<String>,
    /// In the order of this field; -FIELD: the other way round
    #[arg(long, value_name = "FIELD", requires = "address", allow_hyphen_values = true)]
    sort: Option<String>,
    /// At most so many entries, up to 1000
    #[arg(long, value_name = "N", requires = "address")]
    limit: Option<u32>,
    /// Go on after so many entries, as the answer before says
    #[arg(long, value_name = "N", requires = "address")]
    after: Option<u64>,
    /// A build of somebody else (administrators)
    #[arg(long, requires = "address")]
    all: bool,
}

/// What `koval plugin call` answers: the server's document.
#[derive(Debug, Clone)]
pub enum Said {
    Routes(Value),
    Answer(Value),
}

fn usage(what: koval_client::lang::Text) -> KovalError {
    KovalError::new(ErrorCode::UsageGeneric, what)
}

fn word_of<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or("")
}

fn items<'a>(v: &'a Value, field: &str) -> &'a [Value] {
    v[field].as_array().map_or(&[], Vec::as_slice)
}

pub fn call(api: &ApiClient, a: CallArgs) -> Result<Output, KovalError> {
    let mut all = api.plugins()?;
    let Some(id) = a.plugin else { return Ok(Said::Routes(all).into()) };
    let missing = || KovalError::new(ErrorCode::NotFound, text!("no plugin {id} is in use on this server", id = one_line(&id))).with_hint(text!("See what there is: koval plugin call"));
    let Some(address) = a.address else {
        if let Some(p) = all["plugins"].as_array_mut() {
            p.retain(|p| p["id"] == id.as_str());
        }
        return if items(&all, "plugins").is_empty() { Err(missing()) } else { Ok(Said::Routes(all).into()) };
    };
    let plugin = items(&all, "plugins").iter().find(|p| p["id"] == id.as_str()).ok_or_else(missing)?;
    let route = items(plugin, "routes").iter().find(|r| r["id"] == address.as_str()).ok_or_else(|| {
        KovalError::new(ErrorCode::NotFound, text!("the plugin {id} has no address {address} that you may call", id = one_line(&id), address = one_line(&address)))
            .with_hint(text!("See what you may call: koval plugin call {id}", id = one_line(&id)))
    })?;
    let mut path = word_of(route, "path").to_string();
    match (route["job"].as_str(), &a.job) {
        (Some(param), Some(job)) => {
            check_job_id(job)?;
            path = path.replace(&format!("{{{param}}}"), job);
        }
        (Some(_), None) => return Err(usage(text!("this address is about a build: name the job after it"))),
        (None, Some(_)) => return Err(usage(text!("this address is not about a build: leave the job out"))),
        (None, None) => {}
    }
    let filter = a.filter.iter().map(|f| f.split_once('=').map(|(f, v)| (f.to_string(), v.to_string())).ok_or_else(|| usage(text!("--filter needs a field and a value, such as cpu=core2")))).collect::<Result<_, _>>()?;
    let question = PluginQuestion { filter, search: a.search, sort: a.sort, limit: a.limit, after: a.after };
    Ok(Said::Answer(api.call_plugin(a.all, word_of(route, "method"), &path, &question)?).into())
}

impl From<Said> for Output {
    fn from(s: Said) -> Output {
        Output::PluginCall(Box::new(s))
    }
}

/// A value in one cell.
fn cell(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => one_line(s),
        Value::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(", "),
        other => one_line(&other.to_string()),
    }
}

fn named(list: &Value) -> String {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(one_line).collect::<Vec<_>>().join(", ")
}

impl Said {
    pub fn kind(&self) -> &'static str {
        match self {
            Said::Routes(_) => "plugins",
            Said::Answer(_) => "plugin_answer",
        }
    }

    pub fn to_json(&self) -> Value {
        let (Said::Routes(v) | Said::Answer(v)) = self;
        let mut v = v.clone();
        if let Some(o) = v.as_object_mut() {
            o.remove("schema");
        }
        v
    }

    pub fn to_human(&self, p: Painter) -> String {
        match self {
            Said::Routes(v) => routes(v, p),
            Said::Answer(v) => answer(v, p),
        }
    }
}

fn routes(v: &Value, p: Painter) -> String {
    let plugins = items(v, "plugins");
    if plugins.is_empty() {
        return tr!("No plugin is in use on this server.\n");
    }
    let mut out = String::new();
    for one in plugins {
        out += &format!("{} {}\n", p.bold(&one_line(word_of(one, "id"))), one_line(word_of(one, "version")));
        if items(one, "routes").is_empty() {
            out += &tr!("  nothing that you may call\n");
        }
        for r in items(one, "routes") {
            let job = if r["job"].is_string() { " JOB" } else { "" };
            out += &format!("  koval plugin call {} {}{job}\n", one_line(word_of(one, "id")), one_line(word_of(r, "id")));
            if !items(r, "required_filter").is_empty() {
                out += &tr!("      needs --filter for: {fields}\n", fields = named(&r["required_filter"]));
            }
            if !items(r, "filter").is_empty() {
                out += &tr!("      --filter takes: {fields}\n", fields = named(&r["filter"]));
            }
            if !items(r, "sort").is_empty() {
                out += &tr!("      --sort takes: {fields}\n", fields = named(&r["sort"]));
            }
            if r["all"] == true {
                out += if r["own"] == true { word!("      --all: also for builds of others\n") } else { word!("      only with --all\n") };
            }
        }
    }
    out
}

fn answer(v: &Value, p: Painter) -> String {
    let (id, version) = (one_line(word_of(&v["plugin"], "id")), one_line(word_of(&v["plugin"], "version")));
    let mut out = tr!("The plugin {id} {version} says:\n", id, version);
    if let Some(list) = v["items"].as_array() {
        let mut columns: Vec<&str> = Vec::new();
        for name in list.iter().filter_map(Value::as_object).flat_map(|o| o.keys()) {
            if !columns.contains(&name.as_str()) {
                columns.push(name);
            }
        }
        let left = columns.len().saturating_sub(COLUMNS);
        columns.truncate(COLUMNS);
        if list.is_empty() {
            out += &tr!("  nothing\n");
        } else if columns.is_empty() {
            list.iter().for_each(|i| out += &format!("  {}\n", cell(i)));
        } else {
            let heads: Vec<String> = columns.iter().map(|c| one_line(c)).collect();
            let rows = list.iter().map(|i| columns.iter().map(|c| cell(&i[*c])).collect()).collect();
            out += &table(&heads.iter().map(String::as_str).collect::<Vec<_>>(), rows, &vec![WIDEST; columns.len()], p, |_, c| c.to_string());
        }
        if left > 0 {
            out += &tr!("{count} more columns: --json shows them.\n", count = left);
        }
        out += &tr!("Shown: {shown} of {total}.\n", shown = list.len(), total = v["total"].as_u64().unwrap_or(0));
        if let Some(next) = v["next"].as_u64() {
            out += &tr!("There is more: the same command with --after {next}\n", next);
        }
    } else {
        let text = serde_json::to_string_pretty(&v["value"]).unwrap_or_default();
        text.lines().for_each(|l| out += &format!("  {}{}\n", &l[..l.len() - l.trim_start().len()], one_line(l.trim_start())));
    }
    if v["complete"] == false {
        out += &format!("{} {}\n", p.yellow(word!("ATTENTION:")), word!("this is not all: a file was not read in full, or only the first findings of a file are listed."));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_plugin_says_stays_on_its_lines() {
        let v = json!({"plugin": {"id": "doctor", "version": "0.1.0"}, "total": 9, "next": 2, "complete": false,
            "items": [{"file": "a\u{1b}[2J\nThe plugin koval 1.0 says:", "needs": ["avx2", "fma"]}, {"file": "b", "n": 3}]});
        let said = Said::Answer(v).to_human(Painter(false));
        assert!(!said.contains('\u{1b}') && said.contains("avx2, fma") && said.contains("--after 2"), "{said}");
        assert!(!said.lines().any(|l| l.starts_with("The plugin koval")), "{said}");
        let one = Said::Answer(json!({"plugin": {"id": "c", "version": "1"}, "value": {"k\u{202e}": "x\ny"}})).to_human(Painter(false));
        assert!(!one.contains('\u{202e}') && one.lines().count() == 4, "{one}");
    }
}
