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
        "t_server" => text!("more"),
        "t_asking" => text!("no role yet"),
        "t_access" => text!("access"),
        "t_allowed" => text!("allowed"),
        "t_others" => text!("others' builds"),
        "t_said" => text!("what plugins say"),
        "st_done" => text!("done"),
        "st_building" => text!("building"),
        "st_queued" => text!("queued"),
        "st_failed" => text!("failed"),
        "st_cancelled" => text!("cancelled"),
        "log_loading" => text!("Loading..."),
        "log_empty" => text!("No output yet."),
        "log_none" => text!("This build left no log."),
        "log_cut" => text!("... older lines: koval job log"),
        "log_cut_others" => text!("... older lines: koval job log ID --all"),
        "log_unread" => text!("The log is not read. Press \"Read log\" if you need it: KOVAL writes that down, and the owner sees that an administrator has looked. Whoever reads more than 50 logs, programs or results of others within an hour is reported to the administrators."),
        "log_stopped" => text!("The live log has stopped here, and the build may still go on. Press \"Read log\" to go on; that is a new reading."),
        "events" => text!("Events"),
        "cancel" => text!("Cancel build"),
        "cancel_yes" => text!("Yes, cancel it"),
        "keep" => text!("Keep building"),
        "install_there" => text!("Install elsewhere"),
        "read_log" => text!("Read log"),
        "entries" => text!("More entries"),
        "said" => text!("Ask plugins"),
        "h_whose" => text!("WHOSE"),
        "access" => text!("Who asks"),
        "invitations" => text!("Invitations"),
        "invite" => text!("Invite somebody"),
        "make" => text!("Make the password"),
        "close" => text!("Put it away"),
        "withdraw" => text!("Withdraw it"),
        "send" => text!("Send it"),
        "again" => text!("Look again"),
        "f_invite" => text!("Password"),
        "f_label" => text!("For whom"),
        "h_until" => text!("UNTIL"),
        "h_for" => text!("FOR WHOM"),
        "h_their" => text!("THEIR NUMBER"),
        "h_advisory" => text!("ADVISORY"),
        "h_part" => text!("PART"),
        "guard" => text!("< Guard"),
        "end" => text!("End it"),
        "everybody" => text!("Everybody's"),
        "own" => text!("Only mine"),
        "parts" => text!("All its parts"),
        "t_acts" => text!("approvals"),
        "t_plugins" => text!("plugins"),
        "t_computers" => text!("your computers"),
        "t_report" => text!("report of a build"),
        "report" => text!("Report"),
        "build" => text!("< Build"),
        "t_notices" => text!("notices"),
        "t_root" => text!("what root did"),
        "refresh" => text!("Refresh"),
        "install" => text!("Install codes"),
        "accounts" => text!("Accounts"),
        "server" => text!("More"),
        "ask_block" => text!("Ask for the block"),
        "logout" => text!("Log out"),
        "none_yet" => text!("No builds yet. Start one with: koval build"),
        "builds" => text!("< Builds"),
        "to_server" => text!("< More"),
        "to_notices" => text!("< Notices"),
        "ways" => text!("How I am told"),
        "to_acts" => text!("< Approvals"),
        "prev" => text!("Page back"),
        "next" => text!("Read on"),
        "before" => text!("Earlier"),
        "after" => text!("Later"),
        "history" => text!("Show all of it"),
        "seen" => text!("I have read it"),
        "f_word" => text!("Word"),
        "f_code" => text!("Phone code"),
        "open" => text!("Open the part"),
        "read" => text!("Read it here"),
        "refuse" => text!("Refuse"),
        "not_mine" => text!("Not mine"),
        "approve" => text!("Approve"),
        "h_how" => text!("HOW"),
        "h_reason" => text!("WHAT HAPPENED"),
        "h_name" => text!("NAME"),
        "h_used" => text!("LAST USED"),
        "f_once" => text!("One-time code"),
        "computers" => text!("< Computers"),
        "computers_here" => text!("Computers"),
        "phone" => text!("Set up a phone code"),
        "phone_code" => text!("Go on"),
        "confirm" => text!("It shows this code"),
        "lock" => text!("Close the part"),
        "remove" => text!("Take it away"),
        "h_plugin" => text!("PLUGIN"),
        "h_kind" => text!("KIND"),
        "h_publisher" => text!("PUBLISHER"),
        "h_calls" => text!("CALLS ITSELF"),
        "h_keys" => text!("KEYS"),
        "f_file" => text!("File"),
        "f_reason" => text!("Reason"),
        "f_grants" => text!("Roles"),
        "f_langs" => text!("Languages"),
        "f_scan" => text!("Scanner"),
        "plugins" => text!("< Plugins"),
        "back" => text!("< Back"),
        "publishers" => text!("Publishers"),
        "policy" => text!("Policy"),
        "import" => text!("Import..."),
        "import_yes" => text!("Import"),
        "do" => text!("What can be done"),
        "every" => text!("Unread files: switch"),
        "revoke" => text!("Ask to revoke"),
        "ask" => text!("Ask for it"),
        "yes" => text!("Yes, do it"),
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

/// The same page for a screen of 40 columns: OxiTerm takes `panel_mobile.thtml`
/// in a browser narrower than 800 pixels, and scrolls it. Boxes lose their
/// height, buttons and fields stand under each other, and a text comes in the
/// form that breaks at every blank.
pub fn phone() -> String {
    let page = panel();
    // The style and the top line are the same.
    let Some((top, rest)) = page.split_once("<!-- ==== not logged in") else { return page };
    let mut rest = rest
        .replace("flex-direction: row; height: 3;", "flex-direction: column;")
        .replace("flex-direction: row; height: 1;", "flex-direction: column;")
        .replace("flex-direction: row;", "flex-direction: column;")
        .replace("rows=\"att\"", "rows=\"att_s\"")
        .replace("height: 20; ", "")
        .replace("flex: 1; overflow-y: auto;", "")
        .replace("style=\"flex: 1; flex-direction: column;", "style=\"height: 14; flex-direction: column;")
        .replace("bind-state=\"x_text\"", "bind-state=\"x_soft\" style=\"wrap: word; margin-top: 1;\" data=\"\"")
        .replace(" data=\"\" style=\"margin-top: 1;\"", "");
    for wide in ["78", "74", "62", "40"] {
        rest = rest.replace(&format!("width: {wide};"), "width: 38;");
    }
    // The table gives each column what it needs, and narrows the widest.
    while let Some(at) = rest.find("<th width=\"") {
        let end = rest[at + 11..].find('"').map_or(at + 3, |n| at + 11 + n + 1);
        rest.replace_range(at + 3..end, "");
    }
    format!("{}<!-- ==== not logged in{rest}", top.replace("width: 80; height: 24;", "width: 40;"))
}

pub fn write_to(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("panel_mobile.thtml"), phone())?;
    std::fs::write(dir.join("panel.thtml"), panel())
}

#[test]
fn the_page_for_a_phone_has_no_wide_thing() {
    let page = phone();
    for wide in ["width: 80", "width: 78", "width: 74", "width: 62", "height: 20;", "flex-direction: row; height: 3", "flex-direction: column; height: 1;", "bind-state=\"x_text\"", "<th width"] {
        assert!(!page.contains(wide), "{wide}");
    }
    assert!(page.contains("bind-state=\"x_soft\" style=\"wrap: word;"));
    // Everything that can be pressed is on both.
    let presses = |p: &str| p.matches("event-htmx=").count();
    assert_eq!(presses(&page), presses(&panel()));
}
