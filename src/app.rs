//! The single process that hosts every provider.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::glib;
use adw::prelude::*;

use crate::error::{Error, Result};
use crate::prompt::PresenterFactory;
use crate::providers::polkit;
use crate::ui::WindowFactory;

/// The application ID. Also the D-Bus name, so a second instance activates
/// the first instead of registering a second agent.
pub const APP_ID: &str = "io.github.noirbizarre.GtkPromptKit";

/// Run until quit (SIGINT, SIGTERM or the application being asked to quit).
///
/// A provider that fails to start is reported and skipped; the others keep
/// running. Only when none could start does this return an error.
pub fn run() -> Result<()> {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let failure: Rc<RefCell<Option<Error>>> = Rc::new(RefCell::new(None));
    let started = Rc::new(Cell::new(false));
    // Kept alive for the whole run: dropping it unregisters the Polkit agent.
    let polkit_provider: Rc<RefCell<Option<polkit::Running>>> = Rc::new(RefCell::new(None));

    {
        let failure = failure.clone();
        let started = started.clone();
        let provider = polkit_provider.clone();
        app.connect_activate(move |app| {
            // Activation repeats when the application is launched again.
            if started.replace(true) {
                return;
            }
            let presenters: Rc<dyn PresenterFactory> = Rc::new(WindowFactory::new(app));
            let mut running = 0;
            match polkit::Running::start(presenters) {
                Ok(p) => {
                    *provider.borrow_mut() = Some(p);
                    running += 1;
                }
                Err(error) => {
                    // Reported by the caller when nothing else is running.
                    // With other providers, this would print the diagnostic
                    // and let them continue.
                    *failure.borrow_mut() = Some(Error::Polkit(error));
                }
            }
            if running == 0 {
                app.quit();
            } else {
                // No window is open between requests, so the process would
                // otherwise exit at once.
                std::mem::forget(app.hold());
            }
        });
    }

    for signal in [libc::SIGINT, libc::SIGTERM] {
        let app = app.clone();
        glib_unix::unix_signal_add_local(signal, move || {
            app.quit();
            glib::ControlFlow::Break
        });
    }

    {
        let provider = polkit_provider.clone();
        // Unregister explicitly, while the main loop still runs, rather than
        // leaving it to process teardown.
        app.connect_shutdown(move |_| {
            provider.borrow_mut().take();
        });
    }

    // The program's own flags are not GTK's.
    app.run_with_args::<&str>(&[]);
    let failed = failure.borrow_mut().take();
    failed.map_or(Ok(()), Err)
}
