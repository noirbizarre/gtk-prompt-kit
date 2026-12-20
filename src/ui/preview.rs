//! Previews of the real prompt window, without any provider.
//!
//! The `examples/` programs call [`run`]. A preview opens the production
//! [`PromptWindow`], drives it with the production [`Flow`], and replaces only
//! the provider with a timed script. So a layout, style or animation change is
//! visible without a Polkit request or a running agent, and what is previewed
//! is what ships.
//!
//! Type `wrong` as the password to see the retry feedback; anything else
//! succeeds.

use std::cell::{Cell, RefCell};
use std::process::ExitCode;
use std::rc::Rc;
use std::str::FromStr;
use std::time::Duration;

use adw::prelude::*;
use adw::{gio, glib};

use super::PromptWindow;
use crate::prompt::{
    Account, Certainty, Effect, Event, Fact, FactKind, Flow, Method, MethodState, Outcome,
    Requester, UserAction,
};

/// A state to preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// A masked password prompt for one account.
    Password,
    /// A visible (echoed) prompt, such as a user name.
    VisibleInput,
    /// Several accounts to choose from before authenticating.
    MultipleAccounts,
    /// The requester could not be identified.
    UnknownRequester,
    /// The first password is rejected and the prompt returns.
    WrongPassword,
    /// Waiting for a fingerprint, indefinitely.
    FingerprintWaiting,
    /// The fingerprint fails, then the password prompt appears.
    FingerprintFallback,
    /// The reader is unavailable, so only the password is offered.
    FingerprintUnavailable,
    /// A prompt from a provider other than Polkit.
    SecretPrompt,
}

impl Scenario {
    /// Every scenario and the name used to select it.
    pub const ALL: &'static [(&'static str, Scenario)] = &[
        ("password", Self::Password),
        ("visible-input", Self::VisibleInput),
        ("multiple-accounts", Self::MultipleAccounts),
        ("unknown-requester", Self::UnknownRequester),
        ("wrong-password", Self::WrongPassword),
        ("fingerprint-waiting", Self::FingerprintWaiting),
        ("fingerprint-fallback", Self::FingerprintFallback),
        ("fingerprint-unavailable", Self::FingerprintUnavailable),
        ("secret-prompt", Self::SecretPrompt),
    ];
}

impl FromStr for Scenario {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Self::ALL
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|(n, _)| *n).collect();
                format!(
                    "unknown scenario `{name}`; choose one of: {}",
                    names.join(", ")
                )
            })
    }
}

fn account(name: &str, display: Option<&str>) -> Account {
    Account {
        name: name.into(),
        display_name: display.map(Into::into),
        avatar_path: None,
    }
}

fn terminal_requester() -> Requester {
    Requester {
        name: Some("Terminal".into()),
        icon_name: Some("utilities-terminal".into()),
        facts: vec![
            Fact {
                kind: FactKind::Executable,
                value: "/usr/bin/pkexec".into(),
            },
            Fact {
                kind: FactKind::Ancestry,
                value: "pkexec \u{2190} zsh \u{2190} alacritty".into(),
            },
            Fact {
                kind: FactKind::WorkingDirectory,
                value: "~/src/project".into(),
            },
            Fact {
                kind: FactKind::Terminal,
                value: "/dev/pts/3".into(),
            },
        ],
    }
}

fn flow_for(scenario: Scenario) -> (Flow, Vec<Effect>) {
    let details = vec![
        ("polkit.subject-pid".to_owned(), "4242".to_owned()),
        ("command_line".to_owned(), "pkexec /usr/bin/id".to_owned()),
    ];
    let (message, action, requester, accounts) = match scenario {
        Scenario::MultipleAccounts => (
            "Authentication is required to run `/usr/bin/id` as the super user",
            "org.freedesktop.policykit.exec",
            terminal_requester(),
            vec![
                account("ann", Some("Ann Lee")),
                account("root", None),
                account("admin", Some("Administrator")),
            ],
        ),
        Scenario::UnknownRequester => (
            "Authentication is required to change system settings",
            "org.example.settings.write",
            Requester::default(),
            vec![account("ann", Some("Ann Lee"))],
        ),
        Scenario::SecretPrompt => (
            "Unlock the \u{201C}Login\u{201D} keyring to let an application use its stored passwords",
            "secrets.unlock",
            Requester {
                name: Some("Mail".into()),
                icon_name: Some("mail-unread-symbolic".into()),
                facts: vec![],
            },
            vec![account("ann", Some("Ann Lee"))],
        ),
        _ => (
            "Authentication is required to run `/usr/bin/id` as the super user",
            "org.freedesktop.policykit.exec",
            terminal_requester(),
            vec![account("root", None)],
        ),
    };
    Flow::new(message.into(), action.into(), details, requester, accounts)
}

struct Harness {
    scenario: Scenario,
    flow: RefCell<Flow>,
    window: PromptWindow,
    app: adw::Application,
    attempts: Cell<u32>,
}

impl Harness {
    fn apply(self: &Rc<Self>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Render => {
                    let view = self.flow.borrow().view().clone();
                    self.window.render(&view);
                }
                Effect::StartAttempt(_) => self.begin_attempt(),
                Effect::Respond(secret) => {
                    let wrong = secret.expose() == "wrong";
                    self.later(600, Event::Completed(!wrong));
                }
                Effect::CancelAttempt => {}
                Effect::Finish(outcome) => {
                    self.window.close();
                    println!("preview finished: {}", describe(&outcome));
                    self.app.quit();
                }
            }
        }
    }

    fn event(self: &Rc<Self>, event: Event) {
        let effects = self.flow.borrow_mut().on_event(event);
        self.apply(effects);
    }

    fn later(self: &Rc<Self>, millis: u64, event: Event) {
        let this = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(millis), move || this.event(event));
    }

    fn prompt(text: &str, echo: bool) -> Event {
        Event::Prompt {
            text: text.into(),
            echo,
        }
    }

    fn fingerprint() -> Event {
        Event::Method(MethodState {
            method: Method::Fingerprint,
            certainty: Certainty::Guessed,
        })
    }

    /// The scripted provider: what a real one would report, with the timing.
    fn begin_attempt(self: &Rc<Self>) {
        let attempt = self.attempts.get();
        self.attempts.set(attempt + 1);
        match self.scenario {
            Scenario::VisibleInput => self.later(400, Self::prompt("Username: ", true)),
            Scenario::FingerprintWaiting => {
                self.later(
                    300,
                    Event::Info("Place your finger on the fingerprint reader".into()),
                );
                self.later(300, Self::fingerprint());
            }
            Scenario::FingerprintFallback if attempt == 0 => {
                self.later(300, Self::fingerprint());
                self.later(
                    300,
                    Event::Info("Place your finger on the fingerprint reader".into()),
                );
                self.later(3500, Event::Error("Failed to match fingerprint".into()));
                self.later(4500, Self::prompt("Password: ", false));
            }
            Scenario::FingerprintUnavailable => {
                self.later(300, Event::Info("Fingerprint reader unavailable".into()));
                self.later(900, Self::prompt("Password: ", false));
            }
            _ => self.later(400, Self::prompt("Password: ", false)),
        }
    }
}

fn describe(outcome: &Outcome) -> String {
    format!("{outcome:?}")
}

/// Open the prompt window in `scenario` and run until it closes.
pub fn run(scenario: Scenario) -> ExitCode {
    let app = adw::Application::builder()
        .application_id("io.github.noirbizarre.GtkPromptKit.Preview")
        // A preview must start even while the real agent is running.
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let (flow, effects) = flow_for(scenario);
        let target: Rc<RefCell<Option<Rc<Harness>>>> = Rc::new(RefCell::new(None));
        let routed = target.clone();
        let window = PromptWindow::new(
            app,
            Rc::new(move |action: UserAction| {
                if let Some(harness) = routed.borrow().clone() {
                    let effects = harness.flow.borrow_mut().on_action(action);
                    harness.apply(effects);
                }
            }),
        );
        let harness = Rc::new(Harness {
            scenario,
            flow: RefCell::new(flow),
            window,
            app: app.clone(),
            attempts: Cell::new(0),
        });
        *target.borrow_mut() = Some(harness.clone());
        harness.apply(effects);
    });
    // The program's own arguments (the scenario name) are not GTK's.
    let code = app.run_with_args::<&str>(&[]);
    ExitCode::from(code.get())
}

/// Parse the scenario from the command line, or exit with the list of names.
///
/// Used by the examples: `cargo run --example polkit-authentication -- wrong-password`.
pub fn scenario_from_args(default: Scenario, allowed: &[Scenario]) -> Result<Scenario, String> {
    match std::env::args().nth(1) {
        None => Ok(default),
        Some(name) => {
            let scenario: Scenario = name.parse()?;
            if allowed.contains(&scenario) {
                Ok(scenario)
            } else {
                let names: Vec<&str> = Scenario::ALL
                    .iter()
                    .filter(|(_, s)| allowed.contains(s))
                    .map(|(n, _)| *n)
                    .collect();
                Err(format!(
                    "`{name}` is not previewed by this example; choose one of: {}",
                    names.join(", ")
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scenario_name_parses_back_to_its_scenario() {
        for (name, scenario) in Scenario::ALL {
            assert_eq!(name.parse::<Scenario>().unwrap(), *scenario);
        }
    }

    #[test]
    fn an_unknown_scenario_lists_the_valid_names() {
        let error = "nope".parse::<Scenario>().unwrap_err();
        assert!(error.contains("fingerprint-fallback"));
    }

    #[test]
    fn every_scenario_builds_a_flow_that_draws_something() {
        for (_, scenario) in Scenario::ALL {
            let (_, effects) = flow_for(*scenario);
            assert!(effects.iter().any(|e| matches!(e, Effect::Render)));
        }
    }
}
