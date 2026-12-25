//! `swarog` command line: `swarog doctor <binary> --target <cpu|profile.json> [--json]`.
//! Exit codes (KOVAL style): 0 nothing to do, 1 findings or incomplete
//! closure, 2 usage or local I/O error, 3 a file not (fully) analysed.

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use swarog_doctor::report::{self, Options, Target};

#[derive(Parser, Debug)]
#[command(name = "swarog", version, about = "SWARog tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Find instructions a target CPU cannot run in a binary and its shared-library closure
    Doctor {
        /// The ELF binary or library
        binary: PathBuf,
        /// CPU name (LLVM -march, e.g. ivybridge), `native`, or a KOVAL hardware profile (.json)
        #[arg(long)]
        target: String,
        /// One JSON document on stdout (schema in docs/swarog-doctor.md)
        #[arg(long)]
        json: bool,
        /// Look up libraries and the interpreter under this root
        #[arg(long)]
        sysroot: Option<PathBuf>,
        /// Extra library directory, searched where LD_LIBRARY_PATH would be (repeatable)
        #[arg(long = "library-path", value_name = "DIR")]
        library_path: Vec<String>,
        /// Analyse only the binary, not its libraries
        #[arg(long)]
        no_closure: bool,
        /// Human output: list every function, guarded ones included
        #[arg(long)]
        verbose: bool,
    },
}

fn fail(json: bool, code: &str, msg: &str) -> ! {
    if json {
        println!(
            "{}",
            serde_json::json!({"schema": swarog_doctor::SCHEMA_VERSION, "type": "error", "code": code, "message": msg})
        );
    } else {
        eprintln!("error[{}]: {}", code, msg);
    }
    std::process::exit(2)
}

fn main() {
    let json_flag = std::env::args().any(|a| a == "--json");
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e)
            if !json_flag
                || matches!(
                    e.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                ) =>
        {
            e.exit()
        }
        Err(e) => fail(
            true,
            "KV-U0001",
            e.to_string().lines().next().unwrap_or("usage"),
        ),
    };
    let Command::Doctor {
        binary,
        target,
        json,
        sysroot,
        library_path,
        no_closure,
        verbose,
    } = cli.command;
    let target = Target::parse(&target).unwrap_or_else(|e| fail(json, "KV-U0001", &e));
    let opts = Options {
        closure: swarog_doctor::closure::Options {
            sysroot,
            library_path,
        },
        no_closure,
    };
    let r = report::run(&binary, target, &opts).unwrap_or_else(|e| fail(json, "KV-U0005", &e));
    if json {
        println!("{}", serde_json::to_string(&r).expect("report serialises"));
    } else {
        print!("{}", report::human(&r, verbose));
    }
    std::process::exit(report::exit_code(&r));
}
