//! `koval phone`: the six digits of a phone as a person's second factor, for
//! the panel (`docs/second-factor.md`).

use crate::render::Output;
use crate::tty::{self, Terminal};
use clap::{Args, Subcommand};
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text::one_line;
use koval_client::{text, tr, ApiClient};

#[derive(Args, Debug)]
pub struct PhoneArgs {
    #[command(subcommand)]
    pub command: PhoneCommand,
}

#[derive(Subcommand, Debug)]
pub enum PhoneCommand {
    /// Set up the six digits of your phone, for approving in the panel. Needs a one-time code from the server's administrator, and a terminal
    Add,
    /// Remove your phone code. Needs the open administrator's part (koval unlock)
    Remove,
}

/// Tries at the first code of the phone.
const TRIES: u32 = 3;

pub fn run(api: &ApiClient, agent: bool, command: PhoneCommand) -> Result<Output, KovalError> {
    match command {
        PhoneCommand::Add => add(api, &mut Terminal::open(agent)?).map_err(tty::pass_on_interrupt),
        PhoneCommand::Remove => {
            let phone = api.factors()?.factors.into_iter().find(|f| f.kind == "phone");
            let Some(phone) = phone else { return Err(KovalError::new(ErrorCode::NotFound, text!("you have no phone code at this server"))) };
            api.remove_factor(phone.id)?;
            Ok(Output::PhoneRemoved { id: phone.id })
        }
    }
}

fn add(api: &ApiClient, person: &mut Terminal) -> Result<Output, KovalError> {
    tty::keep_memory_private()?;
    if api.factors()?.phone_codes == Some(false) {
        return Err(KovalError::new(ErrorCode::Forbidden, text!("this server takes no phone codes now"))
            .with_hint(text!("Its administrator has to set KOVAL_PHONE_KEY_FILE (docs/install.md); the server's messages say more.")));
    }
    person.say(&tr!("You need a program for one-time codes on your phone (TOTP), such as the one you use for other sign-ins."));
    let code = person.ask(&tr!("One-time code from the server's administrator:"), false)?;
    let made = api.begin_phone(&code)?;
    person.say("");
    person.say(&tr!("Put this into your phone. It is shown only now; do not photograph it and do not send it to anybody."));
    person.say("");
    person.say(&format!("    {}", in_fours(&one_line(&made.secret))));
    person.say("");
    person.say(&tr!("Kind: by time, 6 digits, 30 seconds, SHA-1. As an address:"));
    person.say(&one_line(&made.otpauth));
    person.say("");
    for left in (0..TRIES).rev() {
        let typed = person.ask(&tr!("The six digits that the phone shows now:"), false)?;
        match api.confirm_phone(&made.setup, &typed)? {
            Some(id) => return Ok(Output::PhoneAdded { id }),
            None if left > 0 => person.say(&tr!("That is not it. Wait for the next digits. If it happens again, set the clock of the phone.")),
            None => {}
        }
    }
    Err(KovalError::new(ErrorCode::Forbidden, text!("the digits were wrong three times: nothing was set up. Look at the clock of the phone, and ask for a new one-time code")))
}

/// Easier to type.
fn in_fours(s: &str) -> String {
    s.chars().collect::<Vec<_>>().chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}
