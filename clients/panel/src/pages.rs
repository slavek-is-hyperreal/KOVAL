//! The THTML page, written next to OxiTerm's other pages. It is put together
//! here: `@name@` in a text of the page stands for a label of [`label`], which
//! becomes one node for each language. So a label is translated in the .po file
//! like every other text, and costs no field of the state.

use koval_client::lang::{Lang, Text};
use koval_client::text;
use std::path::Path;

const PANEL: &str = include_str!("../pages/panel.thtml");
const MORE: &str = include_str!("../pages/more.thtml");
/// Where [`MORE`] stands in [`PANEL`].
const PLACE: &str = "  <!-- more -->\n";

fn label(name: &str) -> Option<Text> {
    Some(match name {
        "t_server" => text!("server"),
        "t_acts" => text!("approvals"),
        "t_root" => text!("what root did"),
        "refresh" => text!("Refresh"),
        "install" => text!("Install codes"),
        "accounts" => text!("Accounts"),
        "server" => text!("Server"),
        "ask_block" => text!("Ask for the block"),
        "logout" => text!("Log out"),
        "none_yet" => text!("No builds yet. Start one with: koval build"),
        "builds" => text!("< Builds"),
        "to_server" => text!("< Server"),
        "to_acts" => text!("< Approvals"),
        "prev" => text!("Page back"),
        "next" => text!("Read on"),
        "before" => text!("Earlier"),
        "after" => text!("Later"),
        "history" => text!("Show all of it"),
        "seen" => text!("I have read it"),
        "h_state" => text!("STATE"),
        "h_status" => text!("STATUS"),
        "h_project" => text!("PROJECT"),
        "h_version" => text!("VERSION"),
        "h_when" => text!("WHEN"),
        "h_number" => text!("NUMBER"),
        "h_act" => text!("WHAT IT DOES"),
        "h_about" => text!("ABOUT"),
        _ => return None,
    })
}

/// Words of the .po files and of this program stand between tags.
fn plain(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Every `@name@`: in a `<text>` the node is there twice, in a `<th>` it holds two.
fn labelled(page: &str) -> String {
    let polish = Lang::find("pl").unwrap_or(Lang::ENGLISH);
    let mut out = String::with_capacity(page.len() * 2);
    let mut rest = page;
    while let Some(at) = rest.find('@') {
        let after = &rest[at + 1..];
        let Some((name, tail)) = after.split_once('@') else { break };
        let Some(text) = label(name) else { panic!("the page names no label of this program: {name}") };
        let open = rest[..at].rfind('<').unwrap_or(0);
        let (before, tag) = (&rest[..open], &rest[open..at]);
        out.push_str(before);
        let (en, pl) = (plain(&text.show(Lang::ENGLISH)), plain(&text.show(polish)));
        if tag.starts_with("<text") {
            assert!(!tag.contains("bind-show"), "the label {name} stands in a node with a condition of its own");
            let node = |show: &str, words: &str| format!("{} bind-show=\"{show}\">{words}</text>", tag.trim_end_matches('>'));
            out.push_str(&node("pl=false", &en));
            out.push_str(&node("pl", &pl));
            rest = tail.strip_prefix("</text>").unwrap_or(tail);
        } else {
            out.push_str(&format!("{tag}<text bind-show=\"pl=false\">{en}</text><text bind-show=\"pl\">{pl}</text>"));
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

pub fn panel() -> String {
    labelled(&PANEL.replace(PLACE, MORE))
}

pub fn write_to(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("panel.thtml"), panel())
}
