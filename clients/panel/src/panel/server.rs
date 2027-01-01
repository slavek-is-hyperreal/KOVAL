//! The way to what concerns the server and not one's own builds.

use super::page::{lang, Sheet};
use super::{Inner, Panel, Session};
use crate::view::Patch;
use koval_client::text;
use serde_json::json;
use std::sync::Arc;

pub(super) fn sheet(i: &Inner) -> Sheet {
    let l = lang(i);
    let mut rows = Vec::new();
    let mut row = |id: &str, name, what| rows.push(json!({"id": id, "cells": [l.say(name), {"t": l.say(what), "c": "c-dim"}]}));
    row("computers", text!("Computers"), text!("what proves that it is you; how to add one"));
    if i.account.admin {
        row("tokens", text!("Accounts"), text!("who has signed in; take access away, give it back"));
    }
    if i.account.admin {
        row("plugins", text!("Plugins"), text!("what builds and reads results; import, let in, policy"));
    }
    if i.access.may {
        row("access", text!("Access"), text!("who asks for a role here; invitation passwords"));
    }
    if i.others.may {
        row("others", text!("Others' builds"), text!("what others build here; each reading of a log is written down"));
    }
    row("acts", text!("Approvals"), text!("dangerous acts that wait for your yes or no"));
    if i.notices.may {
        row("notices", text!("Notices"), text!("what you have not looked at yet, and how you are told"));
    }
    row("mylog", text!("My events"), text!("what you did, and what happened to what is yours"));
    if i.account.audits() {
        row("evlog", text!("Event log"), text!("who did what, and what was refused"));
        row("root", text!("Root's acts"), text!("what root did on the server past the administrators"));
    }
    Sheet { table: "menu", rows, can: vec!["home"], ..Sheet::default() }
}

impl Panel {
    /// A row of the menu.
    pub(super) async fn server(self: &Arc<Self>, s: &Arc<Session>, action: &str) -> Patch {
        match action {
            "x_pick:others" => self.open_others(s).await,
            "x_pick:access" => self.open_access(s).await,
            "x_pick:mylog" => self.account(s, "mylog", &Default::default()).await.unwrap_or_default(),
            "x_pick:acts" => self.open_acts(s).await,
            "x_pick:plugins" => self.open_plugins(s, None).await,
            "x_pick:computers" => self.open_computers(s, None).await,
            "x_pick:notices" => self.open_notices(s).await,
            "x_pick:root" => self.open_root(s, false).await,
            "x_pick:tokens" => self.account(s, "tokens", &Default::default()).await.unwrap_or_default(),
            "x_pick:evlog" => self.account(s, "evlog", &Default::default()).await.unwrap_or_default(),
            _ => Patch::new(),
        }
    }
}
