//! The shared prompt window.
//!
//! Built only from GTK4 and Libadwaita widgets, so it follows the system
//! theme, accent colour, dark mode and animation settings. It knows nothing
//! about any provider: it draws a [`View`] and reports [`UserAction`]s.
//!
//! Layout, top to bottom, after GNOME's own authentication dialog: the
//! requesting application's icon and the heading; the provider's message; a
//! boxed list separating *who asks* from *who authenticates*; the method
//! status (fingerprint wait) and the input; feedback; the buttons.
//!
//! Every string drawn here is untrusted text. Labels are created with markup
//! disabled and rows with `use-markup` off, so `<b>` in a process name stays
//! literal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::{gdk, glib, gtk};

use crate::prompt::{
    Account, FactKind, FeedbackKind, Method, Phase, Presenter, PresenterFactory, Secret,
    UserAction, View,
};

const WIDTH: i32 = 440;
const UNKNOWN_APP_ICON: &str = "application-x-executable-symbolic";
const FINGERPRINT_ICONS: &[&str] = &["fingerprint-symbolic", "auth-fingerprint-symbolic"];

/// Opens [`PromptWindow`]s for an application.
pub struct WindowFactory {
    app: adw::Application,
}

impl WindowFactory {
    /// A factory for windows owned by `app`.
    pub fn new(app: &adw::Application) -> Self {
        Self { app: app.clone() }
    }
}

impl PresenterFactory for WindowFactory {
    fn open(&self, on_action: Rc<dyn Fn(UserAction)>) -> Rc<dyn Presenter> {
        Rc::new(PromptWindow::new(&self.app, on_action))
    }
}

/// One prompt window.
pub struct PromptWindow {
    inner: Rc<Inner>,
}

struct Inner {
    window: adw::Window,
    on_action: Rc<dyn Fn(UserAction)>,

    app_icon: gtk::Image,
    heading: gtk::Label,
    message: gtk::Label,

    requester_row: adw::ActionRow,
    requester_icon: gtk::Image,
    account_row: adw::ActionRow,
    account_avatar: adw::Avatar,
    account_combo: adw::ComboRow,
    details: adw::ExpanderRow,
    details_built: Cell<bool>,

    method_box: gtk::Box,
    method_icon: gtk::Image,
    method_spinner: gtk::Spinner,
    method_title: gtk::Label,
    method_subtitle: gtk::Label,
    pulse: adw::TimedAnimation,

    input_list: gtk::ListBox,
    secret_row: adw::PasswordEntryRow,
    visible_row: adw::EntryRow,
    input_revealer: gtk::Revealer,

    info: gtk::Label,
    error: gtk::Label,

    cancel: gtk::Button,
    confirm: gtk::Button,

    // What the last render drew, to animate only real changes.
    shown_input: Cell<bool>,
    shown_failures: Cell<u32>,
    selected_guard: Cell<bool>,
    last: RefCell<Option<View>>,
}

fn plain_label(css: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        // Untrusted text must never be parsed as Pango markup.
        .use_markup(false)
        .build();
    for class in css {
        label.add_css_class(class);
    }
    label
}

fn themed_icon(candidates: &[&str], fallback: &str) -> String {
    // The icon name differs between icon themes; pick one that exists so a
    // missing name does not render as a broken-image placeholder.
    let theme = gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    candidates
        .iter()
        .find(|name| theme.as_ref().is_some_and(|t| t.has_icon(name)))
        .copied()
        .unwrap_or(fallback)
        .to_owned()
}

/// The prompt text without its trailing separator: "Password: " becomes "Password".
fn prompt_title(text: &str) -> String {
    let trimmed = text.trim().trim_end_matches(':').trim();
    if trimmed.is_empty() {
        "Password".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn fact_title(kind: FactKind) -> &'static str {
    match kind {
        FactKind::Executable => "Program",
        FactKind::Ancestry => "Started by",
        FactKind::WorkingDirectory => "Working directory",
        FactKind::Terminal => "Terminal",
        FactKind::RunningAs => "Running as",
    }
}

impl PromptWindow {
    /// Create the window and show it.
    pub fn new(app: &adw::Application, on_action: Rc<dyn Fn(UserAction)>) -> Self {
        let app_icon = gtk::Image::builder()
            .pixel_size(64)
            .icon_name(UNKNOWN_APP_ICON)
            .build();
        app_icon.add_css_class("icon-dropshadow");
        let heading = plain_label(&["title-2"]);
        heading.set_label("Authentication Required");
        let message = plain_label(&[]);

        // --- who asks, and who authenticates ---
        let requester_icon = gtk::Image::from_icon_name(UNKNOWN_APP_ICON);
        let requester_row = adw::ActionRow::builder()
            .title("Requested by")
            .use_markup(false)
            .subtitle_lines(2)
            .build();
        requester_row.add_prefix(&requester_icon);
        requester_row.add_css_class("property");

        let account_avatar = adw::Avatar::new(32, None, true);
        let account_row = adw::ActionRow::builder()
            .title("Authenticating as")
            .use_markup(false)
            .build();
        account_row.add_prefix(&account_avatar);
        account_row.add_css_class("property");

        let account_combo = adw::ComboRow::builder()
            .title("Authenticate as")
            .use_markup(false)
            .visible(false)
            .build();

        let details = adw::ExpanderRow::builder()
            .title("Details")
            .use_markup(false)
            .build();

        let group = gtk::ListBox::new();
        group.add_css_class("boxed-list");
        group.set_selection_mode(gtk::SelectionMode::None);
        group.append(&requester_row);
        group.append(&account_row);
        group.append(&account_combo);
        group.append(&details);

        // --- authentication method status ---
        let method_icon = gtk::Image::builder().pixel_size(48).build();
        let method_spinner = gtk::Spinner::new();
        method_spinner.set_size_request(32, 32);
        let method_title = plain_label(&["heading"]);
        let method_subtitle = plain_label(&["dim-label", "caption"]);
        let method_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        method_box.set_halign(gtk::Align::Center);
        method_box.set_visible(false);
        method_box.append(&method_icon);
        method_box.append(&method_spinner);
        method_box.append(&method_title);
        method_box.append(&method_subtitle);

        // The pulse says "the reader is active" without implying an error:
        // a slow, shallow fade, and Libadwaita skips it when the user turned
        // animations off.
        let pulse = adw::TimedAnimation::new(
            &method_icon,
            0.45,
            1.0,
            1400,
            adw::PropertyAnimationTarget::new(&method_icon, "opacity"),
        );
        pulse.set_repeat_count(0);
        pulse.set_reverse(true);
        pulse.set_easing(adw::Easing::EaseInOutSine);

        // --- input ---
        let secret_row = adw::PasswordEntryRow::builder().title("Password").build();
        let visible_row = adw::EntryRow::builder()
            .title("Response")
            .visible(false)
            .build();
        let input_list = gtk::ListBox::new();
        input_list.add_css_class("boxed-list");
        input_list.set_selection_mode(gtk::SelectionMode::None);
        input_list.append(&secret_row);
        input_list.append(&visible_row);
        let input_revealer = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .transition_duration(250)
            .child(&input_list)
            .build();

        // --- feedback ---
        let info = plain_label(&["dim-label"]);
        info.set_visible(false);
        let error = gtk::Label::builder()
            .wrap(true)
            .use_markup(false)
            .justify(gtk::Justification::Center)
            // Announced by screen readers as soon as it appears.
            .accessible_role(gtk::AccessibleRole::Alert)
            .visible(false)
            .build();
        error.add_css_class("error");

        // --- buttons ---
        let cancel = gtk::Button::with_label("Cancel");
        let confirm = gtk::Button::with_label("Authenticate");
        confirm.add_css_class("suggested-action");
        confirm.add_css_class("pill");
        cancel.add_css_class("pill");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_halign(gtk::Align::Center);
        buttons.append(&cancel);
        buttons.append(&confirm);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 18);
        content.set_margin_top(24);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);
        content.append(&app_icon);
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 6);
        titles.append(&heading);
        titles.append(&message);
        content.append(&titles);
        content.append(&group);
        content.append(&method_box);
        content.append(&input_revealer);
        content.append(&info);
        content.append(&error);
        content.append(&buttons);

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(
            &adw::HeaderBar::builder()
                .show_title(false)
                .show_end_title_buttons(false)
                .show_start_title_buttons(false)
                .build(),
        );
        toolbar.set_content(Some(&content));

        let window = adw::Window::builder()
            .application(app)
            .title("Authentication Required")
            .default_width(WIDTH)
            .resizable(false)
            .content(&toolbar)
            .build();
        window.set_default_widget(Some(&confirm));

        let inner = Rc::new(Inner {
            window,
            on_action,
            app_icon,
            heading,
            message,
            requester_row,
            requester_icon,
            account_row,
            account_avatar,
            account_combo,
            details,
            details_built: Cell::new(false),
            method_box,
            method_icon,
            method_spinner,
            method_title,
            method_subtitle,
            pulse,
            input_list,
            secret_row,
            visible_row,
            input_revealer,
            info,
            error,
            cancel,
            confirm,
            shown_input: Cell::new(false),
            shown_failures: Cell::new(0),
            selected_guard: Cell::new(false),
            last: RefCell::new(None),
        });
        Self::connect(&inner);
        inner.window.present();
        Self { inner }
    }

    fn connect(inner: &Rc<Inner>) {
        let this = Rc::downgrade(inner);
        inner.cancel.connect_clicked({
            let this = this.clone();
            move |_| {
                if let Some(i) = this.upgrade() {
                    (i.on_action)(UserAction::Cancel);
                }
            }
        });
        inner.confirm.connect_clicked({
            let this = this.clone();
            move |_| {
                if let Some(i) = this.upgrade() {
                    i.confirm_pressed();
                }
            }
        });
        // Enter in either entry confirms, as in GNOME's dialog.
        inner.secret_row.connect_entry_activated({
            let this = this.clone();
            move |_| {
                if let Some(i) = this.upgrade() {
                    i.confirm_pressed();
                }
            }
        });
        inner.visible_row.connect_entry_activated({
            let this = this.clone();
            move |_| {
                if let Some(i) = this.upgrade() {
                    i.confirm_pressed();
                }
            }
        });
        inner.account_combo.connect_selected_notify({
            let this = this.clone();
            move |combo| {
                if let Some(i) = this.upgrade()
                    && !i.selected_guard.get()
                {
                    (i.on_action)(UserAction::SelectAccount(combo.selected() as usize));
                }
            }
        });
        // Closing the window (title-bar shortcut, compositor) is a cancel.
        inner.window.connect_close_request({
            let this = this.clone();
            move |_| {
                if let Some(i) = this.upgrade() {
                    let done = i
                        .last
                        .borrow()
                        .as_ref()
                        .is_some_and(|v| v.phase == Phase::Done);
                    if !done {
                        (i.on_action)(UserAction::Cancel);
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let this = this.clone();
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    if let Some(i) = this.upgrade() {
                        (i.on_action)(UserAction::Cancel);
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        inner.window.add_controller(keys);
    }

    /// Draw `view`.
    pub fn render(&self, view: &View) {
        self.inner.render(view);
    }

    /// Close the window without reporting a cancel.
    pub fn close(&self) {
        self.inner.close();
    }

    /// The underlying window, for tests and previews.
    pub fn window(&self) -> &adw::Window {
        &self.inner.window
    }
}

impl Presenter for PromptWindow {
    fn render(&self, view: &View) {
        self.inner.render(view);
    }

    fn close(&self) {
        self.inner.close();
    }
}

impl Inner {
    fn close(&self) {
        self.pulse.pause();
        // The entry content is cleared with the window, whatever state it was in.
        self.secret_row.set_text("");
        self.visible_row.set_text("");
        // Marks the window as finished so the close request is not a cancel.
        if let Some(view) = self.last.borrow_mut().as_mut() {
            view.phase = Phase::Done;
        }
        self.window.close();
    }

    fn confirm_pressed(&self) {
        let phase = self
            .last
            .borrow()
            .as_ref()
            .map(|v| (v.phase, v.input.as_ref().map(|i| i.echo)));
        match phase {
            Some((Phase::ChoosingAccount, _)) => (self.on_action)(UserAction::Begin),
            Some((Phase::AwaitingInput, Some(echo))) => {
                let row: &adw::EntryRow;
                let text = if echo {
                    row = &self.visible_row;
                    row.text().to_string()
                } else {
                    self.secret_row.text().to_string()
                };
                // Cleared before the action runs: from here the text lives
                // only in the `Secret`, which wipes itself when dropped.
                self.secret_row.set_text("");
                self.visible_row.set_text("");
                (self.on_action)(UserAction::Submit(Secret::new(text)));
            }
            _ => {}
        }
    }

    fn render(&self, view: &View) {
        let previous = self.last.borrow().clone();
        self.render_requester(view);
        self.render_accounts(view);
        self.render_details(view);
        self.render_method(view);
        self.render_input(view);
        self.render_feedback(view, previous.as_ref());

        self.message.set_label(&view.message);
        self.message.set_visible(!view.message.is_empty());
        self.render_buttons(view);
        *self.last.borrow_mut() = Some(view.clone());
    }

    fn render_requester(&self, view: &View) {
        let known = view.requester.name.is_some();
        let name = view
            .requester
            .name
            .clone()
            .unwrap_or_else(|| "Unknown application".to_owned());
        self.requester_row.set_title("Requested by");
        self.requester_row.set_subtitle(&name);
        let icon = view
            .requester
            .icon_name
            .as_deref()
            .unwrap_or(UNKNOWN_APP_ICON);
        // A generic icon, not the user's avatar, stands for an unresolved requester.
        self.requester_icon.set_icon_name(Some(icon));
        self.app_icon
            .set_icon_name(Some(if known { icon } else { UNKNOWN_APP_ICON }));
        self.app_icon.set_pixel_size(64);
        self.app_icon
            .update_property(&[gtk::accessible::Property::Label(&format!(
                "Requested by {name}"
            ))]);
        if !known {
            self.requester_row.set_tooltip_text(Some(
                "The requesting application could not be identified. Check the message and details.",
            ));
        }
    }

    fn render_accounts(&self, view: &View) {
        let choosing = view.phase == Phase::ChoosingAccount && view.accounts.len() > 1;
        self.account_combo.set_visible(choosing);
        self.account_row.set_visible(!choosing);
        if choosing {
            let names: Vec<String> = view.accounts.iter().map(account_label).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            self.selected_guard.set(true);
            self.account_combo
                .set_model(Some(&gtk::StringList::new(&names)));
            self.account_combo.set_selected(view.selected as u32);
            self.selected_guard.set(false);
        }
        if let Some(account) = view.accounts.get(view.selected) {
            self.account_row.set_subtitle(&account_label(account));
            self.account_avatar.set_text(Some(&account.name));
            let texture = account
                .avatar_path
                .as_deref()
                .and_then(|p| gdk::Texture::from_file(&adw::gio::File::for_path(p)).ok());
            self.account_avatar.set_custom_image(texture.as_ref());
        }
    }

    fn render_details(&self, view: &View) {
        // The details never change during a request; building them once
        // keeps the expander open if the user opened it.
        if self.details_built.replace(true) {
            return;
        }
        let row = |title: &str, value: &str| {
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(value)
                .use_markup(false)
                .subtitle_selectable(true)
                .build();
            row.add_css_class("property");
            row
        };
        self.details.add_row(&row("Action", &view.action_id));
        for fact in &view.requester.facts {
            self.details
                .add_row(&row(fact_title(fact.kind), &fact.value));
        }
        for (key, value) in &view.details {
            self.details.add_row(&row(key, value));
        }
        self.details
            .set_subtitle("Provided by the requesting program. It is not proof of its identity.");
    }

    fn render_method(&self, view: &View) {
        let waiting = matches!(view.phase, Phase::Waiting);
        let fingerprint = view.method.method == Method::Fingerprint && view.phase != Phase::Done;
        let show = fingerprint || waiting;
        self.method_box.set_visible(show);
        self.method_icon.set_visible(fingerprint);
        self.method_spinner.set_visible(!fingerprint);
        self.method_spinner.set_spinning(show && !fingerprint);

        if fingerprint {
            self.method_icon.set_icon_name(Some(&themed_icon(
                FINGERPRINT_ICONS,
                "dialog-password-symbolic",
            )));
            self.method_title
                .set_label("Waiting for fingerprint\u{2026}");
            // The provider's own text, when one was shown, is the precise
            // instruction (swipe or touch); ours is only a summary.
            let hint = view
                .feedback
                .iter()
                .rev()
                .find(|f| f.kind == FeedbackKind::Info)
                .map_or("Place your finger on the reader.", |f| f.text.as_str());
            self.method_subtitle.set_label(hint);
            self.method_subtitle.set_visible(true);
            self.method_box
                .update_property(&[gtk::accessible::Property::Label("Waiting for fingerprint")]);
            if self.pulse.state() != adw::AnimationState::Playing {
                self.pulse.play();
            }
        } else {
            self.pulse.pause();
            self.method_icon.set_opacity(1.0);
            self.method_title.set_label("Authenticating\u{2026}");
            self.method_subtitle.set_visible(false);
        }
    }

    fn render_input(&self, view: &View) {
        let had = self.shown_input.get();
        match &view.input {
            Some(input) => {
                let row_title = prompt_title(&input.text);
                self.secret_row.set_visible(!input.echo);
                self.visible_row.set_visible(input.echo);
                if input.echo {
                    self.visible_row.set_title(&row_title);
                } else {
                    self.secret_row.set_title(&row_title);
                }
                self.input_revealer.set_reveal_child(true);
                if !had
                    || view.failed_attempts != self.shown_failures.get()
                    || view.input != self.last.borrow().as_ref().and_then(|v| v.input.clone())
                {
                    // A new prompt starts empty and takes the keyboard focus,
                    // so the user can type straight away.
                    self.secret_row.set_text("");
                    self.visible_row.set_text("");
                    if input.echo {
                        self.visible_row.grab_focus();
                    } else {
                        self.secret_row.grab_focus();
                    }
                }
            }
            None => {
                self.secret_row.set_text("");
                self.visible_row.set_text("");
                self.input_revealer.set_reveal_child(false);
            }
        }
        self.shown_input.set(view.input.is_some());
    }

    fn render_feedback(&self, view: &View, previous: Option<&View>) {
        let last_info = view
            .feedback
            .iter()
            .rev()
            .find(|f| f.kind == FeedbackKind::Info);
        // While the fingerprint instruction is the status line, repeating it here is noise.
        let show_info =
            last_info.filter(|_| view.method.method != Method::Fingerprint || view.input.is_some());
        self.info.set_visible(show_info.is_some());
        if let Some(info) = show_info {
            self.info.set_label(&info.text);
        }

        let last_error = view
            .feedback
            .iter()
            .rev()
            .find(|f| f.kind == FeedbackKind::Error);
        let retry = view.failed_attempts > 0 && view.failed_attempts != self.shown_failures.get();
        let text = match (last_error, view.failed_attempts) {
            (Some(error), _) => Some(error.text.clone()),
            (None, n) if n > 0 => {
                Some("Sorry, that didn\u{2019}t work. Please try again.".to_owned())
            }
            _ => None,
        };
        self.error.set_visible(text.is_some());
        if let Some(text) = text {
            self.error.set_label(&text);
        }
        if retry {
            self.shake();
        }
        self.shown_failures.set(view.failed_attempts);
        let _ = previous;
    }

    fn render_buttons(&self, view: &View) {
        match view.phase {
            Phase::ChoosingAccount => {
                self.confirm.set_label("Continue");
                self.confirm.set_sensitive(true);
            }
            Phase::AwaitingInput => {
                self.confirm.set_label("Authenticate");
                self.confirm.set_sensitive(true);
            }
            _ => {
                self.confirm.set_label("Authenticate");
                // Nothing to confirm while the provider is not asking.
                self.confirm.set_sensitive(false);
            }
        }
        let _ = (&self.heading, &self.input_list, &self.method_title);
    }

    /// A short horizontal shake of the entry, as on a GNOME login screen.
    fn shake(&self) {
        let list = self.input_list.clone();
        let target = adw::CallbackAnimationTarget::new(move |value| {
            let offset = (value * std::f64::consts::PI * 6.0).sin() * 10.0 * (1.0 - value);
            list.set_margin_start(offset.max(0.0) as i32);
            list.set_margin_end((-offset).max(0.0) as i32);
        });
        let animation = adw::TimedAnimation::new(&self.input_list, 0.0, 1.0, 400, target);
        animation.set_easing(adw::Easing::Linear);
        animation.play();
    }
}

fn account_label(account: &Account) -> String {
    match &account.display_name {
        Some(display) => format!("{display} ({})", account.name),
        None => account.name.clone(),
    }
}
