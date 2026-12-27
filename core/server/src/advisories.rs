//! KOVAL Guard, stage G1 (`ideas/koval-guard.md`): the versions that go into
//! a program are compared with public advisory data kept on this server.
//! Nothing here opens a connection: a mirror outside the build path writes the
//! data ([`update`]), the server only reads it ([`crate::guard`]).
//!
//! - [`components`]: what goes into a program, and what cannot be named;
//! - [`testparts`]: which of it only the tests of a project use;
//! - [`database`]: the local copy, read whole or not at all;
//! - [`version`]: the orders of Semantic Versioning and of Debian;
//! - [`check`]: the policy, the matching and the one report type.
//!
//! A report never says that something is safe: it says what was identified,
//! what was not, and how old the data is.

pub mod archive;
pub mod check;
pub mod components;
pub mod database;
pub mod inflate;
pub mod testparts;
pub mod update;
pub mod version;

#[cfg(test)]
mod tests;
