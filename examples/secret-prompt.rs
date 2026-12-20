//! Previews the shared window with a prompt that does not come from Polkit.
//!
//! ```sh
//! cargo run --example secret-prompt
//! ```
//!
//! It uses the same window as the Polkit dialog; only the message, the
//! requester and the account differ. A future Secrets Prompt provider will
//! feed the same window.

use std::process::ExitCode;

use gtk_prompt_kit::ui::preview::{Scenario, run};

fn main() -> ExitCode {
    run(Scenario::SecretPrompt)
}
