//! How much of an answer is read. Each limit is above what a KOVAL server can
//! send of that kind; a larger answer comes from something else or from a
//! server that is broken, and would only fill the memory here.

use crate::error::{ErrorCode, KovalError};
use crate::text;
use reqwest::blocking::Response;
use std::io::Read;
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The most that is read, and how long the whole body may take. Without the
/// second a server that sends drop by drop, or nothing more, would hold the
/// reader.
#[derive(Debug, Clone, Copy)]
pub struct Limit {
    pub bytes: u64,
    pub within: Duration,
}

const fn limit(mib: u64, seconds: u64) -> Limit {
    Limit { bytes: mib << 20, within: Duration::from_secs(seconds) }
}

/// One record or acknowledgement, and the public keys.
pub const ONE: Limit = limit(1, 10);
/// A log: the server keeps at most 8 MiB of one job (`MAX_JOB_LOG_BYTES`).
pub const LOG: Limit = limit(16, 120);
/// A list. The largest is a page of the event log, 500 lines of at most 48 KiB.
pub const LIST: Limit = limit(32, 10);
/// The status of a job, a plan, a provenance bundle: they hold what the server
/// found in every returned file. The process that looks may answer 32 MiB.
pub const DOCUMENT: Limit = limit(64, 120);
/// The text of a refusal.
pub const REFUSAL: Limit = if cfg!(test) { limit(1, 1) } else { limit(1, 10) };

pub fn too_large(limit: Limit) -> KovalError {
    KovalError::new(ErrorCode::BadResponse, text!("the server's answer is larger than {limit} MiB, more than a KOVAL server sends here; it was not read", limit = limit.bytes >> 20))
}

enum End {
    Reached,
    TooLate,
    Broken(std::io::Error),
}

/// The body up to a little more than `limit.bytes`, and why it ended there. It
/// is read on a thread, because a request without a time limit of its own
/// waits for the next byte for ever; the thread ends with the connection.
fn start(mut resp: Response, limit: Limit) -> (Vec<u8>, End) {
    let begun = Instant::now();
    let (tx, rx) = sync_channel(16);
    std::thread::spawn(move || {
        let mut part = vec![0u8; 16 * 1024];
        loop {
            let read = match resp.read(&mut part) {
                Ok(0) => break,
                Ok(n) => Ok(part[..n].to_vec()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            let last = read.is_err();
            // Nobody listens any more: the answer is dropped, which hangs up.
            if tx.send(read).is_err() || last {
                break;
            }
        }
    });
    let mut all = Vec::new();
    while all.len() as u64 <= limit.bytes {
        match rx.recv_timeout(limit.within.saturating_sub(begun.elapsed())) {
            Ok(Ok(part)) => all.extend_from_slice(&part),
            Ok(Err(e)) => return (all, End::Broken(e)),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => return (all, End::TooLate),
        }
    }
    (all, End::Reached)
}

/// The whole body, or an error when it is larger or slower than `limit`.
pub(crate) fn whole(resp: Response, limit: Limit, broken: impl Fn(reqwest::Error) -> KovalError) -> Result<Vec<u8>, KovalError> {
    if resp.content_length().is_some_and(|n| n > limit.bytes) {
        return Err(too_large(limit));
    }
    match start(resp, limit) {
        (all, End::Reached) if all.len() as u64 > limit.bytes => Err(too_large(limit)),
        (all, End::Reached) => Ok(all),
        (_, End::TooLate) => Err(KovalError::new(ErrorCode::Timeout, text!("the answer did not end within {seconds} s", seconds = limit.within.as_secs()))),
        // The reader wraps the error of the request.
        (_, End::Broken(e)) => Err(match e.downcast::<reqwest::Error>() {
            Ok(e) => broken(e),
            Err(e) => KovalError::new(ErrorCode::Network, text!("network request failed: {e}", e)),
        }),
    }
}

/// The start of the text of a refusal; what cannot be read is left out.
pub(crate) fn refusal(resp: Response) -> String {
    String::from_utf8_lossy(&start(resp, REFUSAL).0).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_body_that_comes_drop_by_drop_is_not_waited_for() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let _ = c.read(&mut [0u8; 4096]);
            let _ = c.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n");
            while c.write_all(b" ").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let resp = crate::redirect::client().build().unwrap().get(url).send().unwrap();
        let (all, end) = start(resp, Limit { within: Duration::from_millis(200), ..ONE });
        assert!(matches!(end, End::TooLate) && all.len() < 1000, "{} bytes", all.len());
    }
}
