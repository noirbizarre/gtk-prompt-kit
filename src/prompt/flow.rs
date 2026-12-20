//! The provider-neutral state machine of one prompt.
//!
//! A [`Flow`] holds no I/O. It consumes [`Event`]s (from the provider) and
//! [`UserAction`]s (from the window) and answers with [`Effect`]s for the
//! caller to carry out. That makes every transition testable without GTK or
//! a running Polkit daemon.

use super::{
    Account, Certainty, Feedback, FeedbackKind, InputPrompt, Method, MethodState, Phase, Requester,
    Secret, View,
};

/// What the provider observed.
#[derive(Debug)]
pub enum Event {
    /// The provider asks for input.
    Prompt {
        /// The exact provider text.
        text: String,
        /// Whether typed characters may be displayed.
        echo: bool,
    },
    /// Informational text from the provider.
    Info(String),
    /// Error text from the provider.
    Error(String),
    /// The provider's method detection changed its mind.
    Method(MethodState),
    /// The attempt ended. `true` means the provider authorised the request.
    Completed(bool),
    /// The provider could not run the attempt at all.
    Failed(String),
    /// The requester asked to abandon the request (for example a cancelled `GCancellable`).
    Withdrawn,
}

/// What the user did in the window.
#[derive(Debug)]
pub enum UserAction {
    /// Pick another account. Only valid before an attempt starts.
    SelectAccount(usize),
    /// Start the attempt with the selected account.
    Begin,
    /// Answer the pending input.
    Submit(Secret),
    /// Cancel the request.
    Cancel,
}

/// How a request ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The provider authorised it.
    Authorized,
    /// The user or the requester abandoned it.
    Cancelled,
    /// It failed for a reason shown to the user.
    Failed(String),
}

/// What the caller must do after feeding the flow.
#[derive(Debug)]
pub enum Effect {
    /// Open an attempt for the account at this index.
    StartAttempt(usize),
    /// Send this answer to the provider.
    Respond(Secret),
    /// Tell the provider to abandon the running attempt.
    CancelAttempt,
    /// Redraw the window.
    Render,
    /// The request is over. Emitted exactly once.
    Finish(Outcome),
}

/// The state of one prompt.
#[derive(Debug)]
pub struct Flow {
    view: View,
    // Whether the running attempt asked for any input. An attempt that failed
    // without ever asking is not retried: retrying a failure that needs no
    // user action would loop forever without the user being able to intervene.
    attempt_interacted: bool,
    finished: bool,
}

impl Flow {
    /// Start a flow. With one account the attempt begins immediately.
    pub fn new(
        message: String,
        action_id: String,
        details: Vec<(String, String)>,
        requester: Requester,
        accounts: Vec<Account>,
    ) -> (Self, Vec<Effect>) {
        let phase = if accounts.len() == 1 {
            Phase::Waiting
        } else {
            Phase::ChoosingAccount
        };
        let mut flow = Self {
            view: View {
                message,
                action_id,
                details,
                requester,
                accounts,
                selected: 0,
                method: MethodState::default(),
                input: None,
                feedback: Vec::new(),
                failed_attempts: 0,
                phase,
            },
            attempt_interacted: false,
            finished: false,
        };
        let mut effects = Vec::new();
        if flow.view.accounts.is_empty() {
            // Nothing can authenticate: there is no point in showing a dialog.
            flow.finish(
                Outcome::Failed("no account can authenticate this request".into()),
                &mut effects,
            );
        } else if phase == Phase::Waiting {
            effects.push(Effect::StartAttempt(0));
        }
        if !flow.finished {
            effects.push(Effect::Render);
        }
        (flow, effects)
    }

    /// The current view.
    pub fn view(&self) -> &View {
        &self.view
    }

    /// Whether [`Effect::Finish`] was emitted.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Apply a provider event.
    pub fn on_event(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        // Late events after the end must not resurrect the window or finish twice.
        if self.finished {
            return effects;
        }
        match event {
            Event::Prompt { text, echo } => {
                self.attempt_interacted = true;
                self.view.input = Some(InputPrompt { text, echo });
                self.view.phase = Phase::AwaitingInput;
                // A request for typed input is structural evidence, unlike
                // matched text, so the method becomes known.
                self.view.method = MethodState {
                    method: Method::Secret,
                    certainty: Certainty::Known,
                };
            }
            Event::Info(text) => self.push(FeedbackKind::Info, text),
            Event::Error(text) => self.push(FeedbackKind::Error, text),
            Event::Method(state) => {
                self.view.method = state;
                // A fingerprint wait is not an input: the field stays hidden.
                if state.method == Method::Fingerprint {
                    self.view.input = None;
                    self.view.phase = Phase::Waiting;
                }
            }
            Event::Completed(true) => self.finish(Outcome::Authorized, &mut effects),
            Event::Completed(false) => {
                if self.attempt_interacted {
                    // Wrong password, fingerprint mismatch, etc.: start a new
                    // attempt on the same account, as GNOME's agent does.
                    self.view.failed_attempts += 1;
                    self.view.input = None;
                    self.view.method = MethodState::default();
                    self.view.phase = Phase::Waiting;
                    // The presenter words the retry message itself from
                    // `failed_attempts`; the flow only counts.
                    self.view.feedback.clear();
                    self.attempt_interacted = false;
                    effects.push(Effect::StartAttempt(self.view.selected));
                } else {
                    self.finish(
                        Outcome::Failed("authentication ended without a prompt".into()),
                        &mut effects,
                    );
                    return effects;
                }
            }
            Event::Failed(reason) => {
                self.finish(Outcome::Failed(reason), &mut effects);
                return effects;
            }
            Event::Withdrawn => {
                effects.push(Effect::CancelAttempt);
                self.finish(Outcome::Cancelled, &mut effects);
                return effects;
            }
        }
        effects.push(Effect::Render);
        effects
    }

    /// Apply a user action.
    pub fn on_action(&mut self, action: UserAction) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.finished {
            return effects;
        }
        match action {
            UserAction::SelectAccount(index) => {
                if self.view.phase == Phase::ChoosingAccount && index < self.view.accounts.len() {
                    self.view.selected = index;
                    effects.push(Effect::Render);
                }
            }
            UserAction::Begin => {
                if self.view.phase == Phase::ChoosingAccount {
                    self.view.phase = Phase::Waiting;
                    effects.push(Effect::StartAttempt(self.view.selected));
                    effects.push(Effect::Render);
                }
            }
            UserAction::Submit(secret) => {
                // The input is cleared before the secret leaves the flow, so
                // nothing in the view can echo it back.
                if self.view.input.take().is_some() {
                    self.view.phase = Phase::Waiting;
                    self.view.feedback.clear();
                    effects.push(Effect::Respond(secret));
                    effects.push(Effect::Render);
                }
            }
            UserAction::Cancel => {
                effects.push(Effect::CancelAttempt);
                self.finish(Outcome::Cancelled, &mut effects);
            }
        }
        effects
    }

    fn push(&mut self, kind: FeedbackKind, text: String) {
        self.view.feedback.push(Feedback { kind, text });
    }

    fn finish(&mut self, outcome: Outcome, effects: &mut Vec<Effect>) {
        self.finished = true;
        self.view.phase = Phase::Done;
        self.view.input = None;
        effects.push(Effect::Finish(outcome));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str) -> Account {
        Account {
            name: name.into(),
            display_name: None,
            avatar_path: None,
        }
    }

    fn flow(accounts: Vec<Account>) -> (Flow, Vec<Effect>) {
        Flow::new(
            "msg".into(),
            "org.example.action".into(),
            vec![],
            Requester::default(),
            accounts,
        )
    }

    fn finishes(effects: &[Effect]) -> usize {
        effects
            .iter()
            .filter(|e| matches!(e, Effect::Finish(_)))
            .count()
    }

    fn prompt(text: &str, echo: bool) -> Event {
        Event::Prompt {
            text: text.into(),
            echo,
        }
    }

    #[test]
    fn a_single_account_starts_authenticating_immediately() {
        let (flow, effects) = flow(vec![account("root")]);
        assert_eq!(flow.view().phase, Phase::Waiting);
        assert!(matches!(effects[0], Effect::StartAttempt(0)));
    }

    #[test]
    fn several_accounts_wait_for_an_explicit_choice() {
        let (mut flow, effects) = flow(vec![account("root"), account("admin")]);
        assert_eq!(flow.view().phase, Phase::ChoosingAccount);
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAttempt(_))));

        flow.on_action(UserAction::SelectAccount(1));
        let effects = flow.on_action(UserAction::Begin);
        assert!(matches!(effects[0], Effect::StartAttempt(1)));
    }

    #[test]
    fn the_account_cannot_change_once_an_attempt_runs() {
        let (mut flow, _) = flow(vec![account("root"), account("admin")]);
        flow.on_action(UserAction::Begin);
        flow.on_action(UserAction::SelectAccount(1));
        assert_eq!(flow.view().selected, 0);
    }

    #[test]
    fn a_request_without_any_account_finishes_as_failed() {
        let (flow, effects) = flow(vec![]);
        assert!(flow.is_finished());
        assert_eq!(finishes(&effects), 1);
    }

    #[test]
    fn a_masked_prompt_is_kept_masked_and_a_visible_prompt_visible() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(prompt("Password: ", false));
        assert!(!flow.view().input.as_ref().unwrap().echo);
        flow.on_event(prompt("Username: ", true));
        assert!(flow.view().input.as_ref().unwrap().echo);
    }

    #[test]
    fn the_provider_text_of_a_prompt_is_kept_verbatim() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(prompt("  <b>Password</b>: ", false));
        assert_eq!(
            flow.view().input.as_ref().unwrap().text,
            "  <b>Password</b>: "
        );
    }

    #[test]
    fn submitting_clears_the_input_and_hands_the_secret_over() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(prompt("Password: ", false));
        let effects = flow.on_action(UserAction::Submit(Secret::new("pw".into())));
        assert!(flow.view().input.is_none());
        assert!(matches!(&effects[0], Effect::Respond(s) if s.expose() == "pw"));
    }

    #[test]
    fn a_submission_without_a_pending_prompt_is_dropped() {
        let (mut flow, _) = flow(vec![account("root")]);
        let effects = flow.on_action(UserAction::Submit(Secret::new("pw".into())));
        assert!(effects.is_empty());
    }

    #[test]
    fn repeated_prompts_in_one_attempt_are_each_presented() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(prompt("First: ", false));
        flow.on_action(UserAction::Submit(Secret::new("a".into())));
        flow.on_event(prompt("Second: ", false));
        assert_eq!(flow.view().input.as_ref().unwrap().text, "Second: ");
        assert_eq!(flow.view().phase, Phase::AwaitingInput);
    }

    #[test]
    fn info_and_error_messages_are_kept_apart_from_the_input() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(Event::Info("touch the reader".into()));
        flow.on_event(Event::Error("no match".into()));
        flow.on_event(prompt("Password: ", false));
        let kinds: Vec<_> = flow.view().feedback.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, [FeedbackKind::Info, FeedbackKind::Error]);
        assert!(flow.view().input.is_some());
    }

    #[test]
    fn a_fingerprint_wait_shows_no_password_field() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(Event::Method(MethodState {
            method: Method::Fingerprint,
            certainty: Certainty::Guessed,
        }));
        assert!(flow.view().input.is_none());
        assert_eq!(flow.view().method.method, Method::Fingerprint);
        assert_eq!(flow.view().method.certainty, Certainty::Guessed);
    }

    #[test]
    fn a_password_prompt_after_the_fingerprint_wait_is_the_fallback() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(Event::Method(MethodState {
            method: Method::Fingerprint,
            certainty: Certainty::Guessed,
        }));
        flow.on_event(prompt("Password: ", false));
        assert_eq!(flow.view().method.method, Method::Secret);
        assert_eq!(flow.view().method.certainty, Certainty::Known);
        assert!(flow.view().input.is_some());
    }

    #[test]
    fn success_finishes_once_and_ignores_late_events() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_event(prompt("Password: ", false));
        let effects = flow.on_event(Event::Completed(true));
        assert_eq!(finishes(&effects), 1);
        assert!(matches!(effects[0], Effect::Finish(Outcome::Authorized)));
        assert!(flow.on_event(Event::Completed(true)).is_empty());
        assert!(flow.on_action(UserAction::Cancel).is_empty());
    }

    #[test]
    fn a_wrong_password_starts_a_new_attempt_on_the_same_account() {
        let (mut flow, _) = flow(vec![account("root"), account("admin")]);
        flow.on_action(UserAction::SelectAccount(1));
        flow.on_action(UserAction::Begin);
        flow.on_event(prompt("Password: ", false));
        flow.on_action(UserAction::Submit(Secret::new("bad".into())));
        let effects = flow.on_event(Event::Completed(false));
        assert!(matches!(effects[0], Effect::StartAttempt(1)));
        assert_eq!(finishes(&effects), 0);
        assert_eq!(flow.view().failed_attempts, 1);
        assert!(!flow.is_finished());
    }

    #[test]
    fn a_failure_without_any_prompt_does_not_loop() {
        let (mut flow, _) = flow(vec![account("root")]);
        let effects = flow.on_event(Event::Completed(false));
        assert_eq!(finishes(&effects), 1);
        assert!(matches!(effects[0], Effect::Finish(Outcome::Failed(_))));
    }

    #[test]
    fn cancelling_stops_the_attempt_and_finishes_once() {
        let (mut flow, _) = flow(vec![account("root")]);
        let effects = flow.on_action(UserAction::Cancel);
        assert!(matches!(effects[0], Effect::CancelAttempt));
        assert_eq!(finishes(&effects), 1);
        assert!(flow.on_event(Event::Completed(true)).is_empty());
    }

    #[test]
    fn a_withdrawn_request_is_cancelled_even_after_a_user_cancel_raced_it() {
        let (mut flow, _) = flow(vec![account("root")]);
        flow.on_action(UserAction::Cancel);
        assert!(flow.on_event(Event::Withdrawn).is_empty());
    }

    #[test]
    fn a_provider_failure_finishes_with_its_reason() {
        let (mut flow, _) = flow(vec![account("root")]);
        let effects = flow.on_event(Event::Failed("helper crashed".into()));
        assert!(matches!(&effects[0], Effect::Finish(Outcome::Failed(r)) if r == "helper crashed"));
    }
}
