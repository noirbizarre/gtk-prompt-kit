//! What a presenter draws.
//!
//! Every string here is untrusted display text. Presenters must set it as plain
//! text and never interpret it as markup.

/// What kind of detail a [`Fact`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactKind {
    /// The executable of the requesting process.
    Executable,
    /// The chain of parent processes.
    Ancestry,
    /// The working directory of the requesting process.
    WorkingDirectory,
    /// The terminal the requesting process is attached to.
    Terminal,
    /// The account the requesting process runs as.
    RunningAs,
}

/// One piece of requester context. Not proof of identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    /// Which detail this is.
    pub kind: FactKind,
    /// Sanitised value.
    pub value: String,
}

/// The application asking for authorisation.
///
/// Every field is optional: an unknown requester is a normal state, shown
/// neutrally, never filled in by guesswork.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Requester {
    /// Human-readable application name, when one could be resolved.
    pub name: Option<String>,
    /// Themed icon name of the application, when one could be resolved.
    pub icon_name: Option<String>,
    /// Technical context, shown behind a disclosure.
    pub facts: Vec<Fact>,
}

/// An account that can authenticate. Distinct from the [`Requester`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// The account name.
    pub name: String,
    /// A longer display name, when the system has one.
    pub display_name: Option<String>,
    /// Path of an avatar image, when one exists and is readable.
    pub avatar_path: Option<String>,
}

/// How the user is authenticating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// No specific method is known; show the provider's prompt as it is.
    Generic,
    /// A fingerprint reader is expected to be waiting.
    Fingerprint,
    /// A secret is being typed.
    Secret,
}

/// How sure the provider is about the [`Method`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Certainty {
    /// Derived from structure, such as a prompt that asks for input.
    Known,
    /// Derived from matching message text. May be wrong or localised away.
    Guessed,
}

/// The current method and how sure we are of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MethodState {
    /// The method.
    pub method: Method,
    /// The certainty.
    pub certainty: Certainty,
}

impl Default for MethodState {
    fn default() -> Self {
        Self {
            method: Method::Generic,
            certainty: Certainty::Known,
        }
    }
}

/// An input the provider is waiting for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputPrompt {
    /// The exact text supplied by the provider.
    pub text: String,
    /// Whether typed characters may be displayed.
    pub echo: bool,
}

/// Whether feedback is informational or an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackKind {
    /// Informational.
    Info,
    /// Something failed.
    Error,
}

/// A message shown without losing the request state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    /// Info or error.
    pub kind: FeedbackKind,
    /// The text.
    pub text: String,
}

/// Where a request is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The user must pick an account before authentication starts.
    ChoosingAccount,
    /// An authentication attempt is running and nothing is asked yet.
    Waiting,
    /// The provider asks for input.
    AwaitingInput,
    /// Finished. The window is about to close.
    Done,
}

/// Everything a presenter needs to draw a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// The message from the provider, such as "Authentication is required to run `id` as root".
    pub message: String,
    /// The identifier of the action, shown in the disclosure.
    pub action_id: String,
    /// Extra details from the provider, shown in the disclosure.
    pub details: Vec<(String, String)>,
    /// The application asking.
    pub requester: Requester,
    /// Accounts that can authenticate.
    pub accounts: Vec<Account>,
    /// Index of the account that authenticates.
    pub selected: usize,
    /// The method in use.
    pub method: MethodState,
    /// The pending input, if any.
    pub input: Option<InputPrompt>,
    /// Messages since the attempt started.
    pub feedback: Vec<Feedback>,
    /// Set when the last attempt failed and a new one started. Presenters
    /// use it to signal a retry.
    pub failed_attempts: u32,
    /// The phase.
    pub phase: Phase,
}
