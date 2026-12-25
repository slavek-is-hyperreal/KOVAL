//! The role file: which person or service a verified token names, and what it
//! may do at KOVAL. The pure part: no files, no network, no database.
//!
//! - [`actions`]: the one table of core actions, scopes, bundles, `dangerous`;
//! - [`read`] and [`Unchecked::check`]: a strict reader; what is checked is
//!   another type than what was only read, and both hide their fields;
//! - [`RoleMap::built_in`]: today's three roles, when there is no file;
//! - [`RoleMap::decide`]: from the claims of an already verified token to the
//!   person or service and its rights, each with the role it comes from;
//! - [`compare`]: what a new file changes, for `roles check` and `reload`.

mod actions;
mod decide;
mod diff;
mod file;
mod json;
#[cfg(test)]
mod tests;

pub use actions::{action, Action, Bundle, Scope, ACTIONS};
pub use decide::{By, Decision, Kind, Refused, Right, Source};
pub use diff::{compare, Change, Comparison, Entry, What};
pub use file::{read, Algorithm, Checks, PluginActions, RoleMap, Today, TokenKind, Unchecked, MAX_FILE};
pub use json::Refusal;
