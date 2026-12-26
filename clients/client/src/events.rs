//! Reading the server's event log (`docs/log.md`).

use crate::client::check_job_id;
use crate::error::{ErrorCode, KovalError};
use crate::text;
use crate::ApiClient;
use koval_log::record::Record;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Whether an answer says that what was done is not in the event log.
pub fn not_written(headers: &HeaderMap) -> bool {
    headers.get("koval-log").is_some_and(|v| v == "not-written")
}

/// Whose lines, and which of them.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EventQuery {
    /// Everybody's lines (`/admin`); the server checks the right.
    pub all: bool,
    /// What happened to this build, in order; without it the newest first.
    pub job: Option<String>,
    pub person: Option<u64>,
    pub plugin: Option<String>,
    pub event: Option<String>,
    pub result: Option<String>,
    pub since: Option<String>,
    pub until: Option<String>,
    /// Of one page: 1 to 500.
    pub limit: Option<usize>,
    /// Words of strangers too.
    pub foreign: bool,
}

/// `GET /events` and its kin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventPage {
    pub events: Vec<Value>,
    /// Where to go on. A page without lines may have one: the server reads
    /// only a part of a long log at a time.
    pub next: Option<String>,
    /// Something in the part that was read is not a line of the log. `None`:
    /// the server says it only to those who read everybody's lines.
    #[serde(default)]
    pub damaged: Option<bool>,
    /// Whether the server can write its log now.
    #[serde(default = "yes")]
    pub writable: bool,
}

fn yes() -> bool {
    true
}

/// What `koval` and the panel show of a line. A line this version cannot read
/// becomes an empty record, never an error.
pub fn record(v: &Value) -> Record {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

/// One value of an address.
fn escaped(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

impl EventQuery {
    fn address(&self, cursor: Option<&str>) -> Result<String, KovalError> {
        let under = if self.all { "/admin" } else { "" };
        let path = match &self.job {
            Some(job) => {
                check_job_id(job)?;
                format!("{under}/build/{job}/events")
            }
            None => format!("{under}/events"),
        };
        let person = self.person.map(|n| n.to_string());
        let limit = self.limit.map(|n| n.to_string());
        let given = [
            ("person", person.as_deref()),
            ("plugin", self.plugin.as_deref()),
            ("event", self.event.as_deref()),
            ("result", self.result.as_deref()),
            ("since", self.since.as_deref()),
            ("until", self.until.as_deref()),
            ("limit", limit.as_deref()),
            ("foreign", self.foreign.then_some("1")),
            ("cursor", cursor),
        ];
        let query: Vec<String> = given.iter().filter_map(|(k, v)| v.map(|v| format!("{k}={}", escaped(v)))).collect();
        Ok(if query.is_empty() { path } else { format!("{path}?{}", query.join("&")) })
    }
}

impl ApiClient {
    /// One page. The answer may be 429 while another page is read for the
    /// same person: ask again after `retry_after_s`.
    pub fn events(&self, q: &EventQuery, cursor: Option<&str>) -> Result<EventPage, KovalError> {
        self.get(&q.address(cursor)?, crate::answer::LIST).map_err(|e| {
            // An older server knows no such address, and says no more than that.
            if e.http_status == Some(404) && q.job.is_none() {
                KovalError::new(ErrorCode::NotFound, text!("the server has no event log to read")).with_hint(text!("The server is older than this program; update it."))
            } else {
                e
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_becomes_an_address() {
        let q = EventQuery { all: true, person: Some(7), since: Some("2026-12-25T10:07".into()), foreign: true, ..Default::default() };
        assert_eq!(q.address(Some("a&b")).unwrap(), "/admin/events?person=7&since=2026-12-25T10%3A07&foreign=1&cursor=a%26b");
        assert_eq!(EventQuery::default().address(None).unwrap(), "/events");
        let of = |job: &str| EventQuery { job: Some(job.into()), ..Default::default() }.address(None);
        assert_eq!(of("a-1").unwrap(), "/build/a-1/events");
        assert_eq!(of("../admin/events").unwrap_err().code, ErrorCode::UsageGeneric);
    }

    #[test]
    fn a_page_of_a_newer_server_is_read() {
        let p: EventPage = serde_json::from_str(r#"{"schema":1,"events":[{"event":"new.thing","person":"seven"}],"next":null,"more":1}"#).unwrap();
        assert!(p.writable && p.damaged.is_none());
        assert_eq!(record(&p.events[0]), Record::default());
    }
}
