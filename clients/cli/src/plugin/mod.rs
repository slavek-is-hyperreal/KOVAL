//! `koval plugin keygen|pack|sign|check`: what the author of a plugin does, and
//! what an administrator does before trusting one. Everything works on local
//! files; none of it reads the configuration or talks to a server.

use clap::{Args, Subcommand};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::lang;
use koval_client::text;
use std::path::PathBuf;

mod author;
mod check;
mod elf;
mod image;
mod inspect;
mod limited;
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
}

pub fn run(args: PluginArgs) -> Result<Done, KovalError> {
    // The temporary folders are removed also after Ctrl+C.
    image::catch_interrupts();
    match args.command {
        PluginSubcommands::Keygen { publisher, name, keys } => author::keygen(&publisher, &name, &keys),
        PluginSubcommands::Pack { dir, publisher, output } => author::pack(&dir, &publisher, &output),
        PluginSubcommands::Sign { file, keys, output } => author::sign(&file, &keys, &output),
        PluginSubcommands::Check { file, publisher, against, all } => check::run(&file, publisher.as_deref(), against.as_deref(), all),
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

/// A new folder for this run, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, KovalError> {
        use std::os::unix::fs::DirBuilderExt;
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let base = std::env::temp_dir();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("koval-plugin-{}-{now}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| io_error(&dir, &e))?;
        Ok(TempDir(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        image::open_up(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
