//! Argument types only.
//!
//! No behaviour lives here: parsing is one concern and doing the work is
//! another, and keeping them apart is what lets the library be used without
//! the CLI.

use clap::{Parser, Subcommand};

/// GTK implementations of desktop prompt backends, starting with the Secrets Prompt backend
#[derive(Debug, Parser)]
#[command(name = "gtk-prompt-kit", version, about, long_about = None)]
pub struct Cli {
    /// Increase verbosity. Repeat for more.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// The subcommand to run. Without one, the application starts.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Start the application: the Polkit authentication agent for this session.
    ///
    /// This is what plain `gtk-prompt-kit` does; the name exists for scripts.
    Run,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    // Catches the derive mistakes that would otherwise only surface as a panic
    // the first time a user runs the binary.
    #[test]
    fn no_subcommand_means_run() {
        assert!(
            Cli::try_parse_from(["gtk-prompt-kit"])
                .unwrap()
                .command
                .is_none()
        );
    }

    #[test]
    fn the_run_subcommand_is_accepted() {
        assert!(matches!(
            Cli::try_parse_from(["gtk-prompt-kit", "run"])
                .unwrap()
                .command,
            Some(Command::Run)
        ));
    }

    #[test]
    fn the_command_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
