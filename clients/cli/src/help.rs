//! `--help` and parse errors in the reader's language. The command tree of
//! `koval schema` is made from the untouched [`crate::Cli`] and stays English.

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, Command, Parser};
use koval_client::error::{ErrorCode, KovalError};
use crate::LANGUAGES;
use koval_client::lang::{current, Lang, Text};
use koval_client::{text, tr, word};

fn translated(english: &str) -> String {
    LANGUAGES.lookup(current(), english).unwrap_or(english).to_string()
}

fn argument(a: Arg) -> Arg {
    let mut help = a.get_help().map(|h| translated(&h.to_string())).unwrap_or_default();
    let heading = if a.is_positional() { word!("Arguments") } else { word!("Options") };
    let mut a = a;
    // clap writes these two in English.
    if a.get_action().takes_values() {
        let default: Vec<String> = a.get_default_values().iter().map(|v| v.to_string_lossy().into_owned()).collect();
        if !default.is_empty() && !a.is_hide_default_value_set() {
            help += &format!(" [{}]", tr!("default: {values}", values = default.join(", ")));
            a = a.hide_default_value(true);
        }
        let possible: Vec<String> = a.get_possible_values().iter().map(|v| v.get_name().to_string()).collect();
        if !possible.is_empty() && !a.is_hide_possible_values_set() {
            help += &format!(" [{}]", tr!("possible values: {values}", values = possible.join(", ")));
            a = a.hide_possible_values(true);
        }
    }
    // Building the tree mixed the options of every command with its own.
    match a.get_id().as_str() {
        "help" | "version" => a = a.display_order(1000),
        _ if a.is_global_set() => a = a.display_order(900),
        _ => {}
    }
    a.help(help.trim().to_string()).help_heading(heading)
}

fn command(c: Command) -> Command {
    let mut c = c.mut_args(argument).subcommand_help_heading(word!("Commands")).subcommand_value_name(word!("COMMAND"));
    if let Some(about) = c.get_about().map(|a| a.to_string()) {
        c = c.about(translated(&about));
    }
    let shown = c.render_usage().to_string().replace("[OPTIONS]", word!("[OPTIONS]")).replace("[COMMAND]", word!("[COMMAND]"));
    c = c.override_usage(shown.trim_start_matches("Usage: ").to_string());
    let usage = word!("Usage:");
    c = c.help_template(format!("{{before-help}}{{about-with-newline}}\n{usage} {{usage}}\n\n{{all-args}}{{after-help}}"));
    let names: Vec<String> = c.get_subcommands().map(|s| s.get_name().to_string()).collect();
    names.into_iter().fold(c, |c, name| c.mut_subcommand(name, command))
}

/// The command tree with its help in the language of this process.
pub fn localized(mut root: Command) -> Command {
    if current() == Lang::ENGLISH {
        return root;
    }
    // Adds clap's own `help` command and `--help`, so that they are translated too.
    root.build();
    command(root)
}

/// A command line that could not be parsed. The English message, which is also
/// that of `--json`, is clap's own, from the untouched tree.
pub fn usage_error(e: &clap::Error) -> KovalError {
    let get = |k: ContextKind| match e.get(k) {
        Some(ContextValue::String(s)) => Some(s.clone()),
        Some(ContextValue::Strings(v)) => Some(v.join(", ")),
        _ => None,
    };
    let argument = get(ContextKind::InvalidArg);
    let shown: Option<Text> = match (e.kind(), argument) {
        (ErrorKind::UnknownArgument, Some(argument)) => Some(match get(ContextKind::SuggestedArg) {
            Some(suggestion) => text!("there is no option {argument}; did you mean {suggestion}?", argument, suggestion),
            None => text!("there is no option {argument}", argument),
        }),
        (ErrorKind::MissingRequiredArgument, Some(argument)) => Some(text!("missing: {argument}", argument)),
        (ErrorKind::ArgumentConflict, Some(argument)) => Some(match get(ContextKind::PriorArg) {
            Some(other) => text!("{argument} cannot be used with {other}", argument, other),
            None => text!("{argument} cannot be used here", argument),
        }),
        (ErrorKind::InvalidValue, Some(argument)) => {
            let value = get(ContextKind::InvalidValue).unwrap_or_default();
            Some(match get(ContextKind::ValidValue).filter(|v| !v.is_empty()) {
                Some(valid) if !value.is_empty() => text!("'{value}' is not a value of {argument}; possible: {valid}", value, argument, valid),
                Some(valid) => text!("{argument} needs a value; possible: {valid}", argument, valid),
                None => text!("{argument} needs a value", argument),
            })
        }
        (ErrorKind::ValueValidation, Some(argument)) => {
            Some(text!("'{value}' is not a value of {argument}", value = get(ContextKind::InvalidValue).unwrap_or_default(), argument))
        }
        (ErrorKind::InvalidSubcommand, _) => get(ContextKind::InvalidSubcommand).map(|name| match get(ContextKind::SuggestedSubcommand) {
            Some(suggestion) => text!("there is no command {name}; did you mean {suggestion}?", name, suggestion),
            None => text!("there is no command {name}", name),
        }),
        _ => None,
    };
    let english = crate::Cli::try_parse().err().map_or_else(|| e.render(), |e| e.render());
    let message = english.to_string().trim().to_string();
    let error = KovalError::new(ErrorCode::UsageGeneric, message);
    match shown {
        Some(shown) if current() != Lang::ENGLISH => error.shown_as(shown),
        _ => error,
    }
}

#[cfg(test)]
mod tests {
    use clap::{Command, CommandFactory};
    use koval_client::lang::Lang;

    fn texts(c: &Command, out: &mut Vec<String>) {
        out.extend(c.get_about().map(|a| a.to_string()));
        out.extend(c.get_arguments().filter_map(|a| a.get_help()).map(|h| h.to_string()));
        for s in c.get_subcommands() {
            texts(s, out);
        }
    }

    #[test]
    fn translations_fit_their_texts() {
        assert_eq!(crate::LANGUAGES.faults(), Vec::<String>::new());
    }

    #[test]
    fn the_whole_help_is_translated() {
        let mut root = crate::Cli::command();
        root.build();
        let mut all = Vec::new();
        texts(&root, &mut all);
        assert!(all.len() > 80);
        {
            let (code, lang) = ("pl", Lang::find("pl").unwrap());
            let missing: Vec<&String> = all.iter().filter(|t| !t.is_empty() && crate::LANGUAGES.lookup(lang, t).is_none()).collect();
            assert!(missing.is_empty(), "{code}: run scripts/lang.py update, then translate: {missing:#?}");
        }
    }
}
