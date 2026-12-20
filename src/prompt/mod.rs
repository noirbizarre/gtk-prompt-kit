//! The provider-neutral prompt model.
//!
//! Nothing in this module knows about Polkit, GObject or GTK. A provider turns
//! its protocol events into [`Event`]s, a [`Flow`] decides what happens next
//! and returns [`Effect`]s for the provider to carry out, and a presenter
//! draws the resulting [`View`]. Keeping the three apart is what lets the
//! Secrets Prompt and other future providers reuse the same window.

mod flow;
mod secret;
mod view;

pub use flow::{Effect, Event, Flow, Outcome, UserAction};
pub use secret::Secret;
pub use view::{
    Account, Certainty, Fact, FactKind, Feedback, FeedbackKind, InputPrompt, Method, MethodState,
    Phase, Requester, View,
};

use std::rc::Rc;

/// Draws a prompt. Implemented by the shared window; faked in tests.
pub trait Presenter {
    /// Draw the current state.
    fn render(&self, view: &View);
    /// Close the window.
    fn close(&self);
}

/// Opens a window for a prompt.
pub trait PresenterFactory {
    /// A new window. `on_action` must be called for each user action.
    fn open(&self, on_action: Rc<dyn Fn(UserAction)>) -> Rc<dyn Presenter>;
}
