//! The Polkit authentication agent provider.
//!
//! Everything Polkit-specific stays inside this module: cookies, identities,
//! the listener callbacks and `PolkitAgentSession`. What leaves it is the
//! provider-neutral [`crate::prompt`] model.
//!
//! The provider is one registration for the *current login session*, hosted
//! by the same process as every other provider. It never replaces another
//! agent and never registers machine-wide.

pub mod authentication_session;
pub mod ffi;
pub mod identity;
pub mod listener;
pub mod pam_method;
pub mod provenance;
pub mod registration;
pub mod request;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::gio::prelude::*;
use adw::glib;

use self::authentication_session::NativeSessions;
use self::listener::{Completed, Completion, Handler, Incoming, Listener};
use self::provenance::{Context, DesktopApps, Procfs};
pub use self::registration::RegistrationError;
use self::request::Request;
use crate::prompt::{Flow, Outcome, PresenterFactory};

/// The running provider. Dropping it cancels open requests and unregisters.
pub struct Running {
    agent: Rc<Agent>,
    // Declared after `agent` is used in `Drop`; unregisters when dropped.
    registration: Option<ffi::Registration>,
}

impl Running {
    /// Register for the current login session.
    ///
    /// # Errors
    ///
    /// [`RegistrationError`] when the process is outside a login session,
    /// when another agent already serves it, or when Polkit refuses.
    pub fn start(presenters: Rc<dyn PresenterFactory>) -> Result<Self, RegistrationError> {
        // The session subject comes from this very process: never an
        // arbitrary PID, and never the whole machine.
        let pid = i32::try_from(std::process::id()).unwrap_or(i32::MAX);
        let subject = ffi::Subject::session_of_process(pid)
            .map_err(|reason| RegistrationError::NoSession { reason })?;

        let agent = Rc::new(Agent {
            presenters,
            requests: RefCell::new(HashMap::new()),
            next_id: Cell::new(0),
            me: RefCell::new(Weak::new()),
        });
        *agent.me.borrow_mut() = Rc::downgrade(&agent);

        let listener = Listener::new(agent.clone());
        let registration = ffi::Registration::register(listener.as_agent(), &subject)
            .map_err(|reason| RegistrationError::from_register_message(&reason))?;
        Ok(Self {
            agent,
            registration: Some(registration),
        })
    }

    /// How many requests are open.
    pub fn open_requests(&self) -> usize {
        self.agent.requests.borrow().len()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Open requests are answered before the agent goes away, so no
        // requester is left waiting on a callback that will never come.
        let open: Vec<_> = self.agent.requests.borrow().values().cloned().collect();
        for request in open {
            request.withdraw();
        }
        // Unregisters from polkitd.
        self.registration.take();
    }
}

struct Agent {
    presenters: Rc<dyn PresenterFactory>,
    requests: RefCell<HashMap<u64, Rc<Request>>>,
    next_id: Cell<u64>,
    me: RefCell<Weak<Agent>>,
}

impl Handler for Agent {
    fn initiate(&self, incoming: Incoming, completion: Completion) {
        // Our own identifier rather than the cookie: the cookie is a secret
        // capability and is only ever used to open the session.
        let id = self.next_id.get() + 1;
        self.next_id.set(id);

        let current_user = glib::user_name();
        let current_user = current_user.to_string_lossy();
        let real_name = glib::real_name();
        let real_name = real_name.to_string_lossy();
        let accounts = incoming
            .identities
            .iter()
            .map(|i| identity::account_for(i.label(), Some(&current_user), Some(&real_name)))
            .collect();

        // Provenance is read apart from the session and carries no secret.
        let home = std::env::var("HOME").ok();
        let requester =
            provenance::collect(&incoming.details, &Procfs, &DesktopApps, &Context { home });

        let details = incoming
            .details
            .iter()
            .map(|(k, v)| (provenance::sanitize(k), provenance::sanitize(v)))
            .collect();
        let (flow, effects) = Flow::new(
            incoming.message.clone(),
            incoming.action_id.clone(),
            details,
            requester,
            accounts,
        );

        // The window needs the request to report actions, and the request
        // needs the window: the weak cell is filled once the request exists.
        let target: Rc<RefCell<Weak<Request>>> = Rc::new(RefCell::new(Weak::new()));
        let routed = target.clone();
        let presenter = self.presenters.open(Rc::new(move |action| {
            if let Some(request) = routed.borrow().upgrade() {
                request.action(action);
            }
        }));

        let agent = self.me.borrow().clone();
        let cancel_id: Rc<RefCell<Option<adw::gio::CancelledHandlerId>>> =
            Rc::new(RefCell::new(None));
        let cancellable = incoming.cancellable.clone();
        let cleanup = cancel_id.clone();
        let finish = Box::new(move |outcome: Outcome| {
            if let (Some(c), Some(id)) = (cancellable, cleanup.borrow_mut().take()) {
                c.disconnect_cancelled(id);
            }
            if let Some(agent) = agent.upgrade() {
                agent.requests.borrow_mut().remove(&id);
            }
            completion.complete(match outcome {
                Outcome::Authorized => Completed::Done,
                Outcome::Cancelled => Completed::Cancelled,
                Outcome::Failed(reason) => Completed::Failed(reason),
            });
        });

        let factory = Rc::new(NativeSessions::new(incoming.identities, incoming.cookie));
        let request = Request::start(flow, effects, factory, presenter, finish);
        *target.borrow_mut() = Rc::downgrade(&request);
        if request.is_finished() {
            return;
        }
        self.requests.borrow_mut().insert(id, request.clone());

        // Polkit cancels when the requester gives up. The callback only
        // schedules the withdrawal: disconnecting from inside a cancellable
        // callback would deadlock.
        if let Some(cancellable) = incoming.cancellable {
            let weak = Rc::downgrade(&request);
            let handler = cancellable.connect_cancelled_local(move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(request) = weak.upgrade() {
                        request.withdraw();
                    }
                });
            });
            *cancel_id.borrow_mut() = handler;
        }
    }
}
