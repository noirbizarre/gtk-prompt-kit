//! Previews the fingerprint states of the authentication dialog.
//!
//! ```sh
//! cargo run --example polkit-fingerprint [-- <scenario>]
//! ```
//!
//! Scenarios: `fingerprint-waiting` (default, waits indefinitely),
//! `fingerprint-fallback` (fails after a few seconds, then asks for the
//! password), `fingerprint-unavailable` (no reader, password only).

use std::process::ExitCode;

use gtk_prompt_kit::ui::preview::{Scenario, run, scenario_from_args};

fn main() -> ExitCode {
    let allowed = [
        Scenario::FingerprintWaiting,
        Scenario::FingerprintFallback,
        Scenario::FingerprintUnavailable,
    ];
    match scenario_from_args(Scenario::FingerprintWaiting, &allowed) {
        Ok(scenario) => run(scenario),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
