//! Secret input that cannot leak through formatting.

use std::fmt;

use zeroize::Zeroizing;

/// A secret typed by the user.
///
/// `Debug` never prints the content, so a stray `{:?}` in a log line or a
/// panic message cannot disclose a password. The buffer is overwritten when the
/// value is dropped, so the secret does not outlive the hand-off to the
/// provider.
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// Wrap typed text.
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// Borrow the content for the single call that hands it to the provider.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The length would still help an attacker reading logs, so it is not
        // printed either.
        f.write_str("Secret(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_redacted_in_debug_output() {
        let secret = Secret::new("hunter2".into());
        assert!(!format!("{secret:?}").contains("hunter2"));
        assert!(!format!("{:#?}", Some(&secret)).contains("hunter2"));
    }

    #[test]
    fn a_secret_exposes_its_content_to_the_caller_that_hands_it_over() {
        assert_eq!(Secret::new("pw".into()).expose(), "pw");
    }
}
