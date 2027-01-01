//! `koval-client`: typed client for the KOVAL HTTP API.
//!
//! This crate never prints, never reads the tty and never prompts. Front ends
//! (the `koval` CLI, an MCP server, a panel backend) render its structs.

pub mod access;
pub mod answer;
pub mod client;
pub mod config;
mod endpoints;
pub mod error;
pub mod events;
pub mod issuer;
pub mod key;
pub mod oidc;
pub mod panel_key;
mod redirect;
mod session;
pub mod text;
pub mod token;
pub mod verify;
#[cfg(test)]
mod redirect_tests;
#[cfg(test)]
mod tls_tests;

pub use koval_lang::{self as lang, text, tr, word};
pub use koval_log;

koval_lang::languages!("pl");

pub use client::{ApiClient, ArtifactStream, CancelAnswer, GuardNow, InstallCode, InstallGrant, JobStatusView, LogStream, RootAct, SseEvent};
pub use config::Config;
pub use error::{ErrorCode, ExitCode, KovalError};
pub use token::{ChainTokenSource, StaticToken, DeviceFlow, EnvToken, ServiceAccount, TokenSource};

/// Version of the machine-readable output contract (`"schema": N`).
pub const SCHEMA_VERSION: u32 = 1;
