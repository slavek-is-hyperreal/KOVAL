//! Files and addresses that come from strangers.
//!
//! - [`tar`]: unpacks an archive entry by entry; the same reader for build
//!   results (`koval`) and for sources named in `[[fetch]]` (the server);
//! - [`address`]: which IP addresses are not public.

pub mod address;
pub mod tar;
