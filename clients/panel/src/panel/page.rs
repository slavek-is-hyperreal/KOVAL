//! What the screens for approvals, root's acts, plugins, computers and reports
//! have in common: one sheet with a head, a text in pages, a table, fields and
//! buttons. `x_can` names the buttons that may be pressed now; the panel asks
//! again, whatever the page shows.

use super::account::Screen;
use super::{Inner, Panel, Res, Session};
use crate::api::Refusal;
use crate::view::{clean, patch, Patch};
use koval_client::lang::plain::{invisible, is_seen_whole};
use koval_client::lang::Lang;
use koval_client::{text, ErrorCode, KovalError};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// Columns and lines of a text on the page.
pub const WIDTH: usize = 76;
pub const LINES: usize = 13;

/// The longest word on the page for a phone, which breaks its lines itself.
const NARROW: usize = 36;
/// Stands in a page where a line was broken at a blank: the page for a phone
/// breaks elsewhere. It never leaves this file.
const SOFT: char = '\u{1}';

/// One look at a screen. Every field is sent, so nothing of the look before
/// stays. `x_view`, which makes the sheet be there at all, is sent only when a
/// screen is opened: a late look must not lie down on another screen.
#[derive(Default)]
pub struct Sheet {
    /// Which table stands there: `menu`, `acts`, `plugins`, `publishers`, `computers`, `choices`, `ways`, `requests`, `invitations`, `allowed`, `others`, or none.
    pub table: &'static str,
    pub rows: Vec<Value>,
    pub head: String,
    /// Something is wrong or dangerous: in red, and the words say it too.
    pub bad: String,
    pub text: String,
    /// A command to type.
    pub big: String,
    pub note: String,
    /// The fields and buttons that are there.
    pub can: Vec<&'static str>,
    /// What the buttons are about: the number of an act with its word, a digest.
    pub at: String,
}

impl Sheet {
    pub fn patch(self) -> Patch {
        patch! {
            "x_table" => self.table, "x_rows" => self.rows, "x_head" => self.head, "x_bad" => self.bad, "x_text" => fold(&self.text.replace(SOFT, "\n"), WIDTH).join("\n"),
            "x_soft" => cut(&self.text.replace(SOFT, ""), NARROW),
            "x_big" => self.big, "x_note" => self.note, "x_can" => self.can, "x_at" => self.at, "error" => "",
        }
    }
}

/// What a person types on these screens.
pub fn fields() -> Patch {
    patch! { "x_word" => "", "x_code" => "", "x_once" => "", "x_file" => "", "x_reason" => "", "x_grants" => "", "x_langs" => "", "x_scan" => "", "x_invite" => "", "x_label" => "" }
}

/// Nothing of these screens.
pub fn empty() -> Patch {
    let mut p = Sheet::default().patch();
    p.extend(fields());
    p.insert("x_view".into(), "".into());
    p.remove("error");
    p
}

/// Columns that a character takes in a terminal.
fn wide(c: char) -> usize {
    match c {
        '\u{2068}' | '\u{2069}' | '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5bd}' | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' => 0,
        '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}' | '\u{1f000}'..='\u{1faff}' | '\u{20000}'..='\u{3fffd}' => 2,
        _ => 1,
    }
}

/// The lines of a text as they stand on the page. OxiTerm breaks lines only at
/// blanks, so a digest would run out of the picture; here a word that is longer
/// than a line is cut into pieces. Put together again the lines of each
/// paragraph are the paragraph, letter for letter.
pub fn fold(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let (mut now, mut used, mut blank) = (String::new(), 0, None);
        for c in line.chars() {
            if used + wide(c) > width {
                // The blank stays at the end of the line that it ends.
                let rest = blank.map_or_else(String::new, |at: usize| now.split_off(at));
                out.push(std::mem::replace(&mut now, rest));
                used = now.chars().map(wide).sum();
                blank = None;
            }
            now.push(c);
            used += wide(c);
            if c == ' ' && now.trim_start().contains(' ') {
                blank = Some(now.len());
            }
        }
        out.push(now);
    }
    out
}

/// Lines that a text has under this head and this warning: a sheet has 20, and
/// each line that the two take beyond the first three is one less for the text.
pub fn room(head: &str, bad: &str) -> usize {
    let above = fold(head, WIDTH).len() + if bad.is_empty() { 0 } else { fold(bad, WIDTH).len() };
    (LINES + 3).saturating_sub(above).clamp(4, LINES)
}

/// Words longer than `width` in pieces. OxiTerm does the rest at blanks.
fn cut(text: &str, width: usize) -> String {
    let line = |line: &str| line.split_inclusive(' ').map(|word| if word.trim_end().chars().map(wide).sum::<usize>() > width { fold(word, width).join("\n") } else { word.to_string() }).collect::<String>();
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// A text that is read page by page.
#[derive(Default, Clone)]
pub struct Pages {
    pages: Vec<String>,
    at: usize,
    /// The furthest page that was on the screen.
    seen: usize,
    /// On which page each part of the text ends.
    ends: Vec<usize>,
}

/// A text of KOVAL that a person is to read before they decide, as it is drawn:
/// whole, or `None`. The marks that keep a word of a stranger in its place are
/// taken out for the page, and what is left has to be seen whole without them.
pub fn whole(text: &str) -> Option<String> {
    let drawn: String = text.chars().filter(|c| !invisible(*c) || *c == '\n').collect();
    (!text.trim().is_empty() && is_seen_whole(text) && is_seen_whole(&drawn)).then_some(drawn)
}

impl Pages {
    pub fn new(text: &str, lines: usize) -> Pages {
        Pages::of(&[text.to_string()], lines)
    }

    /// Several texts under each other, a blank line between them; of each it is
    /// known whether it stood there to its end.
    pub fn of(texts: &[String], lines: usize) -> Pages {
        let (mut all, mut ends) = (Vec::<(String, char)>::new(), Vec::new());
        for text in texts {
            if !all.is_empty() {
                all.push((" ".into(), '\n'));
            }
            // The marks that hold a word of a stranger in its place are not drawn.
            let text: String = text.chars().filter(|c| !invisible(*c) || *c == '\n').collect();
            for paragraph in text.split('\n') {
                let folded = fold(paragraph, WIDTH);
                let last = folded.len() - 1;
                all.extend(folded.into_iter().enumerate().map(|(n, l)| {
                    let end = if n < last && l.ends_with(' ') { SOFT } else { '\n' };
                    (if l.is_empty() { " ".into() } else { l }, end)
                }));
            }
            ends.push((all.len() - 1) / lines);
        }
        let page = |p: &[(String, char)]| p.iter().flat_map(|(l, end)| l.chars().chain([*end])).collect::<String>().trim_end_matches(['\n', SOFT]).to_string();
        let pages = all.chunks(lines).map(page).collect();
        Pages { pages, at: 0, seen: 0, ends }
    }

    pub fn text(&self) -> String {
        self.pages.get(self.at).cloned().unwrap_or_default()
    }

    pub fn turn(&mut self, on: bool) {
        self.at = if on { (self.at + 1).min(self.pages.len().saturating_sub(1)) } else { self.at.saturating_sub(1) };
        self.seen = self.seen.max(self.at);
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Every page was on the screen.
    pub fn read(&self) -> bool {
        self.seen + 1 >= self.pages.len()
    }

    /// The furthest page that was on the screen.
    pub fn seen(&self) -> usize {
        self.seen
    }

    /// The parts of [`Self::of`] that stood on the screen to their end.
    pub fn ended(&self) -> Vec<usize> {
        self.ends.iter().enumerate().filter(|(_, page)| **page <= self.seen).map(|(n, _)| n).collect()
    }

    pub fn buttons(&self, can: &mut Vec<&'static str>) {
        if self.at > 0 {
            can.push("prev");
        }
        if self.at + 1 < self.pages.len() {
            can.push("next");
        }
    }

    /// "Page 2 of 5", when there is more than one.
    pub fn note(&self, l: In) -> String {
        match self.pages.len() {
            0 | 1 => String::new(),
            all => l.say(text!("Page {page} of {all}.", page = self.at + 1, all)),
        }
    }
}

/// Says texts in one language.
#[derive(Clone, Copy)]
pub struct In(pub Lang);

impl In {
    pub fn say(self, t: koval_client::lang::Text) -> String {
        t.show(self.0)
    }

    pub fn polish(self) -> bool {
        self.0 != Lang::ENGLISH
    }

    pub fn of(self, both: &koval_client::client::Both) -> &str {
        if self.polish() { &both.pl } else { &both.en }
    }

    /// Why KOVAL refused, where the reason has nothing to do with what was asked:
    /// the signature of the request, or too many tries. Else as [`Self::trouble`].
    pub fn why(self, no: &Refusal) -> String {
        self.say(match no.reason.as_str() {
            // Of the signature, before anybody looked at the rest; a code in the request is still good.
            "wait" if no.body["wait"].is_u64() => text!("KOVAL has just started, and takes this in {seconds} seconds. Nothing was done and no code was used; press again then.", seconds = no.body["wait"].as_u64().unwrap_or(60)),
            "clock" => text!("The clock of this panel and that of KOVAL differ too much. Tell the administrator of the server."),
            "proof" => text!("KOVAL does not take the signature of this panel; perhaps its address was changed. Nothing was done. Sign out and in again."),
            "crowded" => text!("Too many tries in your name within a minute. Were they not yours? Then somebody else is signed in as you."),
            "unavailable" => text!("This server takes no phone codes now; its administrator finds the reason in its log."),
            _ => return self.trouble(&no.e),
        })
    }

    /// An error of a call, for a person.
    pub fn trouble(self, e: &KovalError) -> String {
        let code = e.code.code();
        self.say(match e.code {
            ErrorCode::Network | ErrorCode::Timeout => text!("KOVAL does not answer ({code}). Nothing is known about what it did; try again.", code),
            ErrorCode::BadResponse => text!("KOVAL gave an answer that this panel does not understand ({code}).", code),
            ErrorCode::RateLimited => text!("Too many requests ({code}). Wait a minute and try again.", code),
            ErrorCode::Forbidden => text!("Your login may not do this ({code}).", code),
            ErrorCode::LogDown => text!("Nothing was done: KOVAL cannot write its event log ({code}). Tell the administrator of the server.", code),
            _ => text!("KOVAL says: {message} ({code})", message = clean(&e.message, 300), code),
        })
    }
}

pub(super) fn lang(i: &Inner) -> In {
    In(i.account.lang())
}

/// `12-31 16:42 UTC` of a server's time.
pub fn moment(t: &str) -> String {
    let t = clean(&t.replace('T', " "), 40);
    t.get(5..16).map(|s| format!("{s} UTC")).unwrap_or(t)
}

pub fn is_action(a: &str) -> bool {
    matches!(a, "lang" | "server" | "others" | "access" | "allowed" | "acts" | "root" | "notices" | "plugins" | "computers" | "report") || a.starts_with("x_") || a.starts_with("ot_") || a.starts_with("att:")
}

/// Changes something in KOVAL: one at a time.
pub fn changes(a: &str) -> bool {
    matches!(a, "ot_yes" | "x_seen" | "x_yes" | "x_send" | "x_again" | "x_make" | "x_ask" | "x_read" | "x_open" | "x_approve" | "x_refuse" | "x_not_mine" | "x_revoke" | "x_phone_code" | "x_confirm" | "x_remove") || a.starts_with("x_set:")
}

impl Panel {
    /// The screen as the state has it now, in the reader's language.
    pub(super) fn draw(&self, s: &Session) -> Patch {
        let mut i = s.inner.lock().unwrap();
        i.approve.expire();
        if i.account.screen == Screen::Acts {
            i.acts.look();
        }
        match i.account.screen {
            Screen::Server => super::server::sheet(&i).patch(),
            Screen::Acts => super::acts::sheet(&i).patch(),
            Screen::Root => super::root::sheet(&i).patch(),
            Screen::Notices => super::notices::sheet(&i).patch(),
            Screen::Computers => super::computers::sheet(&i).patch(),
            Screen::Report => super::report::sheet(&i).patch(),
            Screen::Plugins => super::plugins::sheet(&i).patch(),
            Screen::Asking => super::asking::sheet(&i).patch(),
            Screen::Access => super::access::sheet(&i).patch(),
            Screen::Allowed => super::allowed::sheet(&i).patch(),
            Screen::Others => super::others::sheet(&i).patch(),
            Screen::Said => super::said::sheet(&i).patch(),
            _ => Patch::new(),
        }
    }

    /// Goes to one of these screens. False: the session is gone.
    pub(super) async fn open(self: &Arc<Self>, s: &Arc<Session>, screen: Screen, name: &str) -> bool {
        let first = {
            // Before the first look, so that a sheet of another screen is never drawn.
            s.inner.lock().unwrap().account.screen = screen;
            let mut p = self.draw(s);
            p.extend(patch! { "screen" => name, "x_view" => "on", "cancel" => "" });
            p
        };
        self.enter_screen(s, screen, first).await
    }

    pub(super) async fn more(self: &Arc<Self>, s: &Arc<Session>, action: &str, state: &HashMap<String, String>) -> Res<Patch> {
        let screen = s.inner.lock().unwrap().account.screen;
        match action {
            "server" => {
                self.open(s, Screen::Server, "server").await;
                Ok(Patch::new())
            }
            "others" => Ok(self.open_others(s).await),
            a if a.starts_with("ot_") => Ok(self.of_others(s, a).await),
            "access" => Ok(self.open_access(s).await),
            "allowed" => Ok(self.open_allowed(s, false, None).await),
            "acts" => Ok(self.open_acts(s).await),
            "root" => Ok(self.open_root(s, false).await),
            "notices" => Ok(self.open_notices(s).await),
            "computers" => Ok(self.open_computers(s, None).await),
            "report" => Ok(self.open_report(s).await),
            "plugins" => Ok(self.open_plugins(s, None).await),
            a if a.starts_with("att:") => match a.strip_prefix("att:").unwrap_or("") {
                "root" => Ok(self.open_root(s, false).await),
                "notices" => Ok(self.open_notices(s).await),
                "access" => Ok(self.open_access(s).await),
                "acts" => Ok(self.open_acts(s).await),
                "import" => Ok(self.open_plugins(s, None).await),
                id => Ok(self.open_wish(s, id).await),
            },
            _ => match screen {
                Screen::Server => Ok(self.server(s, action).await),
                Screen::Access => Ok(self.access(s, action, state).await),
                Screen::Others => Ok(self.others(s, action).await),
                Screen::Said => Ok(self.said(s, action).await),
                Screen::Allowed => Ok(self.allowed(s, action, state).await),
                Screen::Acts => Ok(self.acts(s, action, state).await),
                Screen::Root => Ok(self.root(s, action, state).await),
                Screen::Notices => Ok(self.notices(s, action, state).await),
                Screen::Computers => Ok(self.computers(s, action, state).await),
                Screen::Report => Ok(self.report(s, action).await),
                Screen::Plugins => Ok(self.plugins(s, action, state).await),
                // A press on a picture that is not there any more.
                _ => Ok(Patch::new()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folded_text_is_the_text() {
        let digest = format!("sha384:{}", "0123456789abcdef".repeat(6));
        for text in [
            "one two three".to_string(),
            format!("Digest: {digest}\n\nMay: read  the   sources, \u{2068}zażółć gęślą\u{2069} jaźń."),
            "    indented and long enough to be cut somewhere in the middle of it, or later than that, who knows".into(),
            "漢字".repeat(60),
            " ".repeat(200),
        ] {
            for width in [10, 38, WIDTH] {
                let mut lines = fold(&text, width).into_iter();
                for paragraph in text.split('\n') {
                    let mut again = lines.next().unwrap();
                    while again.len() < paragraph.len() {
                        let more = lines.next().unwrap();
                        assert!(!more.is_empty());
                        again += &more;
                    }
                    assert_eq!(again, paragraph);
                }
                assert!(lines.next().is_none());
                assert!(fold(&text, width).iter().all(|l| l.chars().map(wide).sum::<usize>() <= width), "{width}: {text}");
            }
        }
    }

    /// On a phone nothing runs out of the picture: OxiTerm breaks only at blanks.
    #[test]
    fn the_text_for_a_phone_is_whole_and_has_no_long_word() {
        let digest = format!("sha384:{}", "0123456789abcdef".repeat(6));
        let text = format!("Let the plugin doctor in? It reads the finished programs, and what it says decides whether a build fails.\n\nDigest: {digest} end");
        let p = Sheet { text: Pages::new(&text, 20).text(), ..Sheet::default() }.patch();
        let (hard, soft) = (p["x_text"].as_str().unwrap(), p["x_soft"].as_str().unwrap());
        assert!(!hard.contains(SOFT) && !soft.contains(SOFT));
        assert!(soft.starts_with("Let the plugin doctor in? It reads the finished programs, and what it says decides whether a build fails."), "{soft}");
        assert!(soft.split([' ', '\n']).all(|w| w.chars().count() <= NARROW));
        let bare = |s: &str| s.replace([' ', '\n'], "");
        assert!(bare(hard) == bare(&text) && bare(soft) == bare(&text));
    }

    #[test]
    fn of_several_texts_each_has_its_own_end() {
        let text = |lines: usize| vec!["line"; lines].join("\n");
        // Lines 0 to 3, 5 to 13, 15.
        let mut p = Pages::of(&[text(4), text(9), text(1)], 5);
        assert_eq!(p.ended(), [0]);
        p.turn(true);
        assert_eq!(p.ended(), [0], "the second goes on");
        p.turn(true);
        assert_eq!(p.ended(), [0, 1]);
        p.turn(true);
        p.turn(false);
        assert!(p.ended() == [0, 1, 2] && p.read());
        assert!(Pages::of(&[], 5).ended().is_empty() && Pages::of(&[], 5).is_empty());
    }

    #[test]
    fn a_text_is_read_when_its_last_page_was_there() {
        let mut p = Pages::new(&"line\n".repeat(30), 10);
        let mut can = vec![];
        p.buttons(&mut can);
        assert!(!p.read() && can == ["next"]);
        p.turn(true);
        p.turn(false);
        assert!(!p.read());
        for _ in 0..9 {
            p.turn(true);
        }
        let mut can = vec![];
        p.buttons(&mut can);
        assert!(p.read() && can == ["prev"] && !p.text().is_empty());
        p.turn(false);
        assert!(p.read(), "it was read");
        assert!(Pages::new("short", 10).read());
    }
}
