//! JSON with the line of every value, and no name twice in one object. The
//! grammar is checked by `serde_json` first; this only walks what it accepted.

use koval_lang::{text, Text};

/// Why a file is refused: the line, the field and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    line: usize,
    field: String,
    why: Text,
}

impl Refusal {
    pub(super) fn new(line: usize, field: impl Into<String>, why: Text) -> Refusal {
        Refusal { line, field: field.into(), why }
    }

    #[cfg(test)]
    pub fn line(&self) -> usize {
        self.line
    }

    /// The way to the field, such as `providers[0].map[1].koval_roles`.
    #[cfg(test)]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The whole message in a language.
    pub fn message(&self) -> Text {
        let (line, field, why) = (self.line, shown(&self.field), self.why.clone());
        text!("role file, line {line}, field {field}: {why}", line, field, why = why)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message().show(koval_lang::current()))
    }
}

impl std::error::Error for Refusal {}

/// Text of a file or token as it may stand in a message: no control or
/// direction signs, not longer than a line.
pub(super) fn shown(s: &str) -> String {
    let mut out: String = s.chars().take(120).map(|c| if unwanted(c) { '?' } else { c }).collect();
    if s.chars().nth(120).is_some() {
        out.push('…');
    }
    out
}

/// Control characters, and signs that reorder or hide text on a screen.
pub(super) fn unwanted(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

#[derive(Debug)]
pub(super) struct Node {
    pub line: usize,
    pub value: Value,
}

#[derive(Debug)]
pub(super) enum Value {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    List(Vec<Node>),
    Object(Vec<(String, Node)>),
}

const MAX_DEPTH: usize = 8;

pub(super) fn parse(text: &str) -> Result<Node, Refusal> {
    if let Err(e) = serde_json::from_str::<serde_json::Value>(text) {
        return Err(Refusal::new(e.line().max(1), "", text!("this is not JSON")));
    }
    let mut walk = Walk { text, at: 0, line: 1 };
    walk.value("", 0)
}

struct Walk<'a> {
    text: &'a str,
    at: usize,
    line: usize,
}

impl Walk<'_> {
    fn peek(&self) -> u8 {
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    /// The next byte that means something; `,` and `:` mean nothing here.
    fn skip(&mut self) -> u8 {
        while matches!(self.peek(), b' ' | b'\t' | b'\r' | b'\n' | b',' | b':') {
            self.line += usize::from(self.peek() == b'\n');
            self.at += 1;
        }
        self.peek()
    }

    fn string(&mut self) -> String {
        let start = self.at;
        self.at += 1;
        while self.at < self.text.len() && self.peek() != b'"' {
            self.at += if self.peek() == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        // Valid since the whole text is.
        self.text.get(start..self.at).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
    }

    fn value(&mut self, path: &str, depth: usize) -> Result<Node, Refusal> {
        let first = self.skip();
        let line = self.line;
        if depth > MAX_DEPTH {
            return Err(Refusal::new(line, path, text!("too deeply nested")));
        }
        let value = match first {
            b'"' => Value::Text(self.string()),
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                while !matches!(self.skip(), b']' | 0) {
                    let item = format!("{path}[{}]", list.len());
                    list.push(self.value(&item, depth + 1)?);
                }
                self.at += 1;
                Value::List(list)
            }
            b'{' => {
                self.at += 1;
                let mut fields: Vec<(String, Node)> = Vec::new();
                let mut seen = std::collections::HashSet::new();
                while !matches!(self.skip(), b'}' | 0) {
                    let name_line = self.line;
                    let name = self.string();
                    let inner = join(path, &name);
                    if !seen.insert(name.clone()) {
                        return Err(Refusal::new(name_line, inner, text!("the name stands twice")));
                    }
                    let node = self.value(&inner, depth + 1)?;
                    fields.push((name, node));
                }
                self.at += 1;
                Value::Object(fields)
            }
            _ => {
                let start = self.at;
                while !matches!(self.peek(), b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | 0) {
                    self.at += 1;
                }
                match self.text.get(start..self.at).unwrap_or("") {
                    "null" => Value::Null,
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    number => Value::Number(number.to_string()),
                }
            }
        };
        Ok(Node { line, value })
    }
}

pub(super) fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_string()
    } else {
        format!("{path}.{name}")
    }
}
