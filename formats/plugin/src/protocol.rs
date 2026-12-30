//! Protocol 0: what the core asks a plugin's VM to build, and what the plugin
//! answers. In words, with the folders and the exit statuses: `PROTOCOL.md`
//! beside this crate.

use crate::text;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `request.json` may not be larger, and neither may the answer.
pub const MAX_BYTES: usize = 1 << 20;
/// The answer, in the folder of the results. It is no part of the result.
pub const ANSWER_FILE: &str = ".koval-answer.json";
/// Characters of the sentence of an answer that are kept.
const MAX_MESSAGE: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Normal,
    /// The program shall write a profile when it runs.
    PgoInstrument,
    /// The profile is `merged.profdata` in `meta`.
    PgoOptimize,
}

/// The command `build`. The flags stand in `env` already: a plugin hands them
/// on and adds none for the processor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    pub protocol: u64,
    /// `build`.
    pub command: String,
    /// The checkout, a copy that may be written to.
    pub src: String,
    /// Where the project is in the checkout, when not at its root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<String>,
    /// The file of the manifest's `detect` that was found.
    pub detected: String,
    /// Where the results go.
    pub out: String,
    /// Files of the server: `hardware.json`, a profile.
    pub meta: String,
    /// What the server fetched: the sources that the project names, or with
    /// `"fetch": "cargo"` the crates of its `Cargo.lock`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetched: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub mode: Mode,
    /// The programs that were asked for; empty: everything that is installed.
    pub programs: Vec<String>,
    /// The one program or package result that goes back; none: everything
    /// that was built. Only with `"flags": "rustflags"`, as the next three.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_only: Option<String>,
    /// The package that was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Build every package of the workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub workspace: bool,
    /// The features that the rules of the project choose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// The options that the manifest declares, as far as they were given.
    pub options: BTreeMap<String, Vec<String>>,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Done,
    Failed,
}

/// An English sentence with named arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub text: String,
    #[serde(default)]
    pub args: BTreeMap<String, String>,
}

/// What a plugin says of a build: a claim, never a proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub protocol: u64,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

impl Answer {
    /// `None`: not an answer of protocol 0.
    pub fn parse(bytes: &[u8]) -> Option<Answer> {
        let answer: Answer = serde_json::from_slice(bytes.get(..bytes.len().min(MAX_BYTES + 1)).filter(|b| b.len() <= MAX_BYTES)?).ok()?;
        (answer.protocol == crate::manifest::PROTOCOL).then_some(answer)
    }

    /// The sentence with its arguments, as one clean line.
    pub fn sentence(&self) -> Option<String> {
        let m = self.message.as_ref()?;
        let mut out = String::new();
        let mut rest = m.text.as_str();
        // One pass: what an argument holds is not looked at again.
        while let Some((before, after)) = rest.split_once('{') {
            out.push_str(before);
            match after.split_once('}').and_then(|(name, tail)| Some((m.args.get(name)?, tail))) {
                Some((value, tail)) => {
                    out.push_str(value);
                    rest = tail;
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            }
            if out.len() > 8 * MAX_MESSAGE {
                break;
            }
        }
        out.push_str(rest);
        Some(text::clean_line(&out, MAX_MESSAGE)).filter(|s| !s.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_strictly() {
        let said = |s: &str| Answer::parse(s.as_bytes());
        assert_eq!(said(r#"{"protocol":0,"status":"done"}"#).unwrap().status, Status::Done);
        for bad in ["", "{}", r#"{"protocol":1,"status":"done"}"#, r#"{"protocol":0,"status":"fine"}"#, r#"{"protocol":0,"status":"done","signed":true}"#] {
            assert_eq!(said(bad), None, "{bad}");
        }
        let long = format!(r#"{{"protocol":0,"status":"done"}}{}"#, " ".repeat(MAX_BYTES));
        assert_eq!(said(&long), None);
    }

    #[test]
    fn a_sentence_is_one_clean_line() {
        let of = |text: &str, args: &[(&str, &str)]| {
            let args = args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            Answer { protocol: 0, status: Status::Failed, message: Some(Message { text: text.into(), args }) }.sentence()
        };
        assert_eq!(of("ended with {status}, {other} {", &[("status", "{status}\nKV-X")]).unwrap(), "ended with {status} KV-X, {other} {");
        assert_eq!(of(" \n", &[]), None);
        assert!(of("x{a}", &[("a", &"y".repeat(100_000))]).unwrap().chars().count() <= MAX_MESSAGE + 1);
    }
}
