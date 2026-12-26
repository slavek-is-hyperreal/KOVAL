//! Live state of running jobs: the build output seen so far (a bounded ring
//! of lines), the build phase and the cancel request.
//!
//! Everything here comes from untrusted build code and is bounded:
//! - each job keeps at most [`RING_MAX_LINES`] lines and [`RING_MAX_BYTES`]
//!   bytes; older lines are dropped (readers are told with a gap);
//! - a line is cut at [`MAX_LINE_BYTES`] bytes, a partial line at
//!   [`MAX_PENDING_BYTES`];
//! - at most [`MAX_SERIAL_BYTES`] of console output per job are read at all.
//!
//! Readers never block the writer: a reader keeps only a cursor (a line
//! number) and copies lines out under a short lock. A slow reader that falls
//! behind the ring is told how many lines it missed (`gap`).
//!
//! Cancel: a running job has three states, `Running`, `CancelRequested` and
//! `Committing`. The worker enters `Committing` just before it signs the
//! provenance (the point of no return: the transparency log is
//! append-only); from then on a cancel is refused. Both moves take the same
//! lock, so a cancel and a finish never both win.

use sha2::Digest;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

/// Largest line kept, in bytes (after cleaning); longer lines are cut.
pub const MAX_LINE_BYTES: usize = 4096;
/// Largest partial line (no newline yet) buffered before it is cut.
pub const MAX_PENDING_BYTES: usize = 16 * 1024;
/// Lines kept per running job.
pub const RING_MAX_LINES: usize = 10_000;
/// Bytes kept per running job.
pub const RING_MAX_BYTES: usize = 1024 * 1024;
/// Console bytes read per job; the rest is drained and dropped.
pub const MAX_SERIAL_BYTES: u64 = 16 * 1024 * 1024;
/// Marker appended to a line that was cut.
pub const CUT_MARKER: &str = " [koval: line cut]";

/// Removes terminal control sequences and control characters from one line
/// of untrusted output and caps its length.
///
/// Removed: ANSI escape sequences (CSI `ESC [ ... final`, OSC `ESC ] ...
/// BEL|ESC \`, DCS/SOS/PM/APC strings up to `ESC \`, and other two-byte
/// or three-byte `ESC x` sequences), the 8-bit C1 controls (U+0080 to U+009F, which
/// include the single-character CSI), every other C0 control character and
/// DEL. A tab becomes a space. Invalid UTF-8 becomes U+FFFD. Unicode
/// direction overrides (U+202A to U+202E, U+2066 to U+2069) are removed too,
/// so a line cannot reorder what is shown after it.
pub fn clean_line(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(text.len().min(MAX_LINE_BYTES + CUT_MARKER.len()));
    let mut chars = text.chars().peekable();
    let mut cut = false;
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters and intermediates, then one final byte 0x40..=0x7E.
                Some('[') => {
                    for d in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&d) {
                            break;
                        }
                    }
                }
                // OSC, DCS, SOS, PM, APC: a string ended by BEL or ESC \.
                Some(']') | Some('P') | Some('X') | Some('^') | Some('_') => {
                    while let Some(d) = chars.next() {
                        if d == '\u{7}' {
                            break;
                        }
                        if d == '\u{1b}' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // ESC, intermediates 0x20..=0x2F, one final byte (charsets).
                Some('\u{20}'..='\u{2f}') => {
                    for d in chars.by_ref() {
                        if !('\u{20}'..='\u{2f}').contains(&d) {
                            break;
                        }
                    }
                }
                // Any other ESC x (keypad modes, resets, ...).
                _ => {}
            },
            '\t' => push_capped(&mut out, ' ', &mut cut),
            c if c.is_control() => {}
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
            c => push_capped(&mut out, c, &mut cut),
        }
        if cut {
            break;
        }
    }
    if cut {
        out.push_str(CUT_MARKER);
    }
    out
}

fn push_capped(out: &mut String, c: char, cut: &mut bool) {
    if out.len() + c.len_utf8() > MAX_LINE_BYTES {
        *cut = true;
    } else {
        out.push(c);
    }
}

/// Splits a byte stream into cleaned lines. `\r` is dropped (progress bars
/// redraw with it), `\n` ends a line. A partial line longer than
/// [`MAX_PENDING_BYTES`] is emitted cut, and the rest up to the next
/// newline is dropped.
#[derive(Default)]
pub struct LineSplitter {
    pending: Vec<u8>,
    skipping: bool,
}

impl LineSplitter {
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<String>) {
        for &b in bytes {
            match b {
                b'\n' => {
                    if !self.skipping {
                        out.push(clean_line(&self.pending));
                    }
                    self.pending.clear();
                    self.skipping = false;
                }
                b'\r' => {}
                _ if self.skipping => {}
                _ => {
                    self.pending.push(b);
                    if self.pending.len() >= MAX_PENDING_BYTES {
                        let mut l = clean_line(&self.pending);
                        if !l.ends_with(CUT_MARKER) {
                            l.push_str(CUT_MARKER);
                        }
                        out.push(l);
                        self.pending.clear();
                        self.skipping = true;
                    }
                }
            }
        }
    }

    /// The last line without a newline, if any.
    pub fn finish(&mut self, out: &mut Vec<String>) {
        if !self.pending.is_empty() && !self.skipping {
            out.push(clean_line(&self.pending));
        }
        self.pending.clear();
        self.skipping = false;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CancelState {
    Running,
    CancelRequested,
    Committing,
}

/// What a cancel request did to a running job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {
    /// The request is recorded (also when it was already recorded).
    Requested,
    /// The job is past the point of no return (signing its provenance).
    TooLate,
}

struct Inner {
    /// Changes when the lines are numbered anew (`restart_with`).
    numbering: u64,
    lines: VecDeque<(u64, String)>,
    bytes: usize,
    /// Number of the last line pushed (lines are numbered from 1).
    last_seq: u64,
    phase: Option<&'static str>,
    cancel: CancelState,
    /// `error_msg` of the cancelled job, when it is not the ordinary one.
    cancel_reason: Option<&'static str>,
    finished: bool,
    /// Hash of all lines pushed so far, to compare with the stored log.
    hash: sha2::Sha256,
    /// The live lines are exactly the first lines of the stored log.
    matches_stored: bool,
    has_stored: bool,
    serial_bytes: u64,
    splitter: LineSplitter,
}

/// Live state of one job.
pub struct JobLive {
    inner: Mutex<Inner>,
    /// Bumped on every change; readers wait on it.
    changed: tokio::sync::watch::Sender<u64>,
    cancel_flag: Arc<std::sync::atomic::AtomicBool>,
}

/// A batch of lines read by a cursor.
#[derive(Debug, Default, PartialEq)]
pub struct Batch {
    /// The numbering these lines belong to (see [`JobLive::restart_with`]).
    pub numbering: u64,
    /// Lines the reader missed because they left the ring: `(from, to)`.
    pub gap: Option<(u64, u64)>,
    /// Number of the first line in `lines`.
    pub first: u64,
    pub lines: Vec<String>,
}

impl Default for JobLive {
    fn default() -> Self {
        Self::new()
    }
}

impl JobLive {
    pub fn new() -> Self {
        let (changed, _) = tokio::sync::watch::channel(0);
        JobLive {
            inner: Mutex::new(Inner {
                numbering: 0,
                lines: VecDeque::new(),
                bytes: 0,
                last_seq: 0,
                phase: None,
                cancel: CancelState::Running,
                cancel_reason: None,
                finished: false,
                hash: sha2::Sha256::new(),
                matches_stored: false,
                has_stored: false,
                serial_bytes: 0,
                splitter: LineSplitter::default(),
            }),
            changed,
            cancel_flag: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves plain data; keep using it.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(&self) {
        self.changed.send_modify(|v| *v = v.wrapping_add(1));
    }

    /// Adds console bytes (from the VM's serial port). Never blocks on readers.
    pub fn push_bytes(&self, bytes: &[u8]) {
        let mut g = self.lock();
        let room = MAX_SERIAL_BYTES.saturating_sub(g.serial_bytes);
        if room == 0 {
            return;
        }
        let take = &bytes[..bytes.len().min(room as usize)];
        g.serial_bytes += take.len() as u64;
        let mut new = Vec::new();
        g.splitter.push(take, &mut new);
        if g.serial_bytes >= MAX_SERIAL_BYTES {
            g.splitter.finish(&mut new);
            new.push(format!("[koval: the live view stops after {} MiB; the full log follows when the job ends]", MAX_SERIAL_BYTES >> 20));
        }
        let any = !new.is_empty();
        for l in new {
            push_line(&mut g, l);
        }
        drop(g);
        if any {
            self.bump();
        }
    }

    /// Adds one line written by the server itself (already clean).
    pub fn push_line(&self, line: impl Into<String>) {
        let mut g = self.lock();
        let l = clean_line(line.into().as_bytes());
        push_line(&mut g, l);
        drop(g);
        self.bump();
    }

    /// Starts the lines again with `text` as the first ones: a second build
    /// begins, and the job log now has a header line before each build. The
    /// line numbers change, so readers are told to start over.
    pub fn restart_with(&self, text: &[u8]) {
        let mut new = Vec::new();
        let mut s = LineSplitter::default();
        s.push(text, &mut new);
        s.finish(&mut new);
        let mut g = self.lock();
        g.numbering += 1;
        g.lines.clear();
        g.bytes = 0;
        g.last_seq = 0;
        g.hash = sha2::Sha256::new();
        g.splitter = LineSplitter::default();
        for l in new {
            push_line(&mut g, l);
        }
        drop(g);
        self.bump();
    }

    /// Ends a console stream: a last line without a newline is emitted.
    pub fn flush_console(&self) {
        let mut g = self.lock();
        let mut new = Vec::new();
        g.splitter.finish(&mut new);
        let any = !new.is_empty();
        for l in new {
            push_line(&mut g, l);
        }
        drop(g);
        if any {
            self.bump();
        }
    }

    pub fn set_phase(&self, phase: &'static str) {
        self.lock().phase = Some(phase);
        self.bump();
    }

    pub fn phase(&self) -> Option<&'static str> {
        self.lock().phase
    }

    pub fn is_finished(&self) -> bool {
        self.lock().finished
    }

    /// Compares the live lines with the start of the stored log (cleaned the
    /// same way). When they match, line numbers mean the same in both and a
    /// reader can go on in the stored log where it stopped.
    pub fn compare_with_stored(&self, path: &std::path::Path) {
        let (n, live) = {
            let g = self.lock();
            (g.last_seq, g.hash.clone().finalize())
        };
        let mut h = sha2::Sha256::new();
        let mut seen = 0u64;
        if let Ok(bytes) = std::fs::read(path) {
            let mut lines = Vec::new();
            let mut s = LineSplitter::default();
            s.push(&bytes, &mut lines);
            s.finish(&mut lines);
            for l in lines.iter().take(n as usize) {
                hash_line(&mut h, l);
                seen += 1;
            }
        }
        let mut g = self.lock();
        g.has_stored = path.is_file();
        g.matches_stored = seen == n && h.finalize() == live;
    }

    /// Whether the job has a stored log at all.
    pub fn has_stored(&self) -> bool {
        self.lock().has_stored
    }

    pub fn matches_stored(&self) -> bool {
        self.lock().matches_stored
    }

    fn mark_finished(&self) {
        self.lock().finished = true;
        self.bump();
    }

    /// Lines after `cursor`, at most `max_lines` and about `max_bytes`.
    pub fn read_after(&self, cursor: u64, max_lines: usize, max_bytes: usize) -> Batch {
        let g = self.lock();
        let mut b = Batch { numbering: g.numbering, ..Default::default() };
        let oldest = g.lines.front().map(|(s, _)| *s).unwrap_or(g.last_seq + 1);
        let mut from = cursor + 1;
        if from < oldest {
            b.gap = Some((from, oldest - 1));
            from = oldest;
        }
        b.first = from;
        let start = (from - oldest) as usize;
        let mut bytes = 0;
        for (_, l) in g.lines.iter().skip(start) {
            if b.lines.len() >= max_lines || (bytes > 0 && bytes + l.len() > max_bytes) {
                break;
            }
            bytes += l.len();
            b.lines.push(l.clone());
        }
        b
    }

    pub fn last_seq(&self) -> u64 {
        self.lock().last_seq
    }

    /// A receiver that changes whenever new lines, a phase or the end arrive.
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Records a cancel request unless the job is past the point of no return.
    pub fn request_cancel(&self) -> CancelOutcome {
        self.cancel_with(None)
    }

    /// [`Self::request_cancel`] with the `error_msg` the job is to end with.
    /// The first request decides it.
    pub fn request_cancel_because(&self, reason: &'static str) -> CancelOutcome {
        self.cancel_with(Some(reason))
    }

    /// The reason given with the first cancel request, if it had one.
    pub fn cancel_reason(&self) -> Option<&'static str> {
        self.lock().cancel_reason
    }

    fn cancel_with(&self, reason: Option<&'static str>) -> CancelOutcome {
        let mut g = self.lock();
        match g.cancel {
            CancelState::Committing => CancelOutcome::TooLate,
            _ => {
                if g.cancel == CancelState::Running {
                    g.cancel_reason = reason;
                }
                g.cancel = CancelState::CancelRequested;
                self.cancel_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                drop(g);
                self.bump();
                CancelOutcome::Requested
            }
        }
    }

    pub fn cancel_requested(&self) -> bool {
        self.cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The flag that `run_with_timeout` watches.
    pub fn cancel_flag(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.cancel_flag.clone()
    }

    /// The point of no return. `false` when a cancel came first; after
    /// `true`, every cancel request is refused.
    pub fn begin_commit(&self) -> bool {
        let mut g = self.lock();
        if g.cancel == CancelState::CancelRequested {
            return false;
        }
        g.cancel = CancelState::Committing;
        true
    }
}

fn hash_line(h: &mut sha2::Sha256, l: &str) {
    h.update(l.as_bytes());
    h.update(b"\n");
}

fn push_line(g: &mut Inner, l: String) {
    hash_line(&mut g.hash, &l);
    g.last_seq += 1;
    g.bytes += l.len();
    let seq = g.last_seq;
    g.lines.push_back((seq, l));
    while g.lines.len() > RING_MAX_LINES || g.bytes > RING_MAX_BYTES {
        match g.lines.pop_front() {
            Some((_, old)) => g.bytes -= old.len(),
            None => break,
        }
    }
}

fn registry() -> &'static Mutex<HashMap<String, Arc<JobLive>>> {
    static R: OnceLock<Mutex<HashMap<String, Arc<JobLive>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The live state of a job that a worker is running, if any.
pub fn get(job_id: &str) -> Option<Arc<JobLive>> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).get(job_id).cloned()
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<JobLive>>> = const { RefCell::new(None) };
}

/// The job the current worker thread runs (set by [`register`]).
pub fn current() -> Option<Arc<JobLive>> {
    CURRENT.with(|c| c.borrow().clone())
}

/// Registration of a job while a worker runs it. Dropping it marks the job
/// finished for readers and removes it from the registry; readers that still
/// hold it can read the rest of the ring.
pub struct Registration {
    job_id: String,
    live: Arc<JobLive>,
}

impl Registration {
    pub fn live(&self) -> &Arc<JobLive> {
        &self.live
    }
}

/// Registers a job for the current thread (the worker's blocking thread).
pub fn register(job_id: &str) -> Registration {
    enter(job_id, Arc::new(JobLive::new()))
}

/// [`register`] with a state the caller already holds, so that it can cancel
/// the commands of this thread from outside (`POST /plan`).
pub fn enter(job_id: &str, live: Arc<JobLive>) -> Registration {
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(job_id.to_string(), live.clone());
    CURRENT.with(|c| *c.borrow_mut() = Some(live.clone()));
    Registration { job_id: job_id.to_string(), live }
}

impl Drop for Registration {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = None);
        let mut r = registry().lock().unwrap_or_else(|e| e.into_inner());
        if r.get(&self.job_id).is_some_and(|l| Arc::ptr_eq(l, &self.live)) {
            r.remove(&self.job_id);
        }
        drop(r);
        self.live.mark_finished();
    }
}

/// Limits on open log streams, per principal and in total.
pub struct StreamSlots {
    per_principal: usize,
    total: usize,
    open: Mutex<HashMap<i64, usize>>,
}

impl Default for StreamSlots {
    /// `KOVAL_LOG_STREAMS_PER_USER` (default 4) and `KOVAL_LOG_STREAMS_TOTAL` (default 64).
    fn default() -> Self {
        let n = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.trim().parse::<usize>().ok()).filter(|n| *n >= 1).unwrap_or(d);
        StreamSlots::new(n("KOVAL_LOG_STREAMS_PER_USER", 4), n("KOVAL_LOG_STREAMS_TOTAL", 64))
    }
}

impl StreamSlots {
    pub fn new(per_principal: usize, total: usize) -> Self {
        StreamSlots { per_principal, total, open: Mutex::new(HashMap::new()) }
    }

    /// A slot for one stream, released when the guard is dropped (also when
    /// the client goes away). `None` when a limit is reached.
    pub fn acquire(self: &Arc<Self>, principal: i64) -> Option<StreamSlot> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let total: usize = open.values().sum();
        let mine = open.get(&principal).copied().unwrap_or(0);
        if total >= self.total || mine >= self.per_principal {
            return None;
        }
        open.insert(principal, mine + 1);
        Some(StreamSlot { slots: self.clone(), principal })
    }

    /// Open streams: `(of this principal, in total)`.
    pub fn count(&self, principal: i64) -> (usize, usize) {
        let open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        (open.get(&principal).copied().unwrap_or(0), open.values().sum())
    }
}

pub struct StreamSlot {
    slots: Arc<StreamSlots>,
    principal: i64,
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut open = self.slots.open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = open.get_mut(&self.principal) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.principal);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_line_removes_escapes_and_controls() {
        assert_eq!(clean_line(b"\x1b[31mred\x1b[0m plain"), "red plain");
        assert_eq!(clean_line(b"a\x1b]0;evil title\x07b"), "ab");
        assert_eq!(clean_line(b"a\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\b"), "alinkb");
        assert_eq!(clean_line(b"x\x1bPdcs\x1b\\y"), "xy");
        assert_eq!(clean_line(b"\x1b(Bok\x1b=\x07\x08\x7f"), "ok");
        assert_eq!(clean_line("c1\u{9b}31m".as_bytes()), "c131m");
        assert_eq!(clean_line("rtl\u{202e}txt\u{2066}".as_bytes()), "rtltxt");
        assert_eq!(clean_line("a\u{61c}b\u{200b}c\u{2028}d".as_bytes()), "abcd");
        assert_eq!(clean_line(b"tab\there"), "tab here");
        assert_eq!(clean_line(b"bad \xff utf8"), "bad \u{fffd} utf8");
        // An unterminated sequence eats the rest of the line, never more.
        assert_eq!(clean_line(b"keep\x1b[12;"), "keep");
        assert_eq!(clean_line(b"keep\x1b]never ends"), "keep");
    }

    #[test]
    fn clean_line_caps_on_a_char_boundary() {
        let long = "\u{17c}".repeat(MAX_LINE_BYTES); // 2 bytes each
        let l = clean_line(long.as_bytes());
        assert!(l.ends_with(CUT_MARKER));
        assert!(l.len() <= MAX_LINE_BYTES + CUT_MARKER.len());
        assert!(l.is_char_boundary(l.len() - CUT_MARKER.len()));
    }

    #[test]
    fn splitter_handles_partial_lines_cr_and_huge_lines() {
        let mut s = LineSplitter::default();
        let mut out = Vec::new();
        s.push(b"one\r\ntw", &mut out);
        assert_eq!(out, vec!["one"]);
        s.push(b"o\nprogress 10%\rprogress 100%\n", &mut out);
        assert_eq!(out, vec!["one", "two", "progress 10%progress 100%"]);
        out.clear();
        s.push(&vec![b'x'; MAX_PENDING_BYTES * 3], &mut out);
        s.push(b"tail\nnext\n", &mut out);
        assert_eq!(out.len(), 2, "one cut line, the rest of it dropped, then the next line");
        assert!(out[0].ends_with(CUT_MARKER) && out[0].len() <= MAX_LINE_BYTES + CUT_MARKER.len());
        assert_eq!(out[1], "next");
        out.clear();
        s.push(b"no newline", &mut out);
        s.finish(&mut out);
        assert_eq!(out, vec!["no newline"]);
    }

    #[test]
    fn ring_is_bounded_and_slow_readers_get_a_gap() {
        let live = JobLive::new();
        for i in 0..(RING_MAX_LINES + 500) {
            live.push_bytes(format!("line {i}\n").as_bytes());
        }
        assert_eq!(live.last_seq(), (RING_MAX_LINES + 500) as u64);
        let b = live.read_after(0, 10, 1 << 20);
        assert_eq!(b.gap, Some((1, 500)));
        assert_eq!(b.first, 501);
        assert_eq!(b.lines[0], "line 500");
        // A reader that keeps up gets no gap and exactly the next lines.
        let b = live.read_after(10_000, 3, 1 << 20);
        assert_eq!(b.gap, None);
        assert_eq!(b.first, 10_001);
        assert_eq!(b.lines, vec!["line 10000", "line 10001", "line 10002"]);
        // Up to date: nothing.
        assert!(live.read_after(live.last_seq(), 10, 1 << 20).lines.is_empty());
        // Bytes bound: big lines push the ring below the line count.
        let big = "y".repeat(MAX_LINE_BYTES - 1);
        for _ in 0..1000 {
            live.push_bytes(format!("{big}\n").as_bytes());
        }
        let g = live.lock();
        assert!(g.bytes <= RING_MAX_BYTES && g.lines.len() < RING_MAX_LINES);
    }

    #[test]
    fn batch_respects_byte_limit_but_always_makes_progress() {
        let live = JobLive::new();
        live.push_bytes(&[b"a".repeat(3000), b"\n".to_vec(), b"b".repeat(3000), b"\n".to_vec()].concat());
        let b = live.read_after(0, 100, 1000);
        assert_eq!(b.lines.len(), 1, "one line larger than the limit is still sent");
    }

    #[test]
    fn serial_input_is_capped() {
        let live = JobLive::new();
        let chunk = vec![b'z'; 1 << 20];
        for _ in 0..(MAX_SERIAL_BYTES >> 20) + 4 {
            live.push_bytes(&chunk);
        }
        assert_eq!(live.lock().serial_bytes, MAX_SERIAL_BYTES);
        let last = live.read_after(live.last_seq() - 1, 1, 1 << 20);
        assert!(last.lines[0].contains("live view stops"), "{:?}", last.lines);
    }

    #[test]
    fn cancel_and_commit_exclude_each_other() {
        let a = JobLive::new();
        assert_eq!(a.request_cancel(), CancelOutcome::Requested);
        assert_eq!(a.request_cancel(), CancelOutcome::Requested, "idempotent");
        assert!(a.cancel_requested());
        assert!(!a.begin_commit(), "a cancel before the commit wins");
        let b = JobLive::new();
        assert!(b.begin_commit());
        assert_eq!(b.request_cancel(), CancelOutcome::TooLate);
        assert!(!b.cancel_requested());
    }

    #[test]
    fn registration_is_per_thread_and_removed_on_drop() {
        let id = uuid::Uuid::new_v4().to_string();
        let reg = register(&id);
        assert!(get(&id).is_some());
        assert!(current().is_some_and(|c| Arc::ptr_eq(&c, reg.live())));
        let other = std::thread::spawn(|| current().is_none()).join().unwrap();
        assert!(other, "another thread has no current job");
        let kept = get(&id).unwrap();
        drop(reg);
        assert!(get(&id).is_none());
        assert!(current().is_none());
        assert!(kept.is_finished());
    }

    #[test]
    fn live_lines_are_compared_with_the_stored_log() {
        let p = std::env::temp_dir().join(format!("koval_cmp_{}", uuid::Uuid::new_v4()));
        std::fs::write(&p, "a\n\x1b[1mb\x1b[0m\nc\n").unwrap();
        for (live, want) in [("", true), ("a\nb\n", true), ("a\nb\nc\n", true), ("a\nc\n", false), ("a\nb\nc\nd\n", false)] {
            let l = JobLive::new();
            l.push_bytes(live.as_bytes());
            l.compare_with_stored(&p);
            assert_eq!(l.matches_stored(), want, "{live:?}");
        }
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn stream_slots_limit_and_release() {
        let s = Arc::new(StreamSlots::new(2, 3));
        let a1 = s.acquire(1).unwrap();
        let _a2 = s.acquire(1).unwrap();
        assert!(s.acquire(1).is_none(), "per principal");
        let _b1 = s.acquire(2).unwrap();
        assert!(s.acquire(3).is_none(), "total");
        drop(a1);
        assert_eq!(s.count(1), (1, 2));
        assert!(s.acquire(3).is_some());
    }
}
