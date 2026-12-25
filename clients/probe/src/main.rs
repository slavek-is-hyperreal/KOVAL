use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use koval_lang::{tr, word, Lang};
use probe::{Level, Options, LANGUAGES};

/// Also the names of the options, which stay as they are in every language.
fn usage() -> &'static str {
    word!(
        "koval-probe: describes this machine as a Koval hardware profile (JSON on standard output).

Usage: koval-probe [--level quick|standard|full] [--cache FILE] [--disk-dir DIR]

  --level quick     a few seconds (default)
  --level standard  about 30 seconds: also bandwidth of every cache level and RAM, best piece sizes
  --level full      at most 5 minutes: more rounds and sizes, disk reads of several sizes
  --cache FILE      keep the result there and use it again while the machine stays the same
  --disk-dir DIR    test the disk under DIR (default: the cache directory of the user)
  --help, --version

Progress goes to standard error. Ctrl+C ends the longer measurements and still writes the profile."
    )
}

static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn interrupted(_: libc::c_int) {
    INTERRUPTS.fetch_add(1, Ordering::SeqCst);
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Run { level: Level, cache: Option<String>, disk_dir: Option<String> },
}

fn parse(args: &[String]) -> Result<Command, String> {
    let (mut level, mut cache, mut disk_dir) = (Level::Quick, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = || inline.clone().or_else(|| it.next().cloned()).filter(|v| !v.is_empty()).ok_or(tr!("{name} needs a value", name));
        match name {
            "--help" | "-h" if inline.is_none() => return Ok(Command::Help),
            "--version" | "-V" if inline.is_none() => return Ok(Command::Version),
            "--level" => {
                let v = value()?;
                level = Level::parse(&v).ok_or(tr!("unknown level '{value}' (quick, standard or full)", value = v))?;
            }
            "--cache" => cache = Some(value()?),
            "--disk-dir" => disk_dir = Some(value()?),
            _ => return Err(tr!("unknown argument '{argument}'", argument = arg)),
        }
    }
    Ok(Command::Run { level, cache, disk_dir })
}

fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "probe: {line}");
}

fn main() {
    koval_lang::set(Lang::from_env());
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let command = match parse(&args) {
        Ok(c) => c,
        Err(e) => {
            say(&format!("{e}\n\n{}", usage()));
            std::process::exit(2);
        }
    };
    let out = match command {
        Command::Help => usage().to_string(),
        Command::Version => tr!("koval-probe {version} (measurement version {measurement})", version = env!("CARGO_PKG_VERSION"), measurement = probe::MEASUREMENT_VERSION),
        Command::Run { level, cache, disk_dir } => {
            // SAFETY: the handler only adds to an atomic counter.
            unsafe {
                libc::signal(libc::SIGINT, interrupted as *const () as libc::sighandler_t);
                libc::signal(libc::SIGTERM, interrupted as *const () as libc::sighandler_t);
            }
            let profile = probe::run(Options { level, cache: cache.map(Into::into), disk_dir: disk_dir.map(Into::into) }, &INTERRUPTS, say);
            match serde_json::to_string_pretty(&profile) {
                Ok(json) => json,
                Err(e) => {
                    say(&tr!("the profile cannot be written as JSON: {e}", e));
                    std::process::exit(1);
                }
            }
        }
    };
    // A closed pipe is not worth a panic message.
    if writeln!(std::io::stdout(), "{out}").is_err() {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_fit_their_texts() {
        assert_eq!(LANGUAGES.faults(), Vec::<String>::new());
    }

    fn p(args: &[&str]) -> Result<Command, String> {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn arguments() {
        assert_eq!(p(&[]), Ok(Command::Run { level: Level::Quick, cache: None, disk_dir: None }));
        assert_eq!(
            p(&["--level", "full", "--cache=/c", "--disk-dir", "/d"]),
            Ok(Command::Run { level: Level::Full, cache: Some("/c".into()), disk_dir: Some("/d".into()) })
        );
        assert_eq!(p(&["--help"]), Ok(Command::Help));
        assert_eq!(p(&["--version"]), Ok(Command::Version));
        for bad in [&["--level", "max"][..], &["--level"], &["--cache="], &["--json"], &["x"], &["--help=1"]] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
    }
}
