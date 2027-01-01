//! A recipe: a `koval.toml` that the person who builds sends with the request
//! (`recipe`, `koval build --recipe FILE`), and which file decides what.
//!
//! The order is request, recipe, the project's `koval.toml`, defaults. A table
//! the recipe has stands for the project's whole table of that name; the other
//! tables stay the project's. `[swarog]` and `[guard]` are laid over the project's,
//! because a recipe may only add checking (`docs/koval-toml.md`, "Recipes").
//!
//! The person may have the recipe from a stranger, so it is read like a
//! request: checked before anything is stored, and with no table KOVAL does
//! not know. The server is given the text, never a path. It may name addresses,
//! in `[[fetch]]`, as the project's file may (owner's decision, 25 Dec 2026):
//! under the rules of project addresses, each with a digest or a full commit
//! ([`crate::fetched`]).

use crate::said::{said, Said};
use schema::{plan::{PlanKey, PlanSetting}, BuildOptions, RecipeUsed, SwarogEnable, SwarogRequest};
use sha2::{Digest, Sha384};

use crate::forge::{Defaults, ForgeRule, KovalToml};
use crate::queue::Job;
use crate::swarog::{Enable, OnViolation, Policy};

pub const MAX_BYTES: usize = 64 * 1024;
const MESSAGE_MAX: usize = 500;

/// How messages and plans call the two files.
const PROJECT: &str = "koval.toml";
const RECIPE: &str = "recipe";

/// Every table of `koval.toml`. A new one is refused in a recipe until it is
/// added here, with the decision whether it may come from outside.
/// `image`: a block can only be one that the administrator of the server
/// installed, so a recipe may name it.
const TABLES: [&str; 11] = ["rules", "defaults", "c", "source", "fetch", "cache", "swarog", "swarog_ext", "time_travel", "guard", "image"];

/// Laid over the project's table and never in its place: a recipe only adds
/// checking (`[swarog]`: [`tighten`]; `[guard]`: `crate::guard`).
const ONLY_STRICTER: [&str; 2] = ["swarog", "guard"];

/// The two files of one job.
#[derive(Debug, Clone, Default)]
pub struct Files {
    /// The project's `koval.toml`; empty without one.
    project: String,
    project_has: Vec<String>,
    recipe: String,
    recipe_has: Vec<String>,
}

fn tables(text: &str) -> Result<Vec<String>, Said> {
    let all: toml::Table = toml::from_str(text).map_err(|e| said!("Failed to parse {project}: {why}", project = PROJECT, why = e.message()))?;
    Ok(all.keys().cloned().collect())
}

/// The parsers name the project's file; this names the recipe instead.
pub(crate) fn of_recipe(message: impl Into<Said>) -> Said {
    message.into().map(|m| m.replacen(PROJECT, RECIPE, 1))
}

impl Files {
    pub fn new(project: String, recipe: Option<&str>) -> Result<Files, Said> {
        let recipe = recipe.unwrap_or_default().to_string();
        Ok(Files { project_has: tables(&project)?, recipe_has: tables(&recipe).map_err(of_recipe)?, project, recipe })
    }

    fn by_recipe(&self, table: &str) -> bool {
        self.recipe_has.iter().any(|t| t == table)
    }

    /// The text that decides `table`. Its parser reads only that table.
    pub fn text(&self, table: &str) -> &str {
        if self.by_recipe(table) { &self.recipe } else { &self.project }
    }

    /// The text of the project alone: for `[swarog]`, which [`tighten`] follows.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// `koval.toml` or `recipe`: which file decides `table`.
    pub fn name(&self, table: &str) -> &'static str {
        if self.by_recipe(table) { RECIPE } else { PROJECT }
    }

    /// Reads `table` with its parser; an error names the right file.
    pub fn read<T, E: Into<Said>>(&self, table: &str, parse: impl FnOnce(&str) -> Result<T, E>) -> Result<T, Said> {
        parse(self.text(table)).map_err(|e| self.named(table, e))
    }

    pub fn named(&self, table: &str, message: impl Into<Said>) -> Said {
        if self.by_recipe(table) { of_recipe(message) } else { message.into() }
    }

    /// `[[rules]]` and `[defaults]`, each from the file that decides it.
    pub fn rules_and_defaults(&self) -> Result<KovalToml, Said> {
        let parse = |text: &str| toml::from_str::<KovalToml>(text).map_err(|e| said!("Failed to parse {project}: {why}", project = PROJECT, why = e.message()));
        let project = parse(&self.project)?;
        let recipe = parse(&self.recipe).map_err(of_recipe)?;
        let rules: Vec<ForgeRule> = if self.by_recipe("rules") { recipe.rules } else { project.rules };
        let defaults: Defaults = if self.by_recipe("defaults") { recipe.defaults } else { project.defaults };
        Ok(KovalToml { rules, defaults })
    }

    /// The tables of the project that the recipe takes the place of.
    pub fn replaced(&self) -> impl Iterator<Item = &str> {
        self.recipe_has.iter().filter(|t| !ONLY_STRICTER.contains(&t.as_str()) && self.project_has.contains(t)).map(String::as_str)
    }

    /// Each key of `[swarog]` with the one that decided it: the last of
    /// project, recipe and request that changed the value, else the first that
    /// wrote it.
    fn swarog_keys(&self, job: &Job, without_table: Enable) -> Result<Vec<PlanKey>, Said> {
        let wrote = |text: &str, key: &str| toml::from_str::<toml::Table>(text).ok().and_then(|t| t.get("swarog")?.get(key).cloned()).is_some();
        let values = |p: &Policy| {
            let word = |v: serde_json::Value| v.as_str().unwrap_or_default().to_string();
            [
                ("enable", word(serde_json::json!(p.enable))),
                ("allow", p.allow.join(" ")),
                ("on_violation", word(serde_json::json!(p.on_violation))),
                ("exception", p.exceptions.iter().map(|e| e.file.as_str()).collect::<Vec<_>>().join(" ")),
            ]
        };
        let mut policy = crate::swarog::parse_policy_or("", without_table)?;
        let mut keys: Vec<PlanKey> =
            values(&policy).into_iter().map(|(key, value)| PlanKey { key: key.to_string(), value, source: "default".to_string() }).collect();
        for who in [PROJECT, RECIPE, "request"] {
            match who {
                PROJECT => policy = crate::swarog::parse_policy_or(&self.project, without_table)?,
                RECIPE => tighten(&mut policy, &job.options)?,
                _ => job.options.swarog.iter().try_for_each(|r| crate::swarog::apply_request(&mut policy, r))?,
            }
            let request = job.options.swarog.as_ref();
            for (k, (key, value)) in keys.iter_mut().zip(values(&policy)) {
                let says = match who {
                    PROJECT => wrote(&self.project, key),
                    RECIPE => wrote(&self.recipe, key),
                    _ => (key == "enable" && request.is_some_and(|r| r.enable.is_some())) || (key == "allow" && request.is_some_and(|r| r.allow.is_some())),
                };
                if k.value != value || (says && k.source == "default") {
                    *k = PlanKey { key: key.to_string(), value, source: who.to_string() };
                }
            }
        }
        // An empty list nobody wrote is not worth a line.
        keys.retain(|k| !k.value.is_empty() || k.source != "default");
        Ok(keys)
    }

    /// For each table, who had a say in it, the first one first.
    /// `without_table`: the mode of the language without a `[swarog]` table.
    pub fn settings(&self, job: &Job, without_table: Enable) -> Result<Vec<PlanSetting>, Said> {
        let o = &job.options;
        let asked = |table: &str| match table {
            "c" => !o.configure_args.is_empty() || !o.make_args.is_empty() || !o.meson_args.is_empty() || o.source_dir.is_some() || job.cmake_args.as_ref().is_some_and(|a| !a.is_empty()),
            "source" => o.submodules.is_some(),
            "swarog" => o.swarog.is_some(),
            "image" => !o.blocks.is_empty(),
            "guard" => o.guard.as_ref().is_some_and(|g| g.policy.is_some()),
            _ => false,
        };
        // The policy of Guard and the blocks stand in parts of their own in the
        // plan; here only who asked for something.
        TABLES
            .iter()
            .filter(|t| !["guard", "image"].contains(t) || asked(t) || self.by_recipe(t) || self.project_has.iter().any(|p| p == *t))
            .map(|&table| {
                let mut sources = Vec::new();
                if asked(table) {
                    sources.push("request".to_string());
                }
                if self.by_recipe(table) {
                    sources.push(RECIPE.to_string());
                }
                if self.project_has.iter().any(|t| t == table) && (ONLY_STRICTER.contains(&table) || !self.by_recipe(table)) {
                    sources.push(PROJECT.to_string());
                }
                if sources.is_empty() {
                    sources.push("default".to_string());
                }
                let keys = if table == "swarog" { self.swarog_keys(job, without_table)? } else { Vec::new() };
                Ok(PlanSetting { table: table.to_string(), sources, keys })
            })
            .collect()
    }
}

/// Checks the recipe of a request before the job is stored. What only the
/// project can tell (its build system, its directories) is checked later.
pub fn validate(text: &str) -> Result<(), Said> {
    // A message may quote the recipe: one short line without control characters.
    let short = |e: &str| {
        let mut line: String = e.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MESSAGE_MAX).collect();
        if e.chars().count() > MESSAGE_MAX {
            line.push_str("...");
        }
        line
    };
    check(text).map_err(|e| e.map(short))
}

fn check(text: &str) -> Result<(), Said> {
    if text.len() > MAX_BYTES {
        return Err(said!("the recipe is too large: {count} bytes (at most {max_bytes} bytes)", count = text.len(), max_bytes = MAX_BYTES));
    }
    let files = Files::new(String::new(), Some(text))?;
    if let Some(unknown) = files.recipe_has.iter().find(|t| !TABLES.contains(&t.as_str())) {
        let shown: String = unknown.chars().take(40).collect();
        return Err(said!("recipe: unknown table {shown} (known: {tables})", shown = format!("{:?}", shown), tables = TABLES.join(", ")));
    }
    if files.recipe_has.is_empty() {
        return Err(said!("the recipe has no table (known: {tables})", tables = TABLES.join(", ")));
    }
    files.rules_and_defaults()?;
    let each = |text: &str| -> Result<(), Said> {
        crate::backend::c::check_rule_flags(text)?;
        crate::options::arguments_of_file(text)?;
        crate::backend::c::merge_cmake_args(&crate::backend::c::toml_cmake_args(text)?, &[])?;
        crate::submodules::parse_source_cfg(text, crate::submodules::max_depth())?;
        crate::fetched::parse(text)?;
        crate::cachedefs::parse_enabled(text)?;
        crate::blocks::of_file(text)?;
        crate::extlink::parse_policy(text, &crate::extlink::builtin())?;
        crate::timetravel::parse_policy(text)?;
        if crate::guard::file_policy(text)? == Some(crate::advisories::check::Policy::Off) {
            return Err(said!("koval.toml: [guard] policy = \"off\" is not allowed: a recipe can only add checking"));
        }
        Ok(())
    };
    each(text).map_err(|e| {
        // A code of the build does not belong to a refused request.
        of_recipe(e.map(|e| match e.split_once(": ") {
            Some((code, rest)) if code.starts_with("KV-B") => rest.to_string(),
            _ => e.to_string(),
        }))
    })?;
    policy(text).map(drop)
}

/// `[swarog]` of a recipe; `None` without one. Refuses whatever would let
/// something pass that is refused without the recipe.
fn policy(text: &str) -> Result<Option<(SwarogRequest, bool)>, Said> {
    let all: toml::Table = toml::from_str(text).map_err(|e| said!("Failed to parse {recipe}: {why}", recipe = RECIPE, why = e.message()))?;
    let Some(table) = all.get("swarog") else { return Ok(None) };
    let refused = |what: Said| Err(said!("{recipe} [swarog]: {what}: a recipe can only add checking; only the project's own koval.toml can take it away", recipe = RECIPE, what));
    if table.get("exception").is_some() {
        return refused(said!("exception is not allowed"));
    }
    let p: Policy = crate::swarog::parse_policy(text).map_err(of_recipe)?;
    let enable = match p.enable {
        Enable::On => SwarogEnable::Bool(true),
        Enable::Auto => SwarogEnable::Mode("auto".to_string()),
        Enable::Off => return refused(said!("enable = false is not allowed")),
        Enable::Scan => return refused(said!("enable = \"scan\" is not allowed")),
    };
    if p.on_violation == OnViolation::Warn {
        return refused(said!("on_violation = \"warn\" is not allowed"));
    }
    let allow = table.get("allow").is_some().then_some(p.allow);
    Ok(Some((SwarogRequest { enable: Some(enable), allow }, table.get("on_violation").is_some())))
}

/// Lays `[swarog]` of the recipe over the project's policy, as the request is
/// laid over both afterwards.
pub fn tighten(policy_of_project: &mut Policy, options: &BuildOptions) -> Result<(), Said> {
    let Some((request, error)) = options.recipe.as_deref().map(policy).transpose()?.flatten() else { return Ok(()) };
    crate::swarog::apply_request(policy_of_project, &request)?;
    if error {
        policy_of_project.on_violation = OnViolation::Error;
    }
    Ok(())
}

/// What answers and the signed statement say about the recipe of a request.
/// The digest is that of the bytes sent (`sha384sum FILE`).
pub fn used(options: &BuildOptions) -> Option<RecipeUsed> {
    options.recipe.as_ref().map(|text| RecipeUsed { sha384: format!("{:x}", Sha384::digest(text)) })
}

/// The tables of a recipe that asks for what `files` and these options ask for
/// together. `[c]` is whole, because a recipe takes the place of the project's;
/// `[source]`, `[image]` and `[swarog]` are there when the options are about them. The
/// recipe the job had is not repeated but for these tables.
pub fn tables_for(files: &Files, cmake_args: &[String], options: &BuildOptions) -> serde_json::Value {
    let mut all = serde_json::json!({});
    // Nothing is made of a table that a build would refuse.
    let checked = crate::options::arguments_of_file(files.text("c")).and_then(|c| crate::backend::c::validate_cmake_args(&c.cmake_args).map(|_| c));
    let Ok(of_file) = checked else { return serde_json::Value::Null };
    let mut c = serde_json::json!({});
    if let Some(dir) = options.source_dir.as_ref().or(of_file.source_dir.as_ref()) {
        c["source_dir"] = dir.as_str().into();
    }
    for (key, file, request) in [
        ("cmake_args", &of_file.cmake_args[..], cmake_args),
        ("configure_args", &of_file.configure_args, &options.configure_args),
        ("make_args", &of_file.make_args, &options.make_args),
        ("meson_args", &of_file.meson_args, &options.meson_args),
    ] {
        if !file.is_empty() || !request.is_empty() {
            c[key] = serde_json::json!([file, request].concat());
        }
    }
    all["c"] = c;
    if !options.blocks.is_empty() {
        let Ok(of_file) = crate::blocks::of_file(files.text("image")) else { return serde_json::Value::Null };
        let names: std::collections::BTreeSet<&String> = of_file.iter().chain(&options.blocks).collect();
        all["image"] = serde_json::json!({ "blocks": names });
    }
    if let Some(on) = options.submodules {
        let depth = crate::submodules::parse_source_cfg(files.text("source"), crate::submodules::max_depth()).unwrap_or_default().depth;
        all["source"] = serde_json::json!({ "submodules": on });
        if on && depth > 1 {
            all["source"]["submodule_depth"] = depth.into();
        }
    }
    if let Some(request) = &options.swarog {
        let own = policy(&files.recipe).ok().flatten();
        let (own, error) = own.unwrap_or_default();
        // As `apply_request` has it: "auto" does not take a `true` back.
        let enable = if own.enable == Some(SwarogEnable::Bool(true)) { own.enable } else { request.enable.clone().or(own.enable) };
        let mut table = serde_json::json!({ "enable": enable.unwrap_or(SwarogEnable::Mode("auto".to_string())) });
        if let Some(allow) = request.allow.as_ref().or(own.allow.as_ref()) {
            table["allow"] = serde_json::json!(allow);
        }
        if error {
            table["on_violation"] = "error".into();
        }
        all["swarog"] = table;
    }
    all
}

/// `options` of the signed statement: the request's, with the arguments and
/// the directory the build really had, whichever file they come from, and the
/// recipe by its digest.
pub fn options_for_statement(options: &BuildOptions, had: &crate::options::Arguments) -> Option<serde_json::Value> {
    let recipe = used(options);
    let options = BuildOptions {
        recipe: None,
        configure_args: had.configure.clone(),
        make_args: had.make.clone(),
        meson_args: had.meson.clone(),
        source_dir: had.source_dir.as_ref().map(|d| d.path.clone()),
        ..options.clone()
    };
    if options.is_empty() && recipe.is_none() {
        return None;
    }
    let mut all = serde_json::json!(options);
    if let Some(r) = recipe {
        all["recipe"] = serde_json::json!(r);
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table that is added to `koval.toml` must be decided on here.
    #[test]
    fn every_example_of_the_reference_uses_known_tables() {
        for block in include_str!("../../../docs/koval-toml.md").split("```toml\n").skip(1) {
            let text = block.split("```").next().unwrap();
            if !text.trim_start().starts_with("[package]") && !text.contains("\n[package]") {
                for t in tables(text).unwrap() {
                    assert!(TABLES.contains(&t.as_str()), "{t}");
                }
            }
        }
    }

    #[test]
    fn the_statement_has_the_digest_and_not_the_text() {
        let recipe = "[c]\nsource_dir = \"code\"\n";
        let files = Files::new("[c]\nsource_dir = \"own\"\nmake_args = [\"V=1\"]\n".into(), None).unwrap();
        let none = BuildOptions::default();
        let of = |files: &Files, o: &BuildOptions| crate::options::arguments(Some(crate::backend::c::CBuildSystem::Make), files.text("c"), o).unwrap();
        // The directory and the arguments of the project's own file are named too.
        assert_eq!(options_for_statement(&none, &of(&files, &none)), Some(serde_json::json!({ "source_dir": "own", "make_args": ["V=1"] })));
        let asked = BuildOptions { recipe: Some(recipe.into()), ..Default::default() };
        let files = Files::new(files.project, Some(recipe)).unwrap();
        let said = options_for_statement(&asked, &of(&files, &asked)).unwrap();
        assert_eq!(said["source_dir"], "code");
        assert_eq!(said["recipe"].as_object().unwrap().len(), 1, "{said}");
        assert_eq!(said["recipe"]["sha384"].as_str().unwrap().len(), 96, "{said}");
        assert!(!said.to_string().contains("[c]") && said.get("make_args").is_none(), "{said}");
        assert_eq!(options_for_statement(&none, &Default::default()), None);
    }
}
