//! How much of an answer is read. Each limit is above what a KOVAL server can
//! send of that kind; a larger answer comes from something else or from a
//! server that is broken, and would only fill the memory here.

use crate::error::{ErrorCode, KovalError};
use crate::text;
use reqwest::blocking::Response;
use std::io::Read;
use std::time::{Duration, Instant};

/// One record or acknowledgement, the public keys, and the text of a refusal.
pub const ONE: u64 = 1 << 20;
/// A log: the server keeps at most 8 MiB of one job (`MAX_JOB_LOG_BYTES`).
pub const LOG: u64 = 16 << 20;
/// A list. The largest is a page of the event log, 500 lines of at most 48 KiB.
pub const LIST: u64 = 32 << 20;
/// The status of a job, a plan, a provenance bundle: they hold what the server
/// found in every returned file. The process that looks may answer 32 MiB.
pub const DOCUMENT: u64 = 64 << 20;

pub fn too_large(limit: u64) -> KovalError {
    KovalError::new(ErrorCode::BadResponse, text!("the server's answer is larger than {limit} MiB, more than a KOVAL server sends here; it was not read", limit = limit >> 20))
}

/// One wait for data ends after the time limit of the request; this is for all
/// of them together, so that a server that sends drop by drop holds nobody.
const WITHIN: Duration = Duration::from_secs(120);

enum End {
    Reached,
    TooLate(Duration),
    Broken(std::io::Error),
}

/// The body up to a little more than `limit` bytes, and why it ended there.
fn start(mut resp: Response, limit: u64, within: Duration) -> (Vec<u8>, End) {
    let (begun, mut all, mut part) = (Instant::now(), Vec::new(), [0u8; 16 * 1024]);
    while all.len() as u64 <= limit {
        match resp.read(&mut part) {
            Ok(0) => break,
            Ok(n) => all.extend_from_slice(&part[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return (all, End::Broken(e)),
        }
        if begun.elapsed() > within {
            return (all, End::TooLate(within));
        }
    }
    (all, End::Reached)
}

/// The whole body, or an error when it is larger than `limit`.
pub(crate) fn whole(resp: Response, limit: u64, broken: impl Fn(reqwest::Error) -> KovalError) -> Result<Vec<u8>, KovalError> {
    if resp.content_length().is_some_and(|n| n > limit) {
        return Err(too_large(limit));
    }
    match start(resp, limit, WITHIN) {
        (all, End::Reached) if all.len() as u64 > limit => Err(too_large(limit)),
        (all, End::Reached) => Ok(all),
        (_, End::TooLate(within)) => Err(KovalError::new(ErrorCode::Timeout, text!("the answer did not end within {seconds} s", seconds = within.as_secs()))),
        // The reader wraps the error of the request.
        (_, End::Broken(e)) => Err(match e.downcast::<reqwest::Error>() {
            Ok(e) => broken(e),
            Err(e) => KovalError::new(ErrorCode::Network, text!("network request failed: {e}", e)),
        }),
    }
}

/// The start of the text of a refusal; what cannot be read is left out.
pub(crate) fn refusal(resp: Response) -> String {
    String::from_utf8_lossy(&start(resp, ONE, WITHIN).0).into_owned()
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
        let (all, end) = start(resp, ONE, Duration::from_millis(200));
        assert!(matches!(end, End::TooLate(_)) && all.len() < 1000, "{} bytes", all.len());
    }
}
