//! The `PolkitAgentListener` subclass.
//!
//! The listener only translates between the native callbacks and the
//! [`Handler`] trait. It decides nothing: requests are handed over and the
//! callback returns at once, so the GTK main loop never blocks waiting for
//! the user.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::fmt;
use std::rc::Rc;

use adw::gio::{self, ffi as gio_ffi};
use adw::glib::{
    self, ffi as glib_ffi, gobject_ffi, prelude::*, subclass::prelude::*, translate::*,
};

use super::ffi::{
    AgentListener, Identity, PolkitAgentListener, PolkitAgentListenerClass, read_details,
    read_identities,
};

/// A request as the native library delivered it, copied into owned Rust values.
pub struct Incoming {
    /// The Polkit action identifier.
    pub action_id: String,
    /// The message to show.
    pub message: String,
    /// Themed icon name suggested by the action.
    pub icon_name: String,
    /// Extra key/value details. Untrusted display text.
    pub details: Vec<(String, String)>,
    /// The one-time token tying the helper to this request.
    pub cookie: String,
    /// Accounts that can authenticate.
    pub identities: Vec<Identity>,
    /// Cancelled by Polkit when the requester gives up.
    pub cancellable: Option<gio::Cancellable>,
}

impl fmt::Debug for Incoming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The cookie authorises the helper's answer, so it is never printed.
        f.debug_struct("Incoming")
            .field("action_id", &self.action_id)
            .field("identities", &self.identities)
            .field("cookie", &"<redacted>")
            .finish_non_exhaustive()
    }
}

/// How a request ended, as reported to Polkit.
#[derive(Debug)]
pub enum Completed {
    /// The helper finished and Polkit has its answer.
    Done,
    /// The user or requester dismissed the request.
    Cancelled,
    /// The request could not be handled.
    Failed(String),
}

/// Completes one native request. Consumes itself, so it can run only once,
/// and completes as "failed" if dropped unused, so the requester is never
/// left waiting.
pub struct Completion {
    task: *mut gio_ffi::GTask,
}

impl Completion {
    /// Report the outcome to Polkit.
    pub fn complete(mut self, outcome: Completed) {
        let task = std::mem::replace(&mut self.task, std::ptr::null_mut());
        // SAFETY: `task` is the GTask created for this request and is
        // completed and released exactly once, because `self` was consumed.
        unsafe { return_task(task, outcome) };
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        if !self.task.is_null() {
            // SAFETY: as in `complete`; this is the only completion.
            unsafe {
                return_task(
                    self.task,
                    Completed::Failed("the request was dropped".into()),
                )
            };
        }
    }
}

/// # Safety
/// `task` must be a live GTask not yet completed. It is released here.
unsafe fn return_task(task: *mut gio_ffi::GTask, outcome: Completed) {
    // SAFETY: forwarded caller guarantee; each branch hands the task one result.
    unsafe {
        match outcome {
            Completed::Done => gio_ffi::g_task_return_boolean(task, glib_ffi::GTRUE),
            Completed::Cancelled => {
                let error = glib::Error::new(
                    gio::IOErrorEnum::Cancelled,
                    "the authentication dialog was dismissed",
                );
                gio_ffi::g_task_return_error(task, error.into_glib_ptr());
            }
            Completed::Failed(reason) => {
                let error = glib::Error::new(gio::IOErrorEnum::Failed, &reason);
                gio_ffi::g_task_return_error(task, error.into_glib_ptr());
            }
        }
        gobject_ffi::g_object_unref(task.cast());
    }
}

/// Receives requests from the listener.
pub trait Handler {
    /// A request arrived. Must return promptly and complete `completion`
    /// exactly once, later.
    fn initiate(&self, request: Incoming, completion: Completion);
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Listener {
        pub handler: RefCell<Option<Rc<dyn Handler>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Listener {
        const NAME: &'static str = "GtkPromptKitPolkitListener";
        type Type = super::Listener;
        type ParentType = AgentListener;
    }

    impl ObjectImpl for Listener {}
}

glib::wrapper! {
    /// The agent: a `PolkitAgentListener` that forwards to a [`Handler`].
    pub struct Listener(ObjectSubclass<imp::Listener>) @extends AgentListener;
}

impl Listener {
    /// Create a listener forwarding to `handler`.
    pub fn new(handler: Rc<dyn Handler>) -> Self {
        let listener: Self = glib::Object::new();
        *listener.imp().handler.borrow_mut() = Some(handler);
        listener
    }

    /// The base-class view used for registration.
    pub fn as_agent(&self) -> AgentListener {
        self.clone().upcast()
    }
}

// SAFETY: the class struct is `PolkitAgentListenerClass` and the only change is
// installing the two virtual methods the base class defines for subclasses.
unsafe impl IsSubclassable<imp::Listener> for AgentListener {
    fn class_init(class: &mut glib::Class<Self>) {
        <glib::Object as IsSubclassable<imp::Listener>>::class_init(class.upcast_ref_mut());
        let klass: &mut PolkitAgentListenerClass = class.as_mut();
        klass.initiate_authentication = Some(initiate_authentication);
        klass.initiate_authentication_finish = Some(initiate_authentication_finish);
    }

    fn instance_init(instance: &mut glib::subclass::InitializingObject<imp::Listener>) {
        <glib::Object as IsSubclassable<imp::Listener>>::instance_init(instance);
    }
}

unsafe fn text(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        // SAFETY: caller passes a NUL-terminated string.
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}

unsafe extern "C" fn initiate_authentication(
    listener: *mut PolkitAgentListener,
    action_id: *const c_char,
    message: *const c_char,
    icon_name: *const c_char,
    details: *mut c_void,
    cookie: *const c_char,
    identities: *mut glib_ffi::GList,
    cancellable: *mut gio_ffi::GCancellable,
    callback: gio_ffi::GAsyncReadyCallback,
    user_data: glib_ffi::gpointer,
) {
    // SAFETY: Polkit passes live objects and strings valid for this call;
    // everything needed later is copied or referenced here.
    unsafe {
        let task = gio_ffi::g_task_new(listener.cast(), cancellable, callback, user_data);
        let completion = Completion { task };
        let request = Incoming {
            action_id: text(action_id),
            message: text(message),
            icon_name: text(icon_name),
            details: read_details(details),
            cookie: text(cookie),
            identities: read_identities(identities),
            cancellable: if cancellable.is_null() {
                None
            } else {
                Some(from_glib_none(cancellable))
            },
        };
        let this: Borrowed<Listener> =
            from_glib_borrow(listener.cast::<<Listener as glib::object::ObjectType>::GlibType>());
        // Clone the handler out first: the handler may complete the request
        // synchronously, and must not find the cell still borrowed.
        let handler = this.imp().handler.borrow().clone();
        match handler {
            Some(handler) => handler.initiate(request, completion),
            None => completion.complete(Completed::Failed("no handler is installed".into())),
        }
    }
}

unsafe extern "C" fn initiate_authentication_finish(
    _listener: *mut PolkitAgentListener,
    result: *mut gio_ffi::GAsyncResult,
    error: *mut *mut glib_ffi::GError,
) -> glib_ffi::gboolean {
    // SAFETY: `result` is the GTask this listener created; propagating moves
    // its outcome into `error` when it failed.
    unsafe { gio_ffi::g_task_propagate_boolean(result.cast(), error) }
}
