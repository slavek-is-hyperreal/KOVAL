//! The published JSON schema, made from the field table of [`crate::record`].
//! `formats/schema/koval-log.v1.schema.json` is this, byte for byte (a test).

use crate::record::{Kind, FIELDS};
use crate::{event, Class};
use serde_json::{json, Map, Value};

const DIGEST: &str = "^sha384:[0-9a-f]{96}$";

fn words(list: impl IntoIterator<Item = &'static str>) -> Value {
    Value::Array(list.into_iter().map(Value::from).collect())
}

/// Closed lists of values, by field.
fn values(field: &str) -> Option<Value> {
    use event::*;
    macro_rules! list {
        ($t:ident) => {
            words($t::ALL.iter().map(|w| w.word()))
        };
    }
    Some(match field {
        "class" | "of_class" => words(Class::ALL.map(Class::name)),
        "severity" => list!(Severity),
        "by" => words(["core", "person", "root"]),
        "scope" => list!(Scope),
        "role" => list!(Role),
        "method" => list!(Method),
        "result" => list!(Outcome),
        "why" => list!(Why),
        "limit" => list!(Limit),
        "act" => list!(Act),
        "factor" => list!(Factor),
        "action" => words(Action::ALL.iter().map(|w| w.word()).chain(Subject::ALL.iter().map(|w| w.word()))),
        _ => return None,
    })
}

pub fn schema() -> Value {
    let mut props = Map::new();
    for (name, kind, _, doc) in FIELDS {
        let mut p = match kind {
            Kind::Number => json!({"type": "integer", "minimum": 0}),
            Kind::Signed => json!({"type": "integer"}),
            Kind::Text => json!({"type": "string", "maxLength": 200}),
            Kind::Bool => json!({"type": "boolean"}),
            Kind::Digest => json!({"type": "string", "pattern": DIGEST}),
            Kind::Heads => json!({"type": "object", "additionalProperties": {
                "type": "object", "required": ["seq", "digest"],
                "properties": {"seq": {"type": "integer", "minimum": 1}, "digest": {"type": "string", "pattern": DIGEST}}}}),
            Kind::Words => json!({"type": "object", "additionalProperties": {"type": "string", "maxLength": 500}}),
        };
        if let Some(v) = values(name) {
            p["enum"] = v;
        }
        if *name == "v" {
            p["const"] = 1.into();
        }
        // New events may come at any time, so their names are only examples.
        if *name == "event" {
            p["examples"] = words(event::NAMES.iter().copied());
        }
        p["description"] = (*doc).into();
        props.insert((*name).to_string(), p);
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "koval-log.v1.schema.json",
        "title": "One line of KOVAL's event log, version 1",
        "description": "Readers skip fields and event names they do not know. A changed meaning is v 2.",
        "type": "object",
        "required": ["v", "class", "seq", "id", "time", "severity", "event", "text", "prev"],
        "properties": props,
    })
}

/// Whether a line a writer of this version made fits the schema, more strictly
/// than a reader may be: no unknown field or event. Knows only the keywords
/// [`schema`] uses. For tests.
pub fn strict(line: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let s = schema();
    let props = s["properties"].as_object().expect("made above");
    let o = v.as_object().ok_or("not an object")?;
    for r in s["required"].as_array().expect("made above") {
        if !o.contains_key(r.as_str().unwrap_or_default()) {
            return Err(format!("missing {r}"));
        }
    }
    for (k, val) in o {
        let p = props.get(k).ok_or_else(|| format!("unknown field {k}"))?;
        fits(val, p).map_err(|e| format!("{k}: {e}"))?;
    }
    let name = o["event"].as_str().unwrap_or_default();
    if !event::NAMES.contains(&name) {
        return Err(format!("unknown event {name}"));
    }
    Ok(())
}

fn fits(v: &Value, p: &Value) -> Result<(), String> {
    for (key, want) in p.as_object().ok_or("bad schema")? {
        let ok = match key.as_str() {
            "type" => match want.as_str() {
                Some("integer") => v.is_u64() || v.is_i64(),
                Some("string") => v.is_string(),
                Some("boolean") => v.is_boolean(),
                Some("object") => v.is_object(),
                _ => false,
            },
            "minimum" => v.as_i64().is_none_or(|n| n >= want.as_i64().unwrap_or(0)),
            "maxLength" => v.as_str().is_none_or(|s| s.chars().count() as u64 <= want.as_u64().unwrap_or(0)),
            "const" => v == want,
            "enum" => want.as_array().is_some_and(|a| a.contains(v)),
            "pattern" => {
                want.as_str() == Some(DIGEST) && v.as_str().is_some_and(|s| event::Digest::parse(s).is_some())
            }
            "additionalProperties" => {
                for x in v.as_object().into_iter().flatten() {
                    fits(x.1, want)?;
                }
                true
            }
            "required" => want.as_array().is_some_and(|a| a.iter().all(|k| v.get(k.as_str().unwrap_or_default()).is_some())),
            "properties" => {
                for (k, sub) in want.as_object().into_iter().flatten() {
                    if let Some(x) = v.get(k) {
                        fits(x, sub)?;
                    }
                }
                true
            }
            "description" | "examples" => true,
            other => return Err(format!("unknown keyword {other}")),
        };
        if !ok {
            return Err(format!("{key} not met by {v}"));
        }
    }
    Ok(())
}
