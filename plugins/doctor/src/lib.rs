//! `swarog doctor`: which instructions of a binary and of its whole
//! shared-library closure a target CPU cannot run, where they are, what
//! SWARog can do about them, and whether they sit behind a CPUID guard.
//! Mechanical, no AI inside. Design: `ideas/swarog-doctor.md`; output
//! contract: `docs/swarog-doctor.md`.
//!
//! The ISA feature table (`isa`) is shared with the server's host scan.

pub mod analyze;
pub mod closure;
pub mod code;
pub mod cpu;
pub mod elf;
pub mod flow;
pub mod image;
pub mod isa;
pub mod level2;
pub mod report;
pub mod rules;
pub mod scan;
pub mod value;

/// Files larger than this are not read (same limit as the server's scan).
pub const MAX_FILE_BYTES: u64 = 512 << 20;

/// Version of the JSON document (`"schema"`). Additive changes keep it;
/// a field that changes meaning or disappears bumps it.
pub const SCHEMA_VERSION: u32 = 2;
