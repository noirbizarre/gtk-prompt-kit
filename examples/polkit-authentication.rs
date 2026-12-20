//! Previews the Polkit authentication dialog without a Polkit request.
//!
//! ```sh
//! cargo run --example polkit-authentication [-- <scenario>]
//! ```
//!
//! Scenarios: `password` (default), `visible-input`, `multiple-accounts`,
//! `unknown-requester`, `wrong-password`. Type `wrong` as the password to see
//! the retry feedback; anything else succeeds.

use std::process::ExitCode;

use gtk_prompt_kit::ui::preview::{Scenario, run, scenario_from_args};

fn main() -> ExitCode {
    let allowed = [
        Scenario::Password,
        Scenario::VisibleInput,
        Scenario::MultipleAccounts,
        Scenario::UnknownRequester,
        Scenario::WrongPassword,
    ];
    match scenario_from_args(Scenario::Password, &allowed) {
        Ok(scenario) => run(scenario),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
