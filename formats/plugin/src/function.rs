//! The functional description (vocabulary 0): things, fields, questions and
//! actions. Checked at import from the first day; 0.1.0 draws nothing from it.
//!
//! An unknown field or type is refused here. The rules for unknown things
//! (show as text, do not offer the action) are for a GUI that reads a newer
//! vocabulary than it knows, not for the import.

use crate::manifest::{bad, is_name, require, shown, unique, words, Api, Route};
use crate::Result;
use koval_lang::text;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const VERSION: u64 = 0;
const MAX_ENTRIES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    pub version: u64,
    pub things: BTreeMap<String, Thing>,
    pub questions: BTreeMap<String, Question>,
    pub actions: BTreeMap<String, Act>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thing {
    pub name: String,
    pub plural: String,
    pub key: Vec<String>,
    pub fields: BTreeMap<String, Field>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hints: Option<ThingHints>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThingHints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub important: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    Text,
    Texts,
    Number,
    Boolean,
    Time,
    Choice,
    State,
    Ref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Meaning {
    Good,
    Attention,
    Bad,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    #[serde(rename = "type")]
    pub kind: Type,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub states: Option<BTreeMap<String, Meaning>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(rename = "type")]
    pub kind: Type,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gives {
    One,
    Many,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub name: String,
    pub route: String,
    pub gives: Gives,
    pub thing: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs: Option<BTreeMap<String, Input>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_filter: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub then: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hints: Option<QuestionHints>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionHints {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    pub name: String,
    pub route: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs: Option<BTreeMap<String, Input>>,
    pub effect: Effect,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gives: Option<Gives>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub then: Option<Vec<String>>,
}

/// The plugin's own words. A missing value means the careful one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_be_undone: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sends: Option<bool>,
}

fn size(n: usize) -> Result<()> {
    require(n <= MAX_ENTRIES, || text!("a list is longer than {max} entries", max = MAX_ENTRIES))
}

fn names<'a>(keys: impl ExactSizeIterator<Item = &'a String>) -> Result<()> {
    size(keys.len())?;
    for k in keys {
        require(is_name(k), || text!("not a plain name: {value}", value = shown(k)))?;
    }
    Ok(())
}

fn choices(c: &[String]) -> Result<()> {
    require(!c.is_empty(), || text!("a choice has no choices"))?;
    size(c.len())?;
    unique(c.iter().map(String::as_str))?;
    c.iter().try_for_each(|c| words(c, 64))
}

impl Function {
    fn reference(&self, to: &Option<String>, kind: Type) -> Result<()> {
        match to {
            Some(to) => require(kind == Type::Ref && (to == "koval:job" || self.things.contains_key(to)), || text!("a ref points to a thing or to koval:job")),
            None => require(kind != Type::Ref, || text!("a ref points to a thing or to koval:job")),
        }
    }

    fn inputs(&self, inputs: &Option<BTreeMap<String, Input>>) -> Result<()> {
        let Some(inputs) = inputs else { return Ok(()) };
        names(inputs.keys())?;
        for i in inputs.values() {
            i.name.as_ref().map_or(Ok(()), |n| words(n, 100))?;
            self.reference(&i.to, i.kind)?;
            require(i.choices.is_some() == (i.kind == Type::Choice), || text!("choices belong to the type choice"))?;
            i.choices.as_deref().map_or(Ok(()), choices)?;
            require(i.max_length.is_none() || matches!(i.kind, Type::Text | Type::Texts), || text!("max_length belongs to a text"))?;
            require(i.kind == Type::Number || (i.min.is_none() && i.max.is_none()), || text!("min and max belong to a number"))?;
        }
        Ok(())
    }

    /// What asks a route about a job asks for the job.
    fn job_input(&self, route: Option<&Route>, inputs: &Option<BTreeMap<String, Input>>) -> Result<()> {
        let Some(job) = route.and_then(|r| r.job_access.as_ref()) else { return Ok(()) };
        let asked = inputs.as_ref().and_then(|i| i.get(&job.param));
        let asks = asked.is_some_and(|i| i.kind == Type::Ref && i.to.as_deref() == Some("koval:job") && i.required == Some(true));
        require(asks, || text!("a route about a job needs the required input {value}, a ref to koval:job", value = shown(&job.param)))
    }

    fn then(&self, then: &Option<Vec<String>>) -> Result<()> {
        let Some(then) = then else { return Ok(()) };
        size(then.len())?;
        require(then.iter().all(|t| self.questions.contains_key(t)), || text!("then names a question that does not exist"))
    }

    pub(crate) fn check(&self, api: &Api) -> Result<()> {
        require(self.version == VERSION, || text!("this version of KOVAL knows version 0 of the functional description"))?;
        require(!self.questions.is_empty() || !self.actions.is_empty(), || text!("the functional description has no question and no action"))?;
        names(self.things.keys())?;
        names(self.questions.keys())?;
        names(self.actions.keys())?;
        unique(self.questions.keys().chain(self.actions.keys()).map(String::as_str))?;
        for t in self.things.values() {
            words(&t.name, 100)?;
            words(&t.plural, 100)?;
            names(t.fields.keys())?;
            for f in t.fields.values() {
                words(&f.name, 100)?;
                require(f.unit.is_none() || f.kind == Type::Number, || text!("a unit belongs to a number"))?;
                f.unit.as_ref().map_or(Ok(()), |u| words(u, 32))?;
                require(f.choices.is_some() == (f.kind == Type::Choice), || text!("choices belong to the type choice"))?;
                f.choices.as_deref().map_or(Ok(()), choices)?;
                require(f.states.is_some() == (f.kind == Type::State), || text!("states belong to the type state"))?;
                if let Some(s) = &f.states {
                    require(!s.is_empty(), || text!("a state has no states"))?;
                    size(s.len())?;
                    s.keys().try_for_each(|k| words(k, 64))?;
                }
                self.reference(&f.to, f.kind)?;
            }
            self.fields_of(t, &t.key)?;
            require(!t.key.is_empty(), || text!("a thing has no key"))?;
            if let Some(h) = &t.hints {
                self.fields_of(t, h.title.as_slice())?;
                self.fields_of(t, h.important.as_deref().unwrap_or(&[]))?;
            }
        }
        for q in self.questions.values() {
            words(&q.name, 100)?;
            let route = api.routes.iter().find(|r| r.id == q.route);
            require(route.is_some_and(|r| r.method == "GET"), || text!("a question asks a GET route: {value}", value = shown(&q.route)))?;
            self.job_input(route, &q.inputs)?;
            let filters = q.filter.iter().flatten();
            for f in filters {
                let two = q.inputs.as_ref().is_some_and(|i| i.contains_key(f));
                require(!two, || text!("an input and a filter have the same name: {value}", value = shown(f)))?;
            }
            let thing = self.things.get(&q.thing).ok_or_else(|| bad(text!("there is no thing {value}", value = shown(&q.thing))))?;
            self.inputs(&q.inputs)?;
            for list in [&q.filter, &q.required_filter, &q.search, &q.sort].into_iter().flatten() {
                self.fields_of(thing, list)?;
            }
            let filter = q.filter.as_deref().unwrap_or(&[]);
            require(q.required_filter.iter().flatten().all(|f| filter.contains(f)), || text!("a required filter is also a filter"))?;
            self.then(&q.then)?;
            for (key, value) in q.hints.iter().flat_map(|h| h.default.iter().flatten()) {
                let known = filter.contains(key) || q.inputs.as_ref().is_some_and(|i| i.contains_key(key));
                require(known, || text!("a default is for a filter or an input: {value}", value = shown(key)))?;
                words(value, 100)?;
            }
        }
        for a in self.actions.values() {
            words(&a.name, 100)?;
            words(&a.effect.text, 300)?;
            let route = api.routes.iter().find(|r| r.id == a.route);
            require(route.is_some(), || text!("there is no route {value}", value = shown(&a.route)))?;
            self.job_input(route, &a.inputs)?;
            self.inputs(&a.inputs)?;
            require(a.gives.is_some() == a.thing.is_some(), || text!("gives and thing come together"))?;
            require(a.thing.as_ref().is_none_or(|t| self.things.contains_key(t)), || text!("an action gives a thing that does not exist"))?;
            self.then(&a.then)?;
        }
        Ok(())
    }

    fn fields_of(&self, thing: &Thing, list: &[String]) -> Result<()> {
        size(list.len())?;
        unique(list.iter().map(String::as_str))?;
        for f in list {
            require(thing.fields.contains_key(f), || text!("there is no field {value}", value = shown(f)))?;
        }
        Ok(())
    }
}
