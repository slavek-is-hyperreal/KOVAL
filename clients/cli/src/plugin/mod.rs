//! `koval plugin keygen|pack|sign|check`: what the author of a plugin does, and
//! what an administrator does before trusting one. These work on local files;
//! none of them reads the configuration or talks to a server. Only `call`
//! ([`call`]) asks a plugin that is in use on the server.

use clap::{Args, Subcommand};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang;
use koval_client::text;
use koval_plugin_format::publisher::Publishers;
use std::path::{Path, PathBuf};

mod author;
pub mod call;
mod screen;

pub use screen::Done;

#[derive(Args, Debug)]
pub struct PluginArgs {
    #[command(subcommand)]
    command: PluginSubcommands,
}

#[derive(Subcommand, Debug)]
enum PluginSubcommands {
    /// Make the two signing keys of a publisher and the publisher file
    Keygen {
        /// The publisher's id: small letters, digits and -
        #[arg(long, value_name = "ID")]
        publisher: String,
        /// The publisher's name for people
        #[arg(long)]
        name: String,
        /// A new folder for the keys and publisher.json; keep it away from the sources
        #[arg(long, value_name = "DIR")]
        keys: PathBuf,
    },
    /// Put a folder into one unsigned file; the same files give the same bytes
    Pack {
        /// The folder with manifest.json and the files it lists, and nothing else
        dir: PathBuf,
        /// The publisher file whose active keys will sign
        #[arg(long, value_name = "FILE")]
        publisher: PathBuf,
        /// Where to write the file
        #[arg(long, value_name = "DIR", default_value = ".")]
        output: PathBuf,
    },
    /// Sign a packed file with both post-quantum keys
    Sign {
        /// The file that `koval plugin pack` wrote
        file: PathBuf,
        /// The folder of `koval plugin keygen`
        #[arg(long, value_name = "DIR")]
        keys: PathBuf,
        /// Where to write the package
        #[arg(long, value_name = "DIR", default_value = ".")]
        output: PathBuf,
    },
    /// Examine a package before trusting it. It never says "safe". Exit 0 nothing found, 5 warnings, 20 errors, 21 not all judged
    Check {
        /// The package (.kovalplugin), or a packed file that is not signed yet
        file: PathBuf,
        /// The publisher file to verify the signatures with, compared over a second way
        #[arg(long, value_name = "FILE")]
        publisher: Option<PathBuf>,
        /// An older version of the same plugin, to show what is new
        #[arg(long, value_name = "FILE")]
        against: Option<PathBuf>,
        /// List every finding, not only the first screen
        #[arg(long)]
        all: bool,
    },
    /// Ask a plugin that is in use on the server; without arguments: what you may ask
    Call(call::CallArgs),
}

impl PluginArgs {
    /// The call of a plugin on the server; any other command works on local files.
    pub fn on_the_server(self) -> Result<call::CallArgs, Box<PluginArgs>> {
        match self.command {
            PluginSubcommands::Call(a) => Ok(a),
            command => Err(Box::new(PluginArgs { command })),
        }
    }
}

pub fn run(args: PluginArgs) -> Result<Done, KovalError> {
    match args.command {
        PluginSubcommands::Keygen { publisher, name, keys } => author::keygen(&publisher, &name, &keys),
        PluginSubcommands::Pack { dir, publisher, output } => author::pack(&dir, &publisher, &output),
        PluginSubcommands::Sign { file, keys, output } => author::sign(&file, &keys, &output),
        PluginSubcommands::Check { file, publisher, against, all } => check(&file, publisher.as_deref(), against.as_deref(), all),
        // `main` takes it out first.
        PluginSubcommands::Call(_) => Err(KovalError::new(ErrorCode::UsageGeneric, text!("this command needs a server"))),
    }
}

fn check(file: &Path, publisher: Option<&Path>, against: Option<&Path>, all: bool) -> Result<Done, KovalError> {
    let publishers = match publisher {
        Some(p) => {
            let mut set = Publishers::new();
            set.add(author::read_publisher(p)?).map_err(refused)?;
            Some(set)
        }
        None => None,
    };
    let found = koval_plugin_check::package(file, publishers.as_ref(), against).map_err(not_checked)?;
    Ok(Done::Check(Box::new(screen::Report::new(found, all))))
}

fn not_checked(e: koval_plugin_check::Error) -> KovalError {
    use koval_plugin_check::Error;
    match e {
        Error::Io(path, e) => io_error(&path, &e),
        Error::OldUnreadable => KovalError::new(ErrorCode::UsageGeneric, text!("the file given with --against is not a package that can be read")),
        Error::Interrupted => KovalError::new(ErrorCode::Interrupted, text!("stopped before the check was done")),
    }
}

fn io_error(path: &std::path::Path, e: &std::io::Error) -> KovalError {
    KovalError::new(ErrorCode::LocalIo, text!("'{path}': {e}", path = shown(&path.display().to_string()), e = lang::io(e)))
}

/// A value from outside as one short line.
fn shown(s: &str) -> String {
    koval_plugin_format::text::clean_line(s, 200)
}

/// A refusal of the format: its own sentence.
fn refused(e: koval_plugin_format::Error) -> KovalError {
    let code = if e.kind == koval_plugin_format::Kind::Io { ErrorCode::LocalIo } else { ErrorCode::UsageGeneric };
    KovalError::new(code, e.text)
}
