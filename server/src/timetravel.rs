//! Time-travel test (`[time_travel]` in `koval.toml`).
//!
//! After a successful build, the guest runs one of the returned programs once
//! at the real time (the baseline) and once per chosen instant with the VM's
//! `CLOCK_REALTIME` set to that instant, so clock overflows (signed 32-bit
//! `time_t` on 2038-01-19T03:14:07Z, unsigned 32-bit in 2106, the NTP era in
//! 2036) show up now. The clock is set inside the microVM by the guest script
//! (`deploy/firecracker/guest-time-travel.sh`, `date -u -s @N`): the VM clock
//! is the right layer, because time namespaces do not offset `CLOCK_REALTIME`
//! and `LD_PRELOAD` tricks miss static binaries and raw syscalls.
//!
//! Everything reaching the guest is validated here: the instants are integer
//! epoch seconds, the command is an argv list (never a shell string) whose
//! first element names a file the build returned. The guest reports one exit
//! status per run; the report is untrusted (it comes from the VM that ran the
//! project's code) and is parsed strictly.
//!
//! Errors carry `KV-B0007` (clock-dependent failure: passes at the real time,
//! fails at an instant) or `KV-B0008` (no verdict: invalid table, the command
//! fails at the real time too, the clock could not be set, missing results).

use serde::{Deserialize, Serialize};
use std::path::Path;

pub const CODE_CLOCK: &str = "KV-B0007";
pub const CODE_FAILED: &str = "KV-B0008";

/// Named instants: a few seconds before (or after) a known overflow.
pub const PRESETS: &[(&str, &str)] = &[
    // Signed 32-bit time_t overflows at 2038-01-19T03:14:07Z (2^31 - 1).
    ("y2038", "2038-01-19T03:14:00Z"),
    ("y2038-after", "2038-01-19T03:15:00Z"),
    // NTP era 0 ends at 2036-02-07T06:28:16Z.
    ("ntp-2036", "2036-02-07T06:28:00Z"),
    // Unsigned 32-bit seconds overflow at 2106-02-07T06:28:15Z (2^32 - 1).
    ("y2106", "2106-02-07T06:28:00Z"),
];

const MAX_INSTANTS: usize = 8;
const MAX_ARGS: usize = 32;
const MAX_ARG_BYTES: usize = 256;
const DEFAULT_TIMEOUT: u32 = 60;
const MAX_TIMEOUT: u32 = 600;
/// Earliest accepted instant: 2000-01-01T00:00:00Z.
const MIN_EPOCH: i64 = 946_684_800;
/// Instants must be before 2200-01-01T00:00:00Z. Linux refuses to set the
/// clock beyond about 2232 (KTIME_SEC_MAX minus 30 years of uptime).
const MAX_EPOCH_EXCLUSIVE: i64 = 7_258_118_400;
/// Size cap of the guest's result file.
const MAX_RESULTS_BYTES: u64 = 4096;
/// Guest path of the results, relative to the returned output directory.
pub const RESULTS_DIR: &str = ".koval-time-travel";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnFailure {
    Error,
    Warn,
}

/// One instant to test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Instant {
    /// The preset name or the timestamp as written.
    pub label: String,
    /// Canonical RFC 3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
    pub at: String,
    pub epoch: i64,
}

/// A validated `[time_travel]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Policy {
    /// argv: a returned program's file name, then its arguments.
    pub run: Vec<String>,
    pub at: Vec<Instant>,
    pub on_failure: OnFailure,
    /// Limit of each run, seconds.
    pub timeout_secs: u32,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawTable {
    run: Option<Vec<String>>,
    at: Option<Vec<String>>,
    on_failure: Option<String>,
    timeout_secs: Option<i64>,
}

#[derive(Deserialize, Default)]
struct RawFile {
    time_travel: Option<RawTable>,
}

fn err(m: impl std::fmt::Display) -> String {
    format!("{}: koval.toml [time_travel]: {}", CODE_FAILED, m)
}

/// Parses one instant: a preset name or exactly `YYYY-MM-DDTHH:MM:SSZ`.
pub fn parse_instant(s: &str) -> Result<Instant, String> {
    let (label, text) = match PRESETS.iter().find(|(n, _)| *n == s) {
        Some((n, t)) => (n.to_string(), *t),
        None => (s.to_string(), s),
    };
    let b = text.as_bytes();
    let shape_ok = b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        });
    if !shape_ok {
        let names: Vec<&str> = PRESETS.iter().map(|(n, _)| *n).collect();
        return Err(err(format!(
            "at: {:?} is neither a preset ({}) nor a UTC timestamp of the form 2038-01-19T03:14:00Z",
            truncate(s),
            names.join(", ")
        )));
    }
    let epoch = crate::clock::utc_seconds(&text[..19]).map_err(|e| err(format!("at: {:?}: {}", truncate(s), e)))?;
    if !(MIN_EPOCH..MAX_EPOCH_EXCLUSIVE).contains(&epoch) {
        return Err(err(format!(
            "at: {} is outside the supported range 2000-01-01T00:00:00Z .. 2199-12-31T23:59:59Z",
            text
        )));
    }
    Ok(Instant {
        label,
        at: text.to_string(),
        epoch,
    })
}

fn truncate(s: &str) -> String {
    s.chars().take(64).collect()
}

fn valid_arg(a: &str) -> bool {
    a.len() <= MAX_ARG_BYTES && !a.chars().any(|c| c.is_control())
}

/// Parses `[time_travel]`; `Ok(None)` when the table is absent. A second
/// parse of `koval.toml`, like `[swarog]` and `[source]`.
pub fn parse_policy(raw_toml: &str) -> Result<Option<Policy>, String> {
    let f: RawFile = toml::from_str(raw_toml).map_err(|e| err(e.message()))?;
    let t = match f.time_travel {
        Some(t) => t,
        None => return Ok(None),
    };
    let run = t.run.unwrap_or_default();
    let name = run.first().ok_or_else(|| {
        err("run is required: the returned program and its arguments, for example run = [\"mytool\", \"--self-test\"]")
    })?;
    if name.is_empty() || name.contains('/') || name.starts_with('.') || !valid_arg(name) {
        return Err(err(format!(
            "run: the first element must be the file name of a program the build returns (no '/', not starting with '.'), not {:?}",
            truncate(name)
        )));
    }
    if run.len() > MAX_ARGS {
        return Err(err(format!("run: at most {} elements", MAX_ARGS)));
    }
    if let Some(a) = run.iter().find(|a| !valid_arg(a)) {
        return Err(err(format!(
            "run: arguments are at most {} bytes without control characters: {:?}",
            MAX_ARG_BYTES,
            truncate(a)
        )));
    }
    let raw_at =
        t.at.unwrap_or_else(|| vec!["y2038".to_string(), "y2038-after".to_string()]);
    if raw_at.is_empty() || raw_at.len() > MAX_INSTANTS {
        return Err(err(format!("at: between 1 and {} instants", MAX_INSTANTS)));
    }
    let mut at: Vec<Instant> = Vec::new();
    for s in &raw_at {
        let i = parse_instant(s)?;
        if at.iter().any(|x| x.epoch == i.epoch) {
            return Err(err(format!("at: {} is listed twice", i.at)));
        }
        at.push(i);
    }
    let on_failure = match t.on_failure.as_deref() {
        None | Some("error") => OnFailure::Error,
        Some("warn") => OnFailure::Warn,
        Some(o) => {
            return Err(err(format!(
                "on_failure: expected \"error\" or \"warn\", not {:?}",
                truncate(o)
            )))
        }
    };
    let timeout_secs = match t.timeout_secs {
        None => DEFAULT_TIMEOUT,
        Some(n) if (1..=MAX_TIMEOUT as i64).contains(&n) => n as u32,
        Some(_) => return Err(err(format!("timeout_secs: between 1 and {}", MAX_TIMEOUT))),
    };
    Ok(Some(Policy {
        run,
        at,
        on_failure,
        timeout_secs,
    }))
}

/// Refuses targets the build VM cannot execute (time travel runs the program).
pub fn check_runnable(target: Option<&str>) -> Result<(), String> {
    match target {
        None => Ok(()),
        Some(t) if t.starts_with(&format!("{}-", std::env::consts::ARCH)) && t.contains("-linux") => Ok(()),
        // The x86-64 VM runs 32-bit programs, and its C image has the libraries.
        Some(crate::ctarget::I686 | "i686-unknown-linux-musl") if std::env::consts::ARCH == "x86_64" => Ok(()),
        Some(t) => Err(format!(
            "{}: [time_travel] runs the built program in the build VM, which cannot execute target {}",
            CODE_FAILED, t
        )),
    }
}

impl Policy {
    /// Part of the cache key: argv, instants, policy and timeout.
    pub fn cache_string(&self) -> String {
        let epochs: Vec<String> = self.at.iter().map(|i| i.epoch.to_string()).collect();
        format!(
            "run={};at={};on_failure={};timeout={}",
            serde_json::to_string(&self.run).unwrap_or_default(),
            epochs.join(","),
            match self.on_failure {
                OnFailure::Error => "error",
                OnFailure::Warn => "warn",
            },
            self.timeout_secs
        )
    }

    /// Contents of `/run/ctl/tt-spec` before NUL-joining: the per-run
    /// timeout, then the instants as epoch seconds.
    pub fn guest_spec(&self) -> Vec<String> {
        let mut v = vec![self.timeout_secs.to_string()];
        v.extend(self.at.iter().map(|i| i.epoch.to_string()));
        v
    }

    /// Upper bound of the extra VM time: every run plus kill grace and setup.
    pub fn extra_timeout_secs(&self) -> u64 {
        (self.at.len() as u64 + 1) * (self.timeout_secs as u64 + 15)
    }
}

/// Status of one run as the guest reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reported {
    Exit(i32),
    ClockError,
}

/// Parses `<index> <status>` lines; exactly one per run, in order.
pub fn parse_results(text: &str, runs: usize) -> Result<Vec<Reported>, String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != runs {
        return Err(format!(
            "expected {} result lines, got {}",
            runs,
            lines.len()
        ));
    }
    let mut out = Vec::new();
    for (n, l) in lines.iter().enumerate() {
        let (idx, status) = l
            .split_once(' ')
            .ok_or_else(|| format!("bad result line {}", n + 1))?;
        if idx != n.to_string() {
            return Err(format!(
                "result line {} has index {:?}",
                n + 1,
                truncate(idx)
            ));
        }
        let r = if status == "clock-error" && n > 0 {
            Reported::ClockError
        } else if !status.is_empty()
            && status.len() <= 3
            && status.bytes().all(|b| b.is_ascii_digit())
        {
            let c: i32 = status
                .parse()
                .map_err(|_| format!("bad status on line {}", n + 1))?;
            if c > 255 {
                return Err(format!("bad status on line {}", n + 1));
            }
            Reported::Exit(c)
        } else {
            return Err(format!(
                "bad status on line {}: {:?}",
                n + 1,
                truncate(status)
            ));
        };
        out.push(r);
    }
    Ok(out)
}

/// One run in the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunResult {
    /// `"real time"` for the baseline, else the instant's label.
    pub label: String,
    /// The instant (RFC 3339 UTC); `None` for the baseline.
    pub at: Option<String>,
    pub exit_status: i32,
    /// `pass`, `fail`, `timeout` or `signal`.
    pub outcome: &'static str,
    /// The signal when the status is 128 + N (the shell's convention).
    pub signal: Option<i32>,
}

impl RunResult {
    fn new(label: String, at: Option<String>, status: i32) -> Self {
        let (outcome, signal) = match status {
            0 => ("pass", None),
            // GNU timeout: 124 when the limit was hit, 137 when it had to SIGKILL.
            124 => ("timeout", None),
            129..=192 => ("signal", Some(status - 128)),
            _ => ("fail", None),
        };
        RunResult {
            label,
            at,
            exit_status: status,
            outcome,
            signal,
        }
    }
    pub fn passed(&self) -> bool {
        self.exit_status == 0
    }
    fn describe(&self) -> String {
        let what = match (self.outcome, self.signal) {
            ("timeout", _) => "timed out".to_string(),
            ("signal", Some(s)) => format!("exit status {} (signal {})", self.exit_status, s),
            _ => format!("exit status {}", self.exit_status),
        };
        match &self.at {
            Some(at) if at != &self.label => format!("{} ({}): {}", self.label, at, what),
            _ => format!("{}: {}", self.label, what),
        }
    }
}

/// `build_metadata.time_travel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub run: Vec<String>,
    pub on_failure: OnFailure,
    pub timeout_secs: u32,
    pub baseline: RunResult,
    pub instants: Vec<RunResult>,
    /// `pass`, `clock_dependent_failure`, `baseline_failed` or
    /// `not_runnable_here`.
    pub verdict: &'static str,
    pub warnings: Vec<String>,
}

/// SIGILL, as the shell reports it.
const STATUS_SIGILL: i32 = 132;

/// Turns the guest's statuses into a report and, when the job must fail,
/// the error message. A clock that could not be set always fails the job
/// (the test did not happen); test failures follow `on_failure`.
///
/// The program is built for the target CPU but runs on the build host. An
/// illegal instruction already at the real time most likely means that the
/// target is newer, which is no fault of the build: never an error, only a
/// warning with its own verdict.
pub fn evaluate(p: &Policy, reported: &[Reported]) -> (Option<Report>, Option<String>) {
    let cmd = p.run.join(" ");
    let status = |r: &Reported| match r {
        Reported::Exit(c) => Some(*c),
        Reported::ClockError => None,
    };
    if reported.len() != p.at.len() + 1 {
        return (
            None,
            Some(format!(
                "{}: time-travel test of `{}`: incomplete results",
                CODE_FAILED, cmd
            )),
        );
    }
    if let Some(i) = reported
        .iter()
        .skip(1)
        .position(|r| *r == Reported::ClockError)
    {
        return (
            None,
            Some(format!(
                "{}: time-travel test of `{}`: the guest clock could not be set to {} ({}); no verdict",
                CODE_FAILED, cmd, p.at[i].label, p.at[i].at
            )),
        );
    }
    let baseline = RunResult::new(
        "real time".to_string(),
        None,
        status(&reported[0]).unwrap_or(255),
    );
    let instants: Vec<RunResult> =
        p.at.iter()
            .zip(reported.iter().skip(1))
            .map(|(i, r)| {
                RunResult::new(
                    i.label.clone(),
                    Some(i.at.clone()),
                    status(r).unwrap_or(255),
                )
            })
            .collect();
    let failed: Vec<&RunResult> = instants.iter().filter(|r| !r.passed()).collect();
    let all: Vec<String> = std::iter::once(&baseline)
        .chain(instants.iter())
        .map(|r| r.describe())
        .collect();
    let (verdict, message) = if baseline.exit_status == STATUS_SIGILL {
        (
            "not_runnable_here",
            Some(format!(
                "{}: time-travel test: `{}` stopped on an illegal instruction (SIGILL) at the real time; the build host's CPU probably lacks features of the target CPU. No verdict about the clock.",
                CODE_FAILED, cmd
            )),
        )
    } else if !baseline.passed() {
        (
            "baseline_failed",
            Some(format!(
                "{}: time-travel test: `{}` already fails at the real time, so failures at other instants say nothing about the clock ({}). See the job log.",
                CODE_FAILED,
                cmd,
                all.join("; ")
            )),
        )
    } else if !failed.is_empty() {
        let f: Vec<String> = failed.iter().map(|r| r.describe()).collect();
        (
            "clock_dependent_failure",
            Some(format!(
                "{}: clock-dependent failure: `{}` passes at the real time but fails with the clock set to {}. All runs: {}. See the job log.",
                CODE_CLOCK,
                cmd,
                f.join("; "),
                all.join("; ")
            )),
        )
    } else {
        ("pass", None)
    };
    let mut report = Report {
        run: p.run.clone(),
        on_failure: p.on_failure,
        timeout_secs: p.timeout_secs,
        baseline,
        instants,
        verdict,
        warnings: Vec::new(),
    };
    let on_failure = if verdict == "not_runnable_here" {
        OnFailure::Warn
    } else {
        p.on_failure
    };
    match (message, on_failure) {
        (Some(m), OnFailure::Error) => (Some(report), Some(m)),
        (Some(m), OnFailure::Warn) => {
            report.warnings.push(m);
            (Some(report), None)
        }
        (None, _) => (Some(report), None),
    }
}

/// Reads the guest's results from a returned output directory and evaluates
/// them. `Err` is the job's error message.
pub fn report_from_outputs(p: &Policy, out_dir: &Path) -> Result<Report, String> {
    let dir = out_dir.join(RESULTS_DIR);
    let f = dir.join("results");
    let meta = std::fs::symlink_metadata(&f).map_err(|_| {
        format!(
            "{}: time-travel test of `{}`: the guest reported no results (is `{}` among the returned programs?). See the job log.",
            CODE_FAILED,
            p.run.join(" "),
            p.run[0]
        )
    })?;
    if !meta.is_file() || meta.len() > MAX_RESULTS_BYTES {
        return Err(format!(
            "{}: time-travel results rejected (not a small regular file)",
            CODE_FAILED
        ));
    }
    let text = std::fs::read_to_string(&f)
        .map_err(|e| format!("{}: time-travel results: {}", CODE_FAILED, e))?;
    let reported = parse_results(&text, p.at.len() + 1).map_err(|e| {
        format!(
            "{}: time-travel test of `{}`: results rejected: {}. See the job log.",
            CODE_FAILED,
            p.run.join(" "),
            e
        )
    })?;
    match evaluate(p, &reported) {
        (_, Some(e)) => Err(e),
        (Some(r), None) => Ok(r),
        (None, None) => Err(format!("{}: time-travel test: no report", CODE_FAILED)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(toml_text: &str) -> Policy {
        parse_policy(toml_text).unwrap().expect("table present")
    }

    #[test]
    fn presets_are_the_documented_instants() {
        let e = |s: &str| parse_instant(s).unwrap().epoch;
        // 2^31 - 1 is 03:14:07; the preset starts 7 seconds earlier.
        assert_eq!(e("y2038"), i32::MAX as i64 - 7);
        assert_eq!(e("y2038-after"), i32::MAX as i64 + 53);
        assert_eq!(e("2038-01-19T03:14:07Z"), i32::MAX as i64);
        assert_eq!(e("y2106"), u32::MAX as i64 - 15);
        // NTP era 0 ends at 2^32 seconds after 1900-01-01 = 2085978496 Unix.
        assert_eq!(e("ntp-2036"), 2_085_978_496 - 16);
        assert_eq!(parse_instant("y2038").unwrap().at, "2038-01-19T03:14:00Z");
        assert_eq!(parse_instant("y2038").unwrap().label, "y2038");
    }

    #[test]
    fn absent_table_is_none_and_defaults_apply() {
        assert_eq!(parse_policy("").unwrap(), None);
        assert_eq!(parse_policy("[[rules]]\nmin_cores = 1\n").unwrap(), None);
        let p = policy("[time_travel]\nrun = [\"y2038check\"]\n");
        assert_eq!(p.run, vec!["y2038check"]);
        let labels: Vec<&str> = p.at.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["y2038", "y2038-after"]);
        assert_eq!(p.on_failure, OnFailure::Error);
        assert_eq!(p.timeout_secs, 60);
        assert_eq!(p.guest_spec(), vec!["60", "2147483640", "2147483700"]);
    }

    #[test]
    fn full_table_parses() {
        let p = policy(
            "[time_travel]\nrun = [\"tool\", \"--self-test\", \"a b\"]\nat = [\"y2106\", \"2050-06-01T12:00:00Z\"]\non_failure = \"warn\"\ntimeout_secs = 5\n",
        );
        assert_eq!(p.run, vec!["tool", "--self-test", "a b"]);
        assert_eq!(p.at[1].epoch, 2_537_697_600);
        assert_eq!(p.on_failure, OnFailure::Warn);
        assert_eq!(p.timeout_secs, 5);
        assert_eq!(p.extra_timeout_secs(), 3 * 20);
    }

    #[test]
    fn invalid_tables_are_refused() {
        let bad = [
            ("[time_travel]\n", "run is required"),
            ("[time_travel]\nrun = []\n", "run is required"),
            ("[time_travel]\nrun = [\"bin/x\"]\n", "first element"),
            ("[time_travel]\nrun = [\"../x\"]\n", "first element"),
            ("[time_travel]\nrun = [\".hidden\"]\n", "first element"),
            ("[time_travel]\nrun = [\"\"]\n", "first element"),
            (
                "[time_travel]\nrun = [\"x\", \"a\\nb\"]\n",
                "control characters",
            ),
            (
                "[time_travel]\nrun = [\"x\", \"a\\u0000b\"]\n",
                "control characters",
            ),
            ("[time_travel]\nrun = \"x --flag\"\n", "[time_travel]"),
            ("[time_travel]\nrun = [\"x\"]\nat = []\n", "between 1 and 8"),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"y2038\", \"y2038\"]\n",
                "twice",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"y2038\", \"2038-01-19T03:14:00Z\"]\n",
                "twice",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2038-01-19 03:14:00\"]\n",
                "neither a preset",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2038-01-19T03:14:00+00:00\"]\n",
                "neither a preset",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2038-01-19T03:14:00.5Z\"]\n",
                "neither a preset",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2038-02-30T00:00:00Z\"]\n",
                "at:",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2038-01-19T25:00:00Z\"]\n",
                "at:",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"$(reboot)\"]\n",
                "neither a preset",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"1999-12-31T23:59:59Z\"]\n",
                "outside the supported range",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"2200-01-01T00:00:00Z\"]\n",
                "outside the supported range",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"9999-12-31T23:59:59Z\"]\n",
                "outside the supported range",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nat = [\"y2039\"]\n",
                "neither a preset",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\non_failure = \"ignore\"\n",
                "on_failure",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\ntimeout_secs = 0\n",
                "timeout_secs",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\ntimeout_secs = 601\n",
                "timeout_secs",
            ),
            (
                "[time_travel]\nrun = [\"x\"]\nfail_on = true\n",
                "unknown field",
            ),
        ];
        for (t, want) in bad {
            let e = parse_policy(t).unwrap_err();
            assert!(e.starts_with("KV-B0008"), "{}: {}", t, e);
            assert!(e.contains(want), "{}: expected {:?} in {}", t, want, e);
        }
        let many: Vec<String> = (0..9)
            .map(|n| format!("\"20{:02}-01-01T00:00:00Z\"", 40 + n))
            .collect();
        let e = parse_policy(&format!(
            "[time_travel]\nrun = [\"x\"]\nat = [{}]\n",
            many.join(",")
        ))
        .unwrap_err();
        assert!(e.contains("between 1 and 8"), "{}", e);
        let long = "a".repeat(257);
        assert!(parse_policy(&format!("[time_travel]\nrun = [\"x\", \"{}\"]\n", long)).is_err());
        let args: Vec<String> = (0..33).map(|n| format!("\"a{}\"", n)).collect();
        assert!(parse_policy(&format!(
            "[time_travel]\nrun = [\"x\", {}]\n",
            args.join(",")
        ))
        .is_err());
    }

    #[test]
    fn cache_string_covers_every_field() {
        let base = policy("[time_travel]\nrun = [\"x\"]\n");
        let variants = [
            "[time_travel]\nrun = [\"x\", \"-v\"]\n",
            "[time_travel]\nrun = [\"y\"]\n",
            "[time_travel]\nrun = [\"x\"]\nat = [\"y2038\"]\n",
            "[time_travel]\nrun = [\"x\"]\nat = [\"y2038-after\", \"y2038\"]\n",
            "[time_travel]\nrun = [\"x\"]\non_failure = \"warn\"\n",
            "[time_travel]\nrun = [\"x\"]\ntimeout_secs = 61\n",
        ];
        for v in variants {
            assert_ne!(base.cache_string(), policy(v).cache_string(), "{}", v);
        }
        // Argument boundaries are part of the key.
        assert_ne!(
            policy("[time_travel]\nrun = [\"x\", \"a b\"]\n").cache_string(),
            policy("[time_travel]\nrun = [\"x\", \"a\", \"b\"]\n").cache_string()
        );
        assert!(!base.cache_string().is_empty());
    }

    #[test]
    fn targets_the_vm_cannot_run_are_refused() {
        assert!(check_runnable(None).is_ok());
        let native = format!("{}-unknown-linux-musl", std::env::consts::ARCH);
        assert!(check_runnable(Some(&native)).is_ok());
        assert!(check_runnable(Some("wasm32-unknown-unknown"))
            .unwrap_err()
            .starts_with("KV-B0008"));
        assert!(check_runnable(Some("riscv64gc-unknown-linux-gnu")).is_err());
    }

    #[test]
    fn results_are_parsed_strictly() {
        assert_eq!(
            parse_results("0 0\n1 0\n2 1\n", 3).unwrap(),
            vec![Reported::Exit(0), Reported::Exit(0), Reported::Exit(1)]
        );
        assert_eq!(
            parse_results("0 0\n1 clock-error\n", 2).unwrap(),
            vec![Reported::Exit(0), Reported::ClockError]
        );
        for bad in [
            "0 0\n1 0\n",           // missing line
            "0 0\n1 0\n2 0\n3 0\n", // extra line
            "0 0\n2 0\n1 0\n",      // order
            "0 0\n1 -1\n2 0\n",
            "0 0\n1 256\n2 0\n",
            "0 0\n1 0x1\n2 0\n",
            "0 0\n1 \n2 0\n",
            "0 clock-error\n1 0\n2 0\n", // the baseline never sets the clock
            "0 0\n1 0 extra\n2 0\n",
        ] {
            assert!(parse_results(bad, 3).is_err(), "{:?}", bad);
        }
    }

    #[test]
    fn verdicts() {
        let p = policy("[time_travel]\nrun = [\"t\"]\n");
        let ex = |v: &[i32]| v.iter().map(|c| Reported::Exit(*c)).collect::<Vec<_>>();

        let (r, e) = evaluate(&p, &ex(&[0, 0, 0]));
        assert!(e.is_none());
        let r = r.unwrap();
        assert_eq!(r.verdict, "pass");
        assert!(r.instants.iter().all(|i| i.outcome == "pass"));

        // Passes now and just before the overflow, fails after it.
        let (r, e) = evaluate(&p, &ex(&[0, 0, 1]));
        let e = e.unwrap();
        assert!(e.starts_with("KV-B0007: clock-dependent failure"), "{}", e);
        assert!(
            e.contains("y2038-after (2038-01-19T03:15:00Z): exit status 1"),
            "{}",
            e
        );
        assert_eq!(r.unwrap().verdict, "clock_dependent_failure");

        // A crash is reported as a signal.
        let (r, _) = evaluate(&p, &ex(&[0, 139, 0]));
        let r = r.unwrap();
        assert_eq!(r.instants[0].outcome, "signal");
        assert_eq!(r.instants[0].signal, Some(11));
        let (r, _) = evaluate(&p, &ex(&[0, 124, 0]));
        assert_eq!(r.unwrap().instants[0].outcome, "timeout");

        // Failing at the real time is never called clock-dependent.
        let (r, e) = evaluate(&p, &ex(&[1, 1, 1]));
        assert!(e.unwrap().starts_with("KV-B0008"));
        assert_eq!(r.unwrap().verdict, "baseline_failed");

        // SIGILL at the real time (target CPU newer than the build host)
        // never fails the build, but SIGILL only at an instant does.
        let (r, e) = evaluate(&p, &ex(&[132, 132, 132]));
        assert!(e.is_none(), "{:?}", e);
        let r = r.unwrap();
        assert_eq!(
            (r.verdict, r.on_failure),
            ("not_runnable_here", OnFailure::Error)
        );
        assert!(r.warnings[0].contains("SIGILL"), "{:?}", r.warnings);
        assert!(evaluate(&p, &ex(&[0, 132, 0]))
            .1
            .unwrap()
            .starts_with("KV-B0007"));

        // A clock that cannot be set fails even under warn.
        let w = policy("[time_travel]\nrun = [\"t\"]\non_failure = \"warn\"\n");
        let (r, e) = evaluate(
            &w,
            &[Reported::Exit(0), Reported::ClockError, Reported::Exit(0)],
        );
        assert!(r.is_none());
        assert!(e.unwrap().contains("could not be set to y2038"));

        // Under warn, a clock-dependent failure is a warning, not an error.
        let (r, e) = evaluate(&w, &ex(&[0, 0, 1]));
        assert!(e.is_none());
        let r = r.unwrap();
        assert_eq!(r.verdict, "clock_dependent_failure");
        assert!(r.warnings[0].starts_with("KV-B0007"));

        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["instants"][1]["at"], "2038-01-19T03:15:00Z");
        assert_eq!(j["instants"][1]["exit_status"], 1);
        assert_eq!(j["on_failure"], "warn");
        assert_eq!(j["baseline"]["outcome"], "pass");
    }

    #[test]
    fn report_from_outputs_reads_the_guest_file() {
        let p = policy("[time_travel]\nrun = [\"t\"]\n");
        let dir = std::env::temp_dir().join(format!("koval_tt_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let e = report_from_outputs(&p, &dir).unwrap_err();
        assert!(
            e.starts_with("KV-B0008") && e.contains("no results"),
            "{}",
            e
        );
        std::fs::create_dir_all(dir.join(RESULTS_DIR)).unwrap();
        std::fs::write(dir.join(RESULTS_DIR).join("results"), "0 0\n1 0\n2 0\n").unwrap();
        assert_eq!(report_from_outputs(&p, &dir).unwrap().verdict, "pass");
        std::fs::write(dir.join(RESULTS_DIR).join("results"), "0 0\n1 0\n2 2\n").unwrap();
        assert!(report_from_outputs(&p, &dir)
            .unwrap_err()
            .starts_with("KV-B0007"));
        std::fs::write(dir.join(RESULTS_DIR).join("results"), "x".repeat(5000)).unwrap();
        assert!(report_from_outputs(&p, &dir)
            .unwrap_err()
            .contains("rejected"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
