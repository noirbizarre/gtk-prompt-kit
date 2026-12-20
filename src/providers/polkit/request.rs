//! One Polkit request: a [`Flow`], its native session and its window.
//!
//! A [`Request`] is the only place where the three meet. It owns nothing the
//! other requests can reach, so concurrent requests do not share input state
//! and one cannot cancel or complete another.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::authentication_session::{EventSink, Session, SessionEvent, SessionFactory};
use super::pam_method::Detector;
use crate::prompt::{Effect, Event, Flow, Outcome, Presenter, UserAction};

/// Called once with the final outcome.
pub type Finish = Box<dyn FnOnce(Outcome)>;

/// A live request.
pub struct Request {
    flow: RefCell<Flow>,
    factory: Rc<dyn SessionFactory>,
    presenter: Rc<dyn Presenter>,
    detector: Detector,
    session: RefCell<Option<Box<dyn Session>>>,
    finish: RefCell<Option<Finish>>,
    // Identifies the running attempt. Events carrying an older number come
    // from a session that was already replaced and are ignored.
    attempt: Cell<u64>,
}

impl Request {
    /// Start a request. Effects of the initial flow state run immediately.
    pub fn start(
        flow: Flow,
        initial: Vec<Effect>,
        factory: Rc<dyn SessionFactory>,
        presenter: Rc<dyn Presenter>,
        finish: Finish,
    ) -> Rc<Self> {
        let request = Rc::new(Self {
            flow: RefCell::new(flow),
            factory,
            presenter,
            detector: Detector::default(),
            session: RefCell::new(None),
            finish: RefCell::new(Some(finish)),
            attempt: Cell::new(0),
        });
        request.apply(initial);
        request
    }

    /// The user did something in the window.
    pub fn action(self: &Rc<Self>, action: UserAction) {
        let effects = self.flow.borrow_mut().on_action(action);
        self.apply(effects);
    }

    /// The requester withdrew the request (its `GCancellable` fired).
    pub fn withdraw(self: &Rc<Self>) {
        let effects = self.flow.borrow_mut().on_event(Event::Withdrawn);
        self.apply(effects);
    }

    /// Whether the request already ended.
    pub fn is_finished(&self) -> bool {
        self.flow.borrow().is_finished()
    }

    fn session_event(self: &Rc<Self>, event: SessionEvent) {
        let mut events = Vec::new();
        match event {
            SessionEvent::Request { text, echo } => events.push(Event::Prompt { text, echo }),
            SessionEvent::Info(text) => {
                // The match only changes the presentation, never what is sent.
                if let Some(state) = self.detector.from_info(&text) {
                    events.push(Event::Method(state));
                }
                events.push(Event::Info(text));
            }
            SessionEvent::Error(text) => events.push(Event::Error(text)),
            SessionEvent::Completed(gained) => {
                // The helper is done with this session either way.
                self.retire_session();
                events.push(Event::Completed(gained));
            }
        }
        for event in events {
            let effects = self.flow.borrow_mut().on_event(event);
            self.apply(effects);
        }
    }

    fn apply(self: &Rc<Self>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::StartAttempt(index) => self.start_attempt(index),
                Effect::Respond(secret) => {
                    if let Some(session) = self.session.borrow().as_ref() {
                        session.respond(&secret);
                    }
                    // `secret` is wiped as it drops here.
                }
                Effect::CancelAttempt => {
                    if let Some(session) = self.session.borrow().as_ref() {
                        session.cancel();
                    }
                }
                Effect::Render => {
                    let view = self.flow.borrow().view().clone();
                    self.presenter.render(&view);
                }
                Effect::Finish(outcome) => self.end(outcome),
            }
        }
    }

    fn start_attempt(self: &Rc<Self>, index: usize) {
        self.retire_session();
        let generation = self.attempt.get() + 1;
        self.attempt.set(generation);
        // A weak pointer: the native session lives inside this request, so a
        // strong one would never be released.
        let weak: Weak<Self> = Rc::downgrade(self);
        let sink: EventSink = Rc::new(move |event| {
            if let Some(request) = weak.upgrade()
                && request.attempt.get() == generation
                && !request.is_finished()
            {
                request.session_event(event);
            }
        });
        match self.factory.open(index, sink) {
            Ok(session) => *self.session.borrow_mut() = Some(session),
            Err(reason) => {
                let effects = self.flow.borrow_mut().on_event(Event::Failed(reason));
                self.apply(effects);
            }
        }
    }

    fn retire_session(&self) {
        if let Some(session) = self.session.borrow_mut().take() {
            // Dropped on the next main-loop turn: this may run inside one of
            // the session's own signal handlers. Without a running main loop
            // on this thread (unit tests) there is no handler to be inside of.
            if adw::glib::MainContext::default().is_owner() {
                adw::glib::idle_add_local_once(move || drop(session));
            }
        }
    }

    fn end(&self, outcome: Outcome) {
        self.retire_session();
        self.presenter.close();
        // `take` makes the completion run exactly once, whatever races.
        if let Some(finish) = self.finish.borrow_mut().take() {
            finish(outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::prompt::{Account, FeedbackKind, Method, Phase, Requester, Secret, View};

    #[derive(Default)]
    struct Log {
        opened: RefCell<Vec<(usize, EventSink)>>,
        responses: RefCell<Vec<String>>,
        cancels: Cell<u32>,
    }

    struct FakeSession(Rc<Log>);
    impl Session for FakeSession {
        fn respond(&self, secret: &Secret) {
            self.0
                .responses
                .borrow_mut()
                .push(secret.expose().to_owned());
        }
        fn cancel(&self) {
            self.0.cancels.set(self.0.cancels.get() + 1);
        }
    }

    struct FakeFactory(Rc<Log>, bool);
    impl SessionFactory for FakeFactory {
        fn open(&self, index: usize, sink: EventSink) -> Result<Box<dyn Session>, String> {
            if self.1 {
                return Err("helper missing".into());
            }
            self.0.opened.borrow_mut().push((index, sink));
            Ok(Box::new(FakeSession(self.0.clone())))
        }
    }

    #[derive(Default)]
    struct FakePresenter {
        views: RefCell<Vec<View>>,
        closed: Cell<u32>,
    }
    impl Presenter for FakePresenter {
        fn render(&self, view: &View) {
            self.views.borrow_mut().push(view.clone());
        }
        fn close(&self) {
            self.closed.set(self.closed.get() + 1);
        }
    }

    struct Rig {
        request: Rc<Request>,
        log: Rc<Log>,
        presenter: Rc<FakePresenter>,
        outcomes: Rc<RefCell<Vec<String>>>,
    }

    impl Rig {
        fn sink(&self) -> EventSink {
            self.log.opened.borrow().last().unwrap().1.clone()
        }
        fn last_view(&self) -> View {
            self.presenter.views.borrow().last().unwrap().clone()
        }
    }

    fn accounts(n: usize) -> Vec<Account> {
        (0..n)
            .map(|i| Account {
                name: format!("user{i}"),
                display_name: None,
                avatar_path: None,
            })
            .collect()
    }

    fn rig_with(n: usize, factory_fails: bool) -> Rig {
        let log = Rc::new(Log::default());
        let presenter = Rc::new(FakePresenter::default());
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let (flow, effects) = Flow::new(
            "m".into(),
            "a".into(),
            vec![],
            Requester::default(),
            accounts(n),
        );
        let recorded = outcomes.clone();
        let request = Request::start(
            flow,
            effects,
            Rc::new(FakeFactory(log.clone(), factory_fails)),
            presenter.clone(),
            Box::new(move |outcome| recorded.borrow_mut().push(format!("{outcome:?}"))),
        );
        Rig {
            request,
            log,
            presenter,
            outcomes,
        }
    }

    fn rig(n: usize) -> Rig {
        rig_with(n, false)
    }

    fn password(rig: &Rig) {
        rig.sink()(SessionEvent::Request {
            text: "Password: ".into(),
            echo: false,
        });
    }

    #[test]
    fn one_identity_opens_a_session_and_shows_the_window() {
        let rig = rig(1);
        assert_eq!(rig.log.opened.borrow().len(), 1);
        assert!(!rig.presenter.views.borrow().is_empty());
    }

    #[test]
    fn several_identities_open_no_session_until_one_is_chosen() {
        let rig = rig(3);
        assert!(rig.log.opened.borrow().is_empty());
        rig.request.action(UserAction::SelectAccount(2));
        rig.request.action(UserAction::Begin);
        assert_eq!(rig.log.opened.borrow()[0].0, 2);
    }

    #[test]
    fn a_submitted_password_reaches_the_session_and_leaves_the_view() {
        let rig = rig(1);
        password(&rig);
        rig.request
            .action(UserAction::Submit(Secret::new("pw".into())));
        assert_eq!(*rig.log.responses.borrow(), ["pw"]);
        assert!(rig.last_view().input.is_none());
    }

    #[test]
    fn success_completes_once_and_closes_the_window() {
        let rig = rig(1);
        password(&rig);
        let sink = rig.sink();
        sink(SessionEvent::Completed(true));
        sink(SessionEvent::Completed(true));
        assert_eq!(*rig.outcomes.borrow(), ["Authorized"]);
        assert_eq!(rig.presenter.closed.get(), 1);
    }

    #[test]
    fn a_wrong_password_opens_a_fresh_session_for_the_retry() {
        let rig = rig(1);
        password(&rig);
        rig.sink()(SessionEvent::Completed(false));
        assert_eq!(rig.log.opened.borrow().len(), 2);
        assert!(rig.outcomes.borrow().is_empty());
        assert_eq!(rig.last_view().failed_attempts, 1);
    }

    #[test]
    fn events_from_a_replaced_session_are_ignored() {
        let rig = rig(1);
        password(&rig);
        let stale = rig.sink();
        stale(SessionEvent::Completed(false));
        stale(SessionEvent::Completed(true));
        assert!(rig.outcomes.borrow().is_empty());
    }

    #[test]
    fn user_cancellation_cancels_the_session_and_completes_once() {
        let rig = rig(1);
        rig.request.action(UserAction::Cancel);
        rig.request.action(UserAction::Cancel);
        assert_eq!(rig.log.cancels.get(), 1);
        assert_eq!(*rig.outcomes.borrow(), ["Cancelled"]);
    }

    #[test]
    fn withdrawal_by_the_requester_closes_the_window_and_cancels_the_session() {
        let rig = rig(1);
        rig.request.withdraw();
        assert_eq!(rig.log.cancels.get(), 1);
        assert_eq!(rig.presenter.closed.get(), 1);
        assert_eq!(*rig.outcomes.borrow(), ["Cancelled"]);
    }

    #[test]
    fn a_withdrawal_racing_a_success_completes_only_once() {
        let rig = rig(1);
        password(&rig);
        rig.sink()(SessionEvent::Completed(true));
        rig.request.withdraw();
        rig.request.action(UserAction::Cancel);
        assert_eq!(rig.outcomes.borrow().len(), 1);
    }

    #[test]
    fn a_session_that_cannot_open_fails_the_request() {
        let rig = rig_with(1, true);
        assert_eq!(rig.outcomes.borrow().len(), 1);
        assert!(rig.outcomes.borrow()[0].starts_with("Failed"));
    }

    #[test]
    fn a_fingerprint_message_shows_a_guessed_wait_then_the_password_fallback() {
        let rig = rig(1);
        rig.sink()(SessionEvent::Info(
            "Place your finger on the fingerprint reader".into(),
        ));
        let view = rig.last_view();
        assert_eq!(view.method.method, Method::Fingerprint);
        assert!(view.input.is_none());

        password(&rig);
        let view = rig.last_view();
        assert_eq!(view.method.method, Method::Secret);
        assert_eq!(view.phase, Phase::AwaitingInput);
    }

    #[test]
    fn a_failed_fingerprint_shows_the_error_without_losing_the_request() {
        let rig = rig(1);
        rig.sink()(SessionEvent::Info("Place your finger on the reader".into()));
        rig.sink()(SessionEvent::Error("Failed to match fingerprint".into()));
        let view = rig.last_view();
        assert_eq!(view.feedback.last().unwrap().kind, FeedbackKind::Error);
        assert_eq!(view.action_id, "a");
    }

    #[test]
    fn concurrent_requests_keep_independent_state() {
        let first = rig(1);
        let second = rig(1);
        password(&first);
        first
            .request
            .action(UserAction::Submit(Secret::new("one".into())));
        second.request.action(UserAction::Cancel);
        assert_eq!(*first.log.responses.borrow(), ["one"]);
        assert!(second.log.responses.borrow().is_empty());
        assert!(first.outcomes.borrow().is_empty());
        assert_eq!(second.outcomes.borrow().len(), 1);
    }

    #[test]
    fn nothing_typed_is_ever_present_in_a_rendered_view() {
        let rig = rig(1);
        password(&rig);
        rig.request
            .action(UserAction::Submit(Secret::new("hunter2".into())));
        for view in rig.presenter.views.borrow().iter() {
            assert!(!format!("{view:?}").contains("hunter2"));
        }
    }
}
