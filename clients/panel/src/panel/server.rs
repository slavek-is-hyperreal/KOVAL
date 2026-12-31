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
    if i.account.admin {
        row("tokens", text!("Accounts"), text!("who has signed in; take access away, give it back"));
    }
    row("acts", text!("Approvals"), text!("dangerous acts that you asked for and nobody has approved yet"));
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
            "x_pick:acts" => self.open_acts(s).await,
            "x_pick:root" => self.open_root(s, false).await,
            "x_pick:tokens" => self.account(s, "tokens", &Default::default()).await.unwrap_or_default(),
            "x_pick:evlog" => self.account(s, "evlog", &Default::default()).await.unwrap_or_default(),
            _ => Patch::new(),
        }
    }
}
