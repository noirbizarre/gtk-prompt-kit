//! Registering with the Polkit daemon, and what can go wrong.

use miette::Diagnostic;
use thiserror::Error;

/// Why the Polkit provider could not start.
///
/// Diagnostic codes are public identifiers: do not rename them.
#[derive(Debug, Error, Diagnostic)]
#[non_exhaustive]
pub enum RegistrationError {
    /// This process is not in a logind session, so there is no session to serve.
    #[error("this process is not part of a login session: {reason}")]
    #[diagnostic(
        code(gtk_prompt_kit::polkit::no_session),
        help(
            "Start gtk-prompt-kit from your graphical session (for Hyprland: `exec-once = gtk-prompt-kit`), \
             not from a system service or `sudo`."
        )
    )]
    NoSession {
        /// What the native call reported.
        reason: String,
    },

    /// Another agent already serves this session.
    #[error("another Polkit authentication agent is already registered for this session")]
    #[diagnostic(
        code(gtk_prompt_kit::polkit::agent_conflict),
        help(
            "Only one agent can serve a session and gtk-prompt-kit does not replace it. \
             Stop the other agent (for example polkit-gnome, hyprpolkitagent or GNOME Shell's), \
             then start gtk-prompt-kit again. Other providers keep running."
        )
    )]
    AgentConflict {
        /// What Polkit reported.
        reason: String,
    },

    /// The registration failed for another reason.
    #[error("registering the Polkit authentication agent failed: {reason}")]
    #[diagnostic(
        code(gtk_prompt_kit::polkit::registration_failed),
        help("Check that polkitd is running: `systemctl status polkit`.")
    )]
    Failed {
        /// What Polkit reported.
        reason: String,
    },
}

impl RegistrationError {
    /// Classify the message of a failed registration.
    ///
    /// Polkit reports a conflict only as text: "An authentication agent
    /// already exists for the given subject". That wording is not localised
    /// by polkitd. An unrecognised message is a generic failure, never a
    /// conflict, so an unknown error cannot be mistaken for a benign one.
    pub fn from_register_message(message: &str) -> Self {
        let lower = message.to_lowercase();
        if lower.contains("already exists") {
            Self::AgentConflict {
                reason: message.to_owned(),
            }
        } else {
            Self::Failed {
                reason: message.to_owned(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_agent_is_reported_as_a_conflict() {
        let error = RegistrationError::from_register_message(
            "GDBus.Error:org.freedesktop.PolicyKit1.Error.Failed: An authentication agent already exists for the given subject",
        );
        assert!(matches!(error, RegistrationError::AgentConflict { .. }));
    }

    #[test]
    fn an_unrecognised_failure_is_never_taken_for_a_conflict() {
        let error = RegistrationError::from_register_message("connection refused");
        assert!(matches!(error, RegistrationError::Failed { .. }));
    }

    #[test]
    fn the_conflict_diagnostic_says_what_to_do_and_keeps_its_code() {
        let error = RegistrationError::AgentConflict {
            reason: String::new(),
        };
        let code = error.code().unwrap().to_string();
        assert_eq!(code, "gtk_prompt_kit::polkit::agent_conflict");
        assert!(
            error
                .help()
                .unwrap()
                .to_string()
                .contains("Stop the other agent")
        );
    }
}
