//! KOVAL Guard, stage G1 (`ideas/koval-guard.md`): the versions that go into
//! a program are compared with public advisory data kept on this server.
//! Nothing here opens a connection: a mirror outside the build path writes the
//! data (OSV JSON and a manifest with its date), this module only reads it.
//!
//! - [`components`]: what goes into a program, and what cannot be named;
//! - [`database`]: the local copy, read whole or not at all;
//! - [`version`]: the orders of Semantic Versioning and of Debian;
//! - [`check`]: the policy, the matching and the one report type.
//!
//! A report never says that something is safe: it says what was identified,
//! what was not, and how old the data is.

// Not wired into the server yet; remove with the first caller.
#![allow(dead_code)]

pub mod check;
pub mod components;
pub mod database;
pub mod version;

#[cfg(test)]
mod tests;
