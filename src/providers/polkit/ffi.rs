//! Raw `libpolkit-agent-1` / `libpolkit-gobject-1` declarations and the thin
//! owning wrappers around them.
//!
//! This is the only module in the crate allowed to use `unsafe`. The
//! published `polkit-agent-rs` crates depend on glib 0.20 while this process
//! uses the glib that libadwaita re-exports; using them would load two glib
//! binding ecosystems side by side (see `docs/adr/001-polkit-ffi-bridge.md`).
//! The symbols below are declared against that single glib instead.
//!
//! Ownership rules, which every wrapper enforces:
//!
//! * a pointer returned "transfer full" is wrapped once and unreferenced in
//!   `Drop`;
//! * a pointer borrowed from a callback argument is referenced before it is
//!   stored, never kept raw;
//! * nothing here is `Send`: every object is used on the GTK main thread only.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;

use adw::glib::{self, ffi as glib_ffi, gobject_ffi, translate::*};

/// Opaque `PolkitAgentListener` instance (GObject parent first).
#[repr(C)]
pub struct PolkitAgentListener {
    parent_instance: gobject_ffi::GObject,
}

/// `PolkitAgentListenerClass`, as declared in `polkitagentlistener.h`.
#[repr(C)]
pub struct PolkitAgentListenerClass {
    parent_class: gobject_ffi::GObjectClass,
    /// Virtual method: start handling a request.
    pub initiate_authentication: Option<
        unsafe extern "C" fn(
            *mut PolkitAgentListener,
            *const c_char,        // action_id
            *const c_char,        // message
            *const c_char,        // icon_name
            *mut c_void,          // PolkitDetails*
            *const c_char,        // cookie
            *mut glib_ffi::GList, // identities
            *mut adw::gio::ffi::GCancellable,
            adw::gio::ffi::GAsyncReadyCallback,
            glib_ffi::gpointer,
        ),
    >,
    /// Virtual method: report the outcome of a request.
    pub initiate_authentication_finish: Option<
        unsafe extern "C" fn(
            *mut PolkitAgentListener,
            *mut adw::gio::ffi::GAsyncResult,
            *mut *mut glib_ffi::GError,
        ) -> glib_ffi::gboolean,
    >,
    // Padding reserved by Polkit for future virtual methods. It must be
    // present or the class struct would be smaller than the C one.
    _reserved: [Option<unsafe extern "C" fn()>; 8],
}

unsafe extern "C" {
    fn polkit_agent_listener_get_type() -> glib_ffi::GType;
    fn polkit_agent_listener_register(
        listener: *mut PolkitAgentListener,
        flags: c_int,
        subject: *mut c_void,
        object_path: *const c_char,
        cancellable: *mut adw::gio::ffi::GCancellable,
        error: *mut *mut glib_ffi::GError,
    ) -> glib_ffi::gpointer;
    fn polkit_agent_listener_unregister(handle: glib_ffi::gpointer);

    fn polkit_agent_session_new(
        identity: *mut c_void,
        cookie: *const c_char,
    ) -> *mut gobject_ffi::GObject;
    fn polkit_agent_session_initiate(session: *mut gobject_ffi::GObject);
    fn polkit_agent_session_response(session: *mut gobject_ffi::GObject, response: *const c_char);
    fn polkit_agent_session_cancel(session: *mut gobject_ffi::GObject);

    fn polkit_unix_session_new_for_process_sync(
        pid: c_int,
        cancellable: *mut adw::gio::ffi::GCancellable,
        error: *mut *mut glib_ffi::GError,
    ) -> *mut c_void;
    fn polkit_identity_to_string(identity: *mut c_void) -> *mut c_char;
    fn polkit_details_get_keys(details: *mut c_void) -> *mut *mut c_char;
    fn polkit_details_lookup(details: *mut c_void, key: *const c_char) -> *const c_char;
}

glib::wrapper! {
    /// The `PolkitAgentListener` base class, for subclassing.
    pub struct AgentListener(Object<PolkitAgentListener, PolkitAgentListenerClass>);

    match fn {
        type_ => || polkit_agent_listener_get_type(),
    }
}

/// An owned reference to a GObject-based Polkit value (identity or subject).
struct OwnedObject(*mut c_void);

impl OwnedObject {
    /// Take a reference to a borrowed object.
    ///
    /// # Safety
    /// `ptr` must be a valid, live GObject.
    unsafe fn from_borrowed(ptr: *mut c_void) -> Self {
        // SAFETY: the caller guarantees a live GObject; the extra reference
        // keeps it alive for as long as this wrapper exists.
        unsafe { gobject_ffi::g_object_ref(ptr.cast()) };
        Self(ptr)
    }
}

impl Clone for OwnedObject {
    fn clone(&self) -> Self {
        // SAFETY: `self.0` is a live GObject owned by this wrapper.
        unsafe { Self::from_borrowed(self.0) }
    }
}

impl Drop for OwnedObject {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns exactly one reference to a GObject.
        unsafe { gobject_ffi::g_object_unref(self.0.cast()) };
    }
}

/// A `PolkitIdentity` that can authenticate.
#[derive(Clone)]
pub struct Identity {
    object: OwnedObject,
    label: String,
}

impl Identity {
    /// Wrap a borrowed `PolkitIdentity*`.
    ///
    /// # Safety
    /// `ptr` must be a live `PolkitIdentity`.
    unsafe fn from_borrowed(ptr: *mut c_void) -> Self {
        // SAFETY: forwarded caller guarantee.
        let object = unsafe { OwnedObject::from_borrowed(ptr) };
        // SAFETY: `ptr` is live; the returned string is owned by us.
        let label = unsafe {
            let raw = polkit_identity_to_string(ptr);
            if raw.is_null() {
                String::new()
            } else {
                let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
                glib_ffi::g_free(raw.cast());
                text
            }
        };
        Self { object, label }
    }

    /// The identity as Polkit writes it, such as `unix-user:root`.
    pub fn label(&self) -> &str {
        &self.label
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Identity").field(&self.label).finish()
    }
}

/// The login session of a process, as a Polkit subject.
pub struct Subject(OwnedObject);

impl Subject {
    /// The `PolkitUnixSession` of the given process.
    ///
    /// Blocks on the logind lookup, which is local and short. Called once at
    /// start-up.
    pub fn session_of_process(pid: i32) -> Result<Self, String> {
        let mut error: *mut glib_ffi::GError = ptr::null_mut();
        // SAFETY: no cancellable; `error` is a valid out-pointer.
        let raw =
            unsafe { polkit_unix_session_new_for_process_sync(pid, ptr::null_mut(), &mut error) };
        if raw.is_null() {
            // SAFETY: on failure Polkit sets `error`, which we then own.
            let error: glib::Error = unsafe { from_glib_full(error) };
            return Err(error.message().to_owned());
        }
        // "transfer full": the wrapper takes over the one reference.
        Ok(Self(OwnedObject(raw)))
    }
}

/// An active registration. Unregisters when dropped.
pub struct Registration {
    handle: glib_ffi::gpointer,
    // Keeps the listener, and so its handler, alive while registered.
    _listener: AgentListener,
}

impl Registration {
    /// Register `listener` for `subject`.
    ///
    /// Not run in a separate thread: callbacks arrive on the thread-default
    /// main context, which is the GTK main loop. Fails, without replacing
    /// anything, when another agent already serves the session.
    pub fn register(listener: AgentListener, subject: &Subject) -> Result<Self, String> {
        let mut error: *mut glib_ffi::GError = ptr::null_mut();
        // SAFETY: the listener is a live PolkitAgentListener subclass and the
        // subject a live PolkitSubject; a NULL object path selects Polkit's
        // default path; `error` is a valid out-pointer.
        let handle = unsafe {
            polkit_agent_listener_register(
                listener.to_glib_none().0,
                0,
                subject.0.0,
                ptr::null(),
                ptr::null_mut(),
                &mut error,
            )
        };
        if handle.is_null() {
            // SAFETY: on failure Polkit sets `error`, which we then own.
            let error: glib::Error = unsafe { from_glib_full(error) };
            return Err(error.message().to_owned());
        }
        Ok(Self {
            handle,
            _listener: listener,
        })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: `handle` came from a successful register call and is
        // unregistered exactly once, here.
        unsafe { polkit_agent_listener_unregister(self.handle) };
    }
}

/// Read every key/value pair of a `PolkitDetails`.
///
/// # Safety
/// `details` must be NULL or a live `PolkitDetails`.
pub(super) unsafe fn read_details(details: *mut c_void) -> Vec<(String, String)> {
    if details.is_null() {
        return Vec::new();
    }
    // SAFETY: `details` is live; the returned vector is NULL-terminated and ours to free.
    unsafe {
        let keys = polkit_details_get_keys(details);
        if keys.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut cursor = keys;
        while !(*cursor).is_null() {
            let key = CStr::from_ptr(*cursor);
            let value = polkit_details_lookup(details, *cursor);
            if !value.is_null() {
                out.push((
                    key.to_string_lossy().into_owned(),
                    CStr::from_ptr(value).to_string_lossy().into_owned(),
                ));
            }
            cursor = cursor.add(1);
        }
        glib_ffi::g_strfreev(keys);
        out
    }
}

/// Collect the identities of a `GList` of `PolkitIdentity*`.
///
/// # Safety
/// `list` must be NULL or a live list of live `PolkitIdentity` objects.
pub(super) unsafe fn read_identities(list: *mut glib_ffi::GList) -> Vec<Identity> {
    let mut out = Vec::new();
    let mut node = list;
    while !node.is_null() {
        // SAFETY: each node's data is a live PolkitIdentity for the duration of the call.
        unsafe {
            if !(*node).data.is_null() {
                out.push(Identity::from_borrowed((*node).data));
            }
            node = (*node).next;
        }
    }
    out
}

/// A `PolkitAgentSession`: one authentication conversation.
pub struct SessionHandle {
    object: glib::Object,
}

impl SessionHandle {
    /// Create a session for `identity` and `cookie`. Nothing runs until
    /// [`SessionHandle::initiate`].
    pub fn new(identity: &Identity, cookie: &str) -> Option<Self> {
        let cookie = CString::new(cookie).ok()?;
        // SAFETY: the identity is live; the cookie is a valid C string.
        let raw = unsafe { polkit_agent_session_new(identity.object.0, cookie.as_ptr()) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: "transfer full" GObject, taken over once.
        let object: glib::Object = unsafe { from_glib_full(raw) };
        Some(Self { object })
    }

    /// The underlying object, to connect signals before [`SessionHandle::initiate`].
    pub fn object(&self) -> &glib::Object {
        &self.object
    }

    /// Start the helper.
    pub fn initiate(&self) {
        // SAFETY: a live PolkitAgentSession.
        unsafe { polkit_agent_session_initiate(self.object.to_glib_none().0) };
    }

    /// Answer the pending request. Returns `false`, sending nothing, when the
    /// text cannot be represented as a C string.
    pub fn respond(&self, response: &str) -> bool {
        use zeroize::Zeroize;
        // Built by hand so the buffer holding the secret can be wiped after the call.
        let mut bytes = Vec::with_capacity(response.len() + 1);
        bytes.extend_from_slice(response.as_bytes());
        if bytes.contains(&0) {
            bytes.zeroize();
            return false;
        }
        bytes.push(0);
        // SAFETY: live session; `bytes` is NUL-terminated with no interior NUL.
        unsafe {
            polkit_agent_session_response(self.object.to_glib_none().0, bytes.as_ptr().cast())
        };
        bytes.zeroize();
        true
    }

    /// Abandon the conversation.
    pub fn cancel(&self) {
        // SAFETY: a live PolkitAgentSession.
        unsafe { polkit_agent_session_cancel(self.object.to_glib_none().0) };
    }
}
