//! The "install on another computer" screen: a one-time code for one project and ref, the line to type
//! there, and one's own codes and passes. The code is in the answer to the click that made it, and leaves
//! the page on every way off that screen; the panel does not keep it.

use super::{plain_row, Busy, Screen, NONE};
use crate::panel::{Panel, Res, Session};
use crate::view::{self, clean, patch, Patch};
use koval_client::{ErrorCode, InstallCode};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Shown where a code is shown, in both languages.
const WARNING: &str = "Type this code only into an installer that you started yourself. Do not tell it to anybody, KOVAL never asks for it by phone or mail.";
const WARNING_PL: &str = "Wpisz ten kod tylko do instalatora, który sam uruchomiłeś. Nie podawaj go nikomu, KOVAL nigdy o niego nie prosi przez telefon ani pocztą.";
/// How often the time left is renewed.
const TICK: Duration = Duration::from_secs(5);

fn left(seconds: u64) -> String {
    format!("Valid once, for {}:{:02} more", seconds / 60, seconds % 60)
}

/// A loopback address works on the server's computer only, and the panel reaches KOVAL at one unless
/// the server is told its address.
fn server_line(server: &str) -> String {
    let host = server.split("://").nth(1).unwrap_or(server);
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let line = format!("The installer must name this server: {}", clean(server, 100));
    if matches!(name, "127.0.0.1" | "localhost") {
        format!("{line}. This address works on the server's own computer only: set KOVAL_PUBLIC_URL.")
    } else {
        line
    }
}

/// These fields of a session without a login, and on leaving the screen.
pub(super) fn empty() -> Patch {
    patch! { "codes" => NONE, "ic_view" => "", "ic_note" => "" }
}

impl Panel {
    pub(super) async fn pairing(self: &Arc<Self>, s: &Arc<Session>, action: &str, project: &str, git_ref: &str) -> Res<Patch> {
        let screen = s.inner.lock().unwrap().account.screen;
        match action {
            "install" => Ok(self.open_codes(s, "").await),
            "ic_here" => {
                let job = s.inner.lock().unwrap().open.clone().filter(|b| !b.others()).map(|b| b.job);
                let Some(job) = job else { return Ok(Patch::new()) };
                Ok(self.make_code(s, &job.project, &job.git_ref).await)
            }
            _ if screen != Screen::Install => Ok(Patch::new()),
            "ic_make" => Ok(self.make_code(s, project.trim(), git_ref.trim()).await),
            "ic_back" => Ok(self.open_codes(s, "").await),
            "ic_withdraw" => Ok(Self::make_sure_code(s)),
            "ic_withdraw_yes" => Ok(self.withdraw_code(s).await),
            a => Ok(match a.strip_prefix("ic_pick:") {
                Some(id) => Self::pick_code(s, id),
                None => Patch::new(),
            }),
        }
    }

    async fn open_codes(self: &Arc<Self>, s: &Arc<Session>, done: &str) -> Patch {
        let nav = s.nav();
        let first = patch! { "screen" => "install", "ic_view" => "list", "ic_note" => "Loading...", "codes" => NONE, "ic_info" => done };
        if !self.enter_screen(s, Screen::Install, first).await {
            return Patch::new();
        }
        let got = self.ask(s, |c| c.list_install_codes()).await;
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(list) => {
                let rows: Vec<_> = list
                    .iter()
                    .take(50)
                    .map(|g| {
                        let what = g.note.clone().or_else(|| g.used_from.as_ref().map(|a| format!("used from {a}"))).unwrap_or_default();
                        plain_row(g.id, &[clean(&g.state, 6), clean(&view::short_project(&g.project), 24), clean(view::short_ref(&g.git_ref), 10), (g.expires_in / 60).to_string(), clean(&what, 24)])
                    })
                    .collect();
                s.inner.lock().unwrap().account.grants = list;
                let note = if rows.is_empty() { "No codes or passes waiting." } else { "" };
                patch! { "codes" => rows, "ic_note" => note, "ic_info" => done }
            }
            Err(e) => {
                let mut p = self.failed(s, &e);
                p.entry("ic_note").or_insert_with(|| "The list could not be loaded. Press Refresh.".into());
                p
            }
        }
    }

    async fn make_code(self: &Arc<Self>, s: &Arc<Session>, project: &str, git_ref: &str) -> Patch {
        let nav = s.nav();
        let first = patch! { "screen" => "install", "ic_view" => "list", "ic_note" => "Making a code..." };
        if !self.enter_screen(s, Screen::Install, first).await {
            return Patch::new();
        }
        if project.is_empty() {
            return patch! { "error" => "Give the project's https address.", "ic_note" => "" };
        }
        let got = {
            let _busy = Busy::new(s);
            let (project, git_ref) = (project.to_string(), git_ref.to_string());
            self.ask(s, move |c| c.create_install_code(&project, Some(git_ref.as_str()).filter(|r| !r.is_empty()))).await
        };
        // left meanwhile: the code is never shown, and the next one replaces it
        if s.nav() != nav {
            return Patch::new();
        }
        match got {
            Ok(code) => {
                let p = Self::code_patch(&code);
                self.follow(s, self.clone().count_down(s.clone(), code.expires_in));
                p
            }
            Err(e) if e.code == ErrorCode::Forbidden => patch! { "error" => "Making a code needs the build role, and your own login.", "ic_note" => "" },
            Err(e) => {
                let mut p = self.failed(s, &e);
                p.insert("ic_note".into(), "".into());
                p
            }
        }
    }

    fn code_patch(c: &InstallCode) -> Patch {
        patch! {
            "ic_view" => "code", "ic_note" => "", "error" => "",
            "ic_what" => format!("{} ({})", clean(&c.project, 100), clean(&c.git_ref, 40)),
            "ic_code" => clean(&c.code, 12),
            "ic_left" => left(c.expires_in),
            "ic_command" => clean(&c.command, 400),
            "ic_server" => server_line(&c.server),
            "ic_warn" => WARNING, "ic_warn_pl" => WARNING_PL,
        }
    }

    /// Keeps the time left current, and takes an ended code off the page.
    async fn count_down(self: Arc<Self>, s: Arc<Session>, seconds: u64) {
        let until = Instant::now() + Duration::from_secs(seconds);
        loop {
            tokio::time::sleep(TICK).await;
            let now = Instant::now();
            let p = if now < until {
                patch! { "ic_left" => left((until - now).as_secs()) }
            } else {
                patch! { "ic_code" => "", "ic_command" => "", "ic_left" => "The code has ended. Make a new one." }
            };
            if !self.push(&s, &p).await || self.get(s.id).is_none() || now >= until {
                return;
            }
        }
    }

    fn pick_code(s: &Session, id: &str) -> Patch {
        let mut i = s.inner.lock().unwrap();
        let Some(g) = i.account.grants.iter().find(|g| g.id.to_string() == id) else { return Patch::new() };
        let (id, can) = (g.id, if g.state == "ended" { "" } else { "withdraw" });
        let text = format!(
            "{} {}: {} ({}). Made from {}. {}",
            clean(&g.state, 6),
            g.id,
            clean(&g.project, 100),
            clean(&g.git_ref, 40),
            clean(&g.made_from, 45),
            clean(g.note.as_deref().unwrap_or(""), 120)
        );
        i.account.picked = Some(id);
        i.account.sure = false;
        let mut p = view::cleared();
        p.extend(patch! { "ic_view" => "one", "ic_sel" => text, "ic_can" => can });
        p
    }

    fn make_sure_code(s: &Session) -> Patch {
        let mut i = s.inner.lock().unwrap();
        if i.account.picked.is_none() {
            return Patch::new();
        }
        i.account.sure = true;
        patch! { "ic_view" => "sure", "ic_can" => "" }
    }

    async fn withdraw_code(self: &Arc<Self>, s: &Arc<Session>) -> Patch {
        let Some(id) = Self::confirmed(s) else { return Patch::new() };
        let nav = s.nav();
        let got = {
            let _busy = Busy::new(s);
            self.ask(s, move |c| c.withdraw_install_code(id)).await
        };
        if s.nav() != nav {
            return match got {
                Ok(()) => Patch::new(),
                Err(e) => self.late(s, "The code was NOT withdrawn", &e),
            };
        }
        match got {
            Ok(()) => self.open_codes(s, "Withdrawn.").await,
            Err(e) => {
                let mut p = view::cleared();
                p.extend(self.failed(s, &e));
                p.entry("ic_view").or_insert_with(|| "list".into());
                p
            }
        }
    }
}
