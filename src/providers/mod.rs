//! Prompt providers.
//!
//! A provider speaks one protocol and translates it into the shared
//! [`crate::prompt`] model. Providers do not know about each other and one
//! failing to start must not stop the others.

pub mod polkit;
