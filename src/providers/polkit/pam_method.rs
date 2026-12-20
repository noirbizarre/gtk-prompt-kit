//! Best-effort detection of the PAM method from conversation text.
//!
//! `PolkitAgentSession` exposes prompts and messages, not a machine-readable
//! method. So the only evidence that a fingerprint reader is waiting is the
//! wording of the informational messages `pam_fprintd` sends. That wording is
//! localised and can change, so:
//!
//! * a match is always reported as [`Certainty::Guessed`];
//! * a miss is not an error: the window falls back to the generic prompt;
//! * authentication never depends on this module. Responses go to the session
//!   whatever it decided.

use crate::prompt::{Certainty, Method, MethodState};

/// Words that, lowercased, mark a message as being about a fingerprint reader.
///
/// Extend this list to support another language; it only affects the label
/// and animation, never the authentication result.
const DEFAULT_KEYWORDS: &[&str] = &[
    "fingerprint",
    "fprint",
    "finger",
    "swipe your",
    // Translations shipped by fprintd's gettext catalogues.
    "empreinte",
    "huella",
    "impronta",
    "fingerabdruck",
    "vingerafdruk",
    "impressão digital",
    "digital",
    "отпечат",
    "指纹",
    "指紋",
    "지문",
];

/// Decides whether a message is about a fingerprint reader.
#[derive(Clone, Debug)]
pub struct Detector {
    keywords: Vec<String>,
}

impl Default for Detector {
    fn default() -> Self {
        Self::with_keywords(DEFAULT_KEYWORDS.iter().map(|k| (*k).to_owned()))
    }
}

impl Detector {
    /// A detector with its own keyword list, for other locales.
    pub fn with_keywords(keywords: impl IntoIterator<Item = String>) -> Self {
        Self {
            keywords: keywords
                .into_iter()
                .map(|k| k.to_lowercase())
                .filter(|k| !k.is_empty())
                .collect(),
        }
    }

    /// Whether the message looks like it concerns a fingerprint reader.
    pub fn is_fingerprint_message(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.keywords.iter().any(|k| text.contains(k.as_str()))
    }

    /// The method state implied by an informational message, if any.
    pub fn from_info(&self, text: &str) -> Option<MethodState> {
        self.is_fingerprint_message(text).then_some(MethodState {
            method: Method::Fingerprint,
            certainty: Certainty::Guessed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pam_fprintd_wait_message_is_a_guessed_fingerprint_state() {
        let state = Detector::default()
            .from_info("Place your finger on the fingerprint reader")
            .unwrap();
        assert_eq!(state.method, Method::Fingerprint);
        assert_eq!(state.certainty, Certainty::Guessed);
    }

    #[test]
    fn a_translated_message_is_recognised() {
        assert!(Detector::default().is_fingerprint_message("Lecteur d'empreintes digitales prêt"));
        assert!(
            Detector::default().is_fingerprint_message("Coloca tu dedo en el lector de huellas")
        );
    }

    #[test]
    fn an_unrelated_message_leaves_the_generic_prompt() {
        assert!(
            Detector::default()
                .from_info("Authentication is required")
                .is_none()
        );
    }

    #[test]
    fn a_custom_keyword_list_replaces_the_default() {
        let detector = Detector::with_keywords(["ika".to_owned()]);
        assert!(detector.is_fingerprint_message("IKA reader ready"));
        assert!(!detector.is_fingerprint_message("fingerprint"));
    }

    #[test]
    fn empty_keywords_never_match_everything() {
        let detector = Detector::with_keywords([String::new()]);
        assert!(!detector.is_fingerprint_message("anything"));
    }
}
