//! The phone code: KOVAL's own factor for the panel, where no computer with a
//! key is at hand. Six digits that change every 30 seconds.
//!
//! RFC 6238 (TOTP) over RFC 4226 (HOTP) with SHA-1, because common programs on
//! phones ignore every other setting. This file calculates and decides; it
//! stores nothing. The core keeps [`Secret`] encrypted and [`State`] beside it.
//!
//! **One transaction.** The core reads the state, calls [`State::check`] and
//! writes the state back in one write transaction (`BEGIN IMMEDIATE`), and it
//! commits also when the answer is no. Otherwise two requests at once use one
//! code twice, or wrong codes are not counted.

use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use serde::{Deserialize, Serialize};
use subtle::{ConditionallySelectable, ConstantTimeEq};
use zeroize::{Zeroize, Zeroizing};

/// Seconds a code is shown (RFC 6238, section 4.1: X).
pub const STEP_S: i64 = 30;
/// Wrong codes in a row that switch the phone code off.
pub const MAX_WRONG: u8 = 10;
/// 160 bits, as RFC 4226, section 4, R6, recommends.
pub const SECRET_LEN: usize = 20;

/// The secret shared with the phone. No `Debug`; wiped when dropped.
pub struct Secret(Zeroizing<[u8; SECRET_LEN]>);

impl Secret {
    /// 160 bits from the system's random source.
    pub fn generate() -> std::io::Result<Self> {
        let mut b = Zeroizing::new([0u8; SECRET_LEN]);
        SystemRandom::new().fill(&mut b[..]).map_err(|_| std::io::Error::other("no random source"))?;
        Ok(Secret(b))
    }

    pub fn from_bytes(b: &[u8; SECRET_LEN]) -> Self {
        Secret(Zeroizing::new(*b))
    }

    /// For storing it, encrypted.
    pub fn bytes(&self) -> &[u8; SECRET_LEN] {
        &self.0
    }

    /// For typing it into the phone: 32 characters (RFC 4648, section 6).
    pub fn base32(&self) -> Zeroizing<String> {
        const A: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut s = Zeroizing::new(String::with_capacity(32));
        // 5 bytes are 8 characters; 20 bytes need no padding.
        for five in self.0.as_chunks::<5>().0 {
            let n = five.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
            for i in (0..8).rev() {
                s.push(char::from(A[(n >> (5 * i) & 31) as usize]));
            }
        }
        s
    }

    /// The address a QR code holds ("Key URI Format" of Google Authenticator).
    /// It contains the secret: shown once, never logged. A colon divides the
    /// two names there, so one inside a name becomes "-".
    pub fn otpauth(&self, server: &str, person: &str) -> Zeroizing<String> {
        let (server, person) = (escaped(server), escaped(person));
        let secret = self.base32();
        Zeroizing::new(format!("otpauth://totp/{server}:{person}?secret={}&issuer={server}&algorithm=SHA1&digits=6&period={STEP_S}", *secret))
    }

    /// What the phone shows at `now`.
    #[cfg(test)]
    pub(crate) fn at(&self, now: i64) -> String {
        format!("{:06}", self.code((now / STEP_S).unsigned_abs()))
    }

    /// RFC 4226, section 5.3, with six digits.
    fn code(&self, step: u64) -> u32 {
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &self.0[..]);
        let tag = hmac::sign(&key, &step.to_be_bytes());
        let h = tag.as_ref();
        let at = usize::from(h[19] & 15);
        (u32::from_be_bytes([h[at], h[at + 1], h[at + 2], h[at + 3]]) & 0x7fff_ffff) % 1_000_000
    }
}

fn escaped(name: &str) -> String {
    let mut s = String::new();
    for b in name.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => s.push(char::from(b)),
            b':' => s.push('-'),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// What the core stores for one phone. A new secret starts with
/// `State::default()`; nothing else switches a phone code on again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// The 30-second step of the last accepted code. Only later ones count.
    pub last_step: Option<u64>,
    /// Wrong codes since the last accepted one; at [`MAX_WRONG`] it is off.
    pub wrong: u8,
}

/// The answer to a typed code. All but `Right` refuse. `Used` and `Wrong` get
/// the same sentence: "wrong, or already used; wait for the next one".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Answer {
    /// `wrong_before`: how many wrong codes came since the last right one. The
    /// person must hear of it: somebody who guesses a few times between two
    /// right codes never reaches [`MAX_WRONG`].
    Right { wrong_before: u8 },
    /// Not six digits; not counted, as it is no guess.
    Malformed,
    /// A real code, but not later than the last accepted one. Not counted: a
    /// double click or a clock that was set back must not switch the phone
    /// off, and whoever sends it gained nothing.
    Used,
    Wrong,
    /// This one was the tenth wrong code: tell the person at once.
    SwitchedOff,
    /// Off since earlier. Right codes are refused too, with the same answer.
    Off,
}

impl State {
    pub fn is_off(&self) -> bool {
        self.wrong >= MAX_WRONG
    }

    /// Checks `typed` at `now` (seconds since 1970) and changes the state; see
    /// the head of this file for how to store it. What counts is now, one step
    /// before (RFC 6238, section 5.2: the code was typed slowly) and one after
    /// (section 6: the phone's clock is ahead), if later than the last one used.
    pub fn check(&mut self, secret: &Secret, typed: &str, now: i64) -> Answer {
        if self.is_off() {
            return Answer::Off;
        }
        let Some(mut typed) = number(typed) else { return Answer::Malformed };
        let mut found = 0u64;
        // Always all three, without a branch on the result. When two steps have
        // the same code the later one counts, or the code would work twice.
        let now = now.div_euclid(STEP_S);
        for step in now.saturating_sub(1)..=now.saturating_add(1) {
            // Step 0 stands for "none"; nobody has a phone in January 1970.
            let step = u64::try_from(step).unwrap_or(0);
            let mut code = secret.code(step);
            found.conditional_assign(&step, code.ct_eq(&typed));
            code.zeroize();
        }
        typed.zeroize();
        if found == 0 {
            self.wrong += 1;
            return if self.is_off() { Answer::SwitchedOff } else { Answer::Wrong };
        }
        if self.last_step.is_some_and(|last| found <= last) {
            return Answer::Used;
        }
        let wrong_before = self.wrong;
        *self = State { last_step: Some(found), wrong: 0 };
        Answer::Right { wrong_before }
    }
}

/// Six ASCII digits; phones show them as "123 456", so spaces are left out.
fn number(typed: &str) -> Option<u32> {
    if typed.len() > 16 {
        return None;
    }
    let (mut n, mut digits) = (0, 0);
    for b in typed.bytes().filter(|b| *b != b' ') {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n * 10 + u32::from(b - b'0');
        digits += 1;
        if digits > 6 {
            return None;
        }
    }
    (digits == 6).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_766_620_815;
    const RIGHT: Answer = Answer::Right { wrong_before: 0 };

    /// The secret of the vectors in RFC 4226, appendix D, and RFC 6238, appendix B.
    fn rfc() -> Secret {
        Secret::from_bytes(b"12345678901234567890")
    }

    fn code(s: &Secret, now: i64) -> String {
        format!("{:06}", s.code((now / STEP_S).unsigned_abs()))
    }

    #[test]
    fn rfc_4226_appendix_d() {
        let want = [755224, 287082, 359152, 969429, 338314, 254676, 287922, 162583, 399871, 520489];
        for (step, want) in (0..).zip(want) {
            assert_eq!(rfc().code(step), want, "{step}");
        }
    }

    /// The table has eight digits; six digits are the last six of them.
    #[test]
    fn rfc_6238_appendix_b_sha1() {
        for (time, want) in [(59, "94287082"), (1111111109, "07081804"), (1111111111, "14050471"), (1234567890, "89005924"), (2000000000, "69279037"), (20000000000, "65353130")] {
            assert_eq!(code(&rfc(), time), want[2..]);
            assert_eq!(State::default().check(&rfc(), &want[2..], time), RIGHT, "{time}");
        }
    }

    #[test]
    fn one_step_of_tolerance_and_no_more() {
        let s = rfc();
        let typed = code(&s, NOW);
        for (steps, want) in [(-2, Answer::Wrong), (-1, RIGHT), (0, RIGHT), (1, RIGHT), (2, Answer::Wrong)] {
            assert_eq!(State::default().check(&s, &typed, NOW + steps * STEP_S), want, "{steps}");
        }
        // The edges of the step itself.
        let start = NOW - NOW % STEP_S;
        assert_eq!(State::default().check(&s, &typed, start + 59), RIGHT);
        assert_eq!(State::default().check(&s, &typed, start + 60), Answer::Wrong);
        assert_eq!(State::default().check(&s, &typed, start - 30), RIGHT);
        assert_eq!(State::default().check(&s, &typed, start - 31), Answer::Wrong);
        for now in [i64::MIN, -1, 0, i64::MAX] {
            let _ = State::default().check(&s, &typed, now);
        }
    }

    #[test]
    fn each_code_works_once_and_only_later_ones_after_it() {
        let s = rfc();
        let mut st = State::default();
        assert_eq!(st.check(&s, &code(&s, NOW), NOW), RIGHT);
        let after = st;
        assert_eq!(st.check(&s, &code(&s, NOW), NOW), Answer::Used);
        assert_eq!(st.check(&s, &code(&s, NOW), NOW + STEP_S), Answer::Used);
        // The one before it was never used, and is not good any more.
        assert_eq!(st.check(&s, &code(&s, NOW - STEP_S), NOW), Answer::Used);
        // The clock is set back an hour.
        assert_eq!(st.check(&s, &code(&s, NOW - 3600), NOW - 3600), Answer::Used);
        assert_eq!(st, after);
        assert_eq!(st.check(&s, &code(&s, NOW + STEP_S), NOW), RIGHT);
    }

    /// Two neighbouring steps with one code: found by search, checked by use.
    #[test]
    fn a_code_shared_by_two_steps_works_once() {
        let s = rfc();
        let step = (1_000_000u64..).find(|n| s.code(*n) == s.code(n + 1)).unwrap();
        let now = i64::try_from(step).unwrap() * STEP_S;
        let typed = code(&s, now);
        let mut st = State::default();
        assert_eq!(st.check(&s, &typed, now), RIGHT);
        assert_eq!(st.last_step, Some(step + 1));
        assert_eq!(st.check(&s, &typed, now + STEP_S), Answer::Used);
    }

    fn wrong(s: &Secret, now: i64) -> String {
        let real: Vec<String> = (-1..=1).map(|i| code(s, now + i * STEP_S)).collect();
        (0..).map(|n| format!("{n:06}")).find(|c| !real.contains(c)).unwrap()
    }

    #[test]
    fn ten_wrong_in_a_row_switch_it_off() {
        let s = rfc();
        let mut st = State::default();
        let bad = wrong(&s, NOW);
        for _ in 0..9 {
            assert_eq!(st.check(&s, &bad, NOW), Answer::Wrong);
        }
        assert_eq!(st.check(&s, &code(&s, NOW), NOW), Answer::Right { wrong_before: 9 });
        assert_eq!(st.wrong, 0);
        for i in 0..9 {
            assert_eq!(st.check(&s, &bad, NOW), Answer::Wrong, "{i}");
            // Neither a used code nor a typing error starts the count anew.
            assert_eq!(st.check(&s, &code(&s, NOW), NOW), Answer::Used);
            assert_eq!(st.check(&s, "12345", NOW), Answer::Malformed);
        }
        assert_eq!(st.check(&s, &bad, NOW), Answer::SwitchedOff);
        assert!(st.is_off());
        let later = NOW + 86_400;
        assert_eq!(st.check(&s, &code(&s, later), later), Answer::Off);
        assert_eq!(st.check(&s, &bad, later), Answer::Off);
        let stored: State = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(stored, st);
        assert!(stored.is_off() && State { wrong: 255, ..st }.is_off());
    }

    #[test]
    fn what_is_read_as_a_code() {
        assert_eq!(number("012345"), Some(12345));
        assert_eq!(number("123 456"), Some(123456));
        assert_eq!(number(" 123456 "), Some(123456));
        for t in ["", "12345", "1234567", "+12345", "-12345", "12345a", "123\t456", "123\u{a0}456", "١٢٣٤٥٦", "1 2 3 4 5 6       ", "0000000000000123456"] {
            assert_eq!(number(t), None, "{t:?}");
        }
        assert_eq!(number(&"1".repeat(1 << 20)), None);
    }

    /// RFC 4648, section 10, has "foobar"; five bytes of it need no padding.
    #[test]
    fn the_address_for_the_phone() {
        let s = Secret::from_bytes(b"foobafoobafoobafooba");
        assert_eq!(*s.base32(), "MZXW6YTB".repeat(4));
        assert_eq!(
            *s.otpauth("koval.example:8443", "Zoë & co"),
            format!("otpauth://totp/koval.example-8443:Zo%C3%AB%20%26%20co?secret={}&issuer=koval.example-8443&algorithm=SHA1&digits=6&period=30", "MZXW6YTB".repeat(4))
        );
        assert_ne!(Secret::generate().unwrap().bytes(), Secret::generate().unwrap().bytes());
    }

    /// The way of storing that the head of this file asks for: two connections
    /// send the same code at the same moment, one gets through.
    #[test]
    fn two_at_once_one_gets_through() {
        let dir = std::env::temp_dir().join(format!("koval-phone-code-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let open = || {
            let c = rusqlite::Connection::open(dir.join("t.db")).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(20)).unwrap();
            c
        };
        let c = open();
        c.execute_batch("CREATE TABLE f (state TEXT NOT NULL); INSERT INTO f VALUES ('{\"last_step\":null,\"wrong\":0}');").unwrap();
        let start = std::sync::Barrier::new(4);
        let ask = |typed: &str| {
            let mut c = open();
            start.wait();
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            let state: String = tx.query_row("SELECT state FROM f", [], |r| r.get(0)).unwrap();
            let mut state: State = serde_json::from_str(&state).unwrap();
            let answer = state.check(&rfc(), typed, NOW);
            tx.execute("UPDATE f SET state = ?1", [serde_json::to_string(&state).unwrap()]).unwrap();
            tx.commit().unwrap();
            answer
        };
        let all = |typed: &str| -> Vec<Answer> {
            std::thread::scope(|s| {
                let t: Vec<_> = (0..4).map(|_| s.spawn(|| ask(typed))).collect();
                t.into_iter().map(|t| t.join().unwrap()).collect()
            })
        };
        let good = all(&code(&rfc(), NOW));
        assert_eq!(good.iter().filter(|a| **a == RIGHT).count(), 1, "{good:?}");
        // Wrong ones at once are all counted: the tenth of twelve switches off.
        let bad = wrong(&rfc(), NOW);
        let bad: Vec<Answer> = (0..3).flat_map(|_| all(&bad)).collect();
        let n = |a| bad.iter().filter(|b| **b == a).count();
        assert_eq!((n(Answer::Wrong), n(Answer::SwitchedOff), n(Answer::Off)), (9, 1, 2));
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
