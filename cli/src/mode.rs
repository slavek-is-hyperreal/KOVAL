//! Output-mode resolution. Pure functions of flags, environment and tty state
//! so that the rules are unit-testable.

use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorArg {
    Auto,
    Always,
    Never,
}

/// Snapshot of the environment variables that influence output.
#[derive(Debug, Clone, Default)]
pub struct EnvSnapshot {
    pub no_color: bool,
    pub term_dumb: bool,
    pub output_json: bool,
}

impl EnvSnapshot {
    pub fn capture() -> Self {
        EnvSnapshot {
            // https://no-color.org: any non-empty value disables color.
            no_color: std::env::var_os("NO_COLOR").map(|v| !v.is_empty()).unwrap_or(false),
            term_dumb: std::env::var("TERM").map(|v| v == "dumb").unwrap_or(false),
            output_json: std::env::var("KOVAL_OUTPUT").map(|v| v.eq_ignore_ascii_case("json")).unwrap_or(false),
        }
    }
}

/// Resolved rendering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// Agent renderer: JSON documents / NDJSON streams.
    pub json: bool,
    /// ANSI colors in human output.
    pub color: bool,
    /// Spinners / progress bars (drawn on stderr).
    pub progress: bool,
}

impl Mode {
    /// Rules:
    /// - JSON only with `--json` or `KOVAL_OUTPUT=json`.
    /// - Color: `--color never|always` is explicit; `auto` needs a tty on
    ///   stdout, no `NO_COLOR`, and `TERM` not `dumb`.
    /// - Progress: never in JSON mode, and only when both stdout and stderr
    ///   are terminals (a non-tty stdout means a script or agent is reading).
    /// - The CLI never prompts, so there is no interactive switch.
    pub fn resolve(json_flag: bool, color: ColorArg, env: &EnvSnapshot, stdout_tty: bool, stderr_tty: bool) -> Mode {
        let json = json_flag || env.output_json;
        let color = !json
            && match color {
                ColorArg::Never => false,
                ColorArg::Always => true,
                ColorArg::Auto => stdout_tty && !env.no_color && !env.term_dumb,
            };
        let progress = !json && stdout_tty && stderr_tty && !env.term_dumb;
        Mode { json, color, progress }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> EnvSnapshot {
        EnvSnapshot::default()
    }

    #[test]
    fn tty_gets_color_and_progress() {
        let m = Mode::resolve(false, ColorArg::Auto, &env(), true, true);
        assert_eq!(m, Mode { json: false, color: true, progress: true });
    }

    #[test]
    fn non_tty_stdout_is_plain() {
        let m = Mode::resolve(false, ColorArg::Auto, &env(), false, true);
        assert_eq!(m, Mode { json: false, color: false, progress: false });
    }

    #[test]
    fn no_color_env_disables_color_but_not_progress() {
        let e = EnvSnapshot { no_color: true, ..env() };
        let m = Mode::resolve(false, ColorArg::Auto, &e, true, true);
        assert!(!m.color && m.progress);
    }

    #[test]
    fn explicit_color_flag_beats_environment() {
        let e = EnvSnapshot { no_color: true, ..env() };
        assert!(Mode::resolve(false, ColorArg::Always, &e, false, false).color);
        assert!(!Mode::resolve(false, ColorArg::Never, &env(), true, true).color);
    }

    #[test]
    fn json_mode_has_no_color_or_progress() {
        let m = Mode::resolve(true, ColorArg::Always, &env(), true, true);
        assert_eq!(m, Mode { json: true, color: false, progress: false });
        let e = EnvSnapshot { output_json: true, ..env() };
        assert!(Mode::resolve(false, ColorArg::Auto, &e, true, true).json);
    }

    #[test]
    fn dumb_terminal_is_plain() {
        let e = EnvSnapshot { term_dumb: true, ..env() };
        let m = Mode::resolve(false, ColorArg::Auto, &e, true, true);
        assert!(!m.color && !m.progress);
    }
}
