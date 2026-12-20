//! GTK implementations of desktop prompt backends, starting with the Secrets Prompt backend
//!
//! The engine lives here; `src/main.rs` is a thin CLI over it. That split is
//! what lets the integration tests assert against the library for behaviour
//! and against the binary for output, and lets the `examples/` previews open
//! the real windows.
//!
//! * [`prompt`]: the provider-neutral model and state machine.
//! * [`ui`]: the shared GTK4 / Libadwaita window.
//! * [`providers`]: one module per protocol (today: Polkit).
//! * [`app`]: the single process that hosts them.

// miette's `Diagnostic` payloads carry source text and spans, which puts most
// error variants past clippy's 128-byte `Result` threshold. The lint is right
// about the cost and wrong about the trade: a large error that says what to do
// beats a small one that does not.
#![allow(clippy::result_large_err)]
#![warn(missing_docs)]
// `unsafe` is confined to the Polkit FFI bridge (`providers::polkit::ffi` and
// `providers::polkit::listener`), which opt in explicitly. Anywhere else it is
// a compile error, so a stray `unsafe` cannot slip in unreviewed.
#![deny(unsafe_code)]

pub mod app;
pub mod error;
pub mod prompt;
pub mod providers;
pub mod ui;

pub use error::{Error, Result};

/// Run the application until it is asked to quit.
///
/// # Errors
///
/// Returns [`Error`] when no provider could start.
pub fn run() -> Result<()> {
    app::run()
}
