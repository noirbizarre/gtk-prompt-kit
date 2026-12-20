//! Shared GTK4 / Libadwaita views.
//!
//! Provider-neutral: this module depends on [`crate::prompt`] and on nothing
//! under [`crate::providers`].

pub mod preview;
mod window;

pub use window::{PromptWindow, WindowFactory};
