//! The connection to the server while a job is waited for: when to ask again,
//! when to give up, and telling once that it is lost and once that it is back.

use crate::render::Renderer;
use koval_client::error::KovalError;
use koval_client::text::one_line;
use koval_client::{text, tr, SCHEMA_VERSION};
use serde_json::json;
use std::time::{Duration, Instant};

/// Without a time limit of the caller: how long to go on without an answer.
pub const NO_CONTACT: Duration = Duration::from_secs(600);
/// The longest pause between two attempts.
const LONGEST_PAUSE: u64 = 30;

#[derive(Default)]
pub struct Link {
    /// Since when the server has not answered, and how often it was asked.
    lost: Option<(Instant, u32)>,
}

/// 1, 2, 4, 8, 16, 30, 30, ... seconds; longer when the answer asks for it.
pub fn pause(tries: u32, retry_after_s: Option<u64>) -> Duration {
    let grown = (1u64 << tries.min(5)).min(LONGEST_PAUSE);
    Duration::from_secs(retry_after_s.unwrap_or(0).min(60).max(grown))
}

/// The error when the server stayed away too long.
pub fn gone(job: &str, last: KovalError) -> KovalError {
    let seconds = NO_CONTACT.as_secs();
    KovalError::new(last.code, text!("job {job}: no answer from the server for {seconds} s ({why})", job, seconds, why = last.message_text()))
}

impl Link {
    /// An attempt failed for a temporary reason. Returns the pause before the
    /// next one; `say` writes a line for a person.
    pub fn lost(&mut self, r: &Renderer, job: &str, e: &KovalError, say: &dyn Fn(&str)) -> Duration {
        if self.lost.is_none() {
            if r.mode.json {
                event(job, "lost", Some(e));
            } else {
                // The reason may carry the body of a proxy's page.
                say(&one_line(&tr!("The connection to the server is lost ({why}); trying again.", why = e.message_text())));
            }
        }
        let (_, tries) = self.lost.get_or_insert((Instant::now(), 0));
        let wait = pause(*tries, e.retry_after_s);
        *tries = tries.saturating_add(1);
        wait
    }

    /// The server answered.
    pub fn back(&mut self, r: &Renderer, job: &str, say: &dyn Fn(&str)) {
        if self.lost.take().is_none() {
            return;
        }
        if r.mode.json {
            event(job, "restored", None);
        } else {
            say(&tr!("The connection to the server is back."));
        }
    }

    pub fn given_up(&self) -> bool {
        self.lost.is_some_and(|(since, _)| since.elapsed() >= NO_CONTACT)
    }
}

fn event(job: &str, state: &str, e: Option<&KovalError>) {
    use std::io::Write;
    let mut v = json!({ "schema": SCHEMA_VERSION, "type": "connection", "job": job, "state": state });
    if let Some(e) = e {
        v["code"] = json!(e.code.code());
        v["message"] = json!(e.message);
    }
    let _ = writeln!(std::io::stdout(), "{v}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_up_to_half_a_minute() {
        let seconds: Vec<u64> = (0..8).map(|n| pause(n, None).as_secs()).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 30, 30, 30]);
        assert_eq!(pause(0, Some(5)).as_secs(), 5);
        assert_eq!(pause(0, Some(3600)).as_secs(), 60);
        assert_eq!(pause(u32::MAX, None).as_secs(), 30);
    }

    #[test]
    fn gives_up_only_after_ten_minutes_without_an_answer() {
        let ago = |s| Link { lost: Instant::now().checked_sub(Duration::from_secs(s)).map(|t| (t, 3)) };
        assert!(!Link::default().given_up());
        assert!(!ago(599).given_up());
        assert!(ago(601).given_up());
    }
}
