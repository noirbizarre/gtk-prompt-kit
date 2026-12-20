//! One authentication conversation, behind a trait.
//!
//! The trait is the boundary the tests fake. The production implementation
//! wraps `PolkitAgentSession`, connecting its four signals *before*
//! `initiate`, as the Polkit documentation requires, and forwarding them as
//! [`SessionEvent`]s.

use std::rc::Rc;

use adw::glib::{self, prelude::*};

use super::ffi::{Identity, SessionHandle};
use crate::prompt::Secret;

/// What the helper reported.
#[derive(Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// It asks for input. `echo` says whether typing may be displayed.
    Request {
        /// The exact helper text.
        text: String,
        /// Whether typed characters may be displayed.
        echo: bool,
    },
    /// Informational text.
    Info(String),
    /// Error text.
    Error(String),
    /// The attempt ended. `true` means authorisation was gained.
    Completed(bool),
}

/// Receives session events on the main thread.
pub type EventSink = Rc<dyn Fn(SessionEvent)>;

/// A running authentication conversation.
pub trait Session {
    /// Hand an answer to the helper. Only for a pending request.
    fn respond(&self, secret: &Secret);
    /// Abandon the conversation.
    fn cancel(&self);
}

/// Opens sessions. Faked in tests.
pub trait SessionFactory {
    /// Start a conversation for the identity at `index`, reporting to `sink`.
    fn open(&self, index: usize, sink: EventSink) -> Result<Box<dyn Session>, String>;
}

/// The production [`SessionFactory`], over `PolkitAgentSession`.
pub struct NativeSessions {
    identities: Vec<Identity>,
    cookie: String,
}

impl NativeSessions {
    /// Sessions for these identities and this request cookie.
    pub fn new(identities: Vec<Identity>, cookie: String) -> Self {
        Self { identities, cookie }
    }
}

impl SessionFactory for NativeSessions {
    fn open(&self, index: usize, sink: EventSink) -> Result<Box<dyn Session>, String> {
        let identity = self
            .identities
            .get(index)
            .ok_or_else(|| "the selected account no longer exists".to_owned())?;
        let handle = SessionHandle::new(identity, &self.cookie)
            .ok_or_else(|| "the authentication session could not be created".to_owned())?;

        let object = handle.object();
        // Signals are connected before `initiate`: events emitted while the
        // helper starts would otherwise be lost.
        let mut ids = Vec::new();
        let s = sink.clone();
        ids.push(object.connect_local("request", false, move |values| {
            let text: String = values[1].get().unwrap_or_default();
            let echo: bool = values[2].get().unwrap_or(false);
            s(SessionEvent::Request { text, echo });
            None
        }));
        let s = sink.clone();
        ids.push(object.connect_local("show-info", false, move |values| {
            s(SessionEvent::Info(values[1].get().unwrap_or_default()));
            None
        }));
        let s = sink.clone();
        ids.push(object.connect_local("show-error", false, move |values| {
            s(SessionEvent::Error(values[1].get().unwrap_or_default()));
            None
        }));
        let s = sink;
        ids.push(object.connect_local("completed", false, move |values| {
            s(SessionEvent::Completed(values[1].get().unwrap_or(false)));
            None
        }));
        handle.initiate();
        Ok(Box::new(Native { handle, ids }))
    }
}

struct Native {
    handle: SessionHandle,
    ids: Vec<glib::SignalHandlerId>,
}

impl Session for Native {
    fn respond(&self, secret: &Secret) {
        if !self.handle.respond(secret.expose()) {
            // Not representable as a C string; nothing was sent, and the
            // helper keeps waiting. Cancelling is the only honest outcome.
            self.handle.cancel();
        }
    }

    fn cancel(&self) {
        self.handle.cancel();
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        // Disconnecting breaks the reference cycle between the session and
        // the closures that point back at the request.
        for id in self.ids.drain(..) {
            self.handle.object().disconnect(id);
        }
    }
}
