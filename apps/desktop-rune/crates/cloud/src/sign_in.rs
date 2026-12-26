//! Signing in: a provider in the system browser, or an email address with a code or password.

use std::sync::Arc;
use std::time::Duration;

use rune::{El, TextEdit, Tx, col, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{
    Brand, Button, ButtonSize, Dialog, FieldSize, Icon, Tone, after, brand, busy, close, copy,
    font, input, is_open, labelled, notice, open, separator, text_button,
};

use crate::account::{AccountChanged, Query, enter, is_configured, work};
use crate::clerk::{Account, Challenge, Factor, Methods, Next, Provider, Stage};
use crate::dpop;
use crate::failure::{Failure, Kind};
use crate::http::{decode, encode};
use crate::relay::Client;

const DIALOG: &str = "cloud-sign-in";
/// Closing the browser tells nobody, so a sign-in that never comes back ends by itself.
const BROWSER_WAIT: Duration = Duration::from_secs(180);
/// What Clerk calls a sign-in the person backed out of. That is not an error.
const CANCELLED: &str = "oauth_access_denied";

#[derive(Default)]
struct SignIn {
    methods: Query<Methods>,
    step: Step,
    email: TextEdit,
    secret: TextEdit,
    /// The button whose request is out.
    busy: Option<&'static str>,
    error: Option<Failure>,
    resent: bool,
    /// Goes up with every new start, so an answer to an earlier one is dropped.
    attempt: u64,
}

#[derive(Default)]
enum Step {
    #[default]
    Choose,
    Browser(Browser),
    Answer(Challenge),
    Waitlist,
    Waitlisted,
}

struct Browser {
    provider: Provider,
    /// Comes back in the callback, so a link from another sign-in is not mistaken for this one.
    tag: String,
    sign_in: String,
    url: String,
}

enum Outcome {
    In(Account),
    Next(Next),
}

pub fn register(app: &mut App) {
    app.insert(SignIn::default());
    app.on::<AccountChanged>(|app, _, _| {
        // Answers from before the change are dropped, so nothing else would end these.
        let sign_in = state(app);
        sign_in.busy = None;
        if std::mem::take(&mut sign_in.methods.pending) {
            load_methods(app);
        }
    });
}

fn state(app: &mut App) -> &mut SignIn {
    app.get_mut::<SignIn>()
}

pub fn open_sign_in(app: &mut App, tx: &mut Tx) {
    if !is_configured(app) || crate::account::account(app).is_some() {
        return;
    }
    if !matches!(app.get::<SignIn>().step, Step::Browser(_)) {
        restart(app, tx);
    }
    load_methods(app);
    open(app, tx, DIALOG);
    focus_field(app, tx);
}

/// Fields come in after the dialog did, when its close button already has the focus.
fn focus_field(app: &App, tx: &mut Tx) {
    match &app.get::<SignIn>().step {
        Step::Choose | Step::Waitlist => tx.focus_when_shown("cloud-email", false),
        Step::Answer(_) => tx.focus_when_shown("cloud-secret", false),
        Step::Browser(_) | Step::Waitlisted => {}
    }
}

/// Asks once how people may sign in. The dialog does this itself.
pub fn load_methods(app: &mut App) {
    let methods = &mut state(app).methods;
    if methods.data.is_none() && methods.start() {
        work(
            app,
            |client| client.clerk.methods(),
            |app, tx, found| {
                state(app).methods.finish(found);
                if is_open(app, DIALOG) {
                    focus_field(app, tx);
                }
            },
        );
    }
}

pub(crate) fn profile_url(app: &App) -> Option<&str> {
    app.get::<SignIn>().methods.data.as_ref()?.profile_url.as_deref()
}

fn restart(app: &mut App, tx: &mut Tx) {
    let state = state(app);
    state.attempt += 1;
    state.step = Step::Choose;
    state.secret = TextEdit::default();
    state.busy = None;
    state.error = None;
    state.resent = false;
    tx.animated();
}

/// Runs one request of the sign-in; an answer after the person moved on is dropped.
fn request<T: Send + 'static>(
    app: &mut App,
    busy: &'static str,
    run: impl FnOnce(&Arc<Client>) -> Result<T, Failure> + Send + 'static,
    done: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let sign_in = state(app);
    if sign_in.busy.is_some() {
        return;
    }
    sign_in.busy = Some(busy);
    sign_in.error = None;
    sign_in.resent = false;
    let attempt = sign_in.attempt;
    work(app, run, move |app, tx, result| {
        let sign_in = state(app);
        if sign_in.attempt != attempt {
            return;
        }
        sign_in.busy = None;
        match result {
            Ok(value) => done(app, tx, value),
            Err(failure) => sign_in.error = Some(failure).filter(|it| !it.is(CANCELLED)),
        }
        tx.animated();
    });
}

/// Reads the account in the same trip once Clerk says the person is in.
fn settle(client: &Client, next: Next) -> Result<Outcome, Failure> {
    let Next::Done(session) = next else {
        return Ok(Outcome::Next(next));
    };
    let account = client.clerk.account(Some(&session))?;
    account.map(Outcome::In).ok_or_else(Failure::unreadable)
}

fn go_on(app: &mut App, tx: &mut Tx, outcome: Outcome) {
    let step = match outcome {
        Outcome::In(account) => {
            restart(app, tx);
            state(app).email = TextEdit::default();
            close(app, tx, DIALOG);
            enter(app, tx, account, true);
            return;
        }
        Outcome::Next(Next::Ask(challenge)) => Step::Answer(challenge),
        Outcome::Next(Next::Waitlist) => Step::Waitlist,
        // Both were followed on the worker.
        Outcome::Next(Next::Done(_) | Next::Transfer) => Step::Choose,
    };
    let sign_in = state(app);
    sign_in.secret = TextEdit::default();
    sign_in.step = step;
    focus_field(app, tx);
}

/// Starts a sign-in in the system browser. Opens the dialog when it is not already open.
pub(crate) fn with_provider(app: &mut App, tx: &mut Tx, provider: Provider) {
    if !is_open(app, DIALOG) {
        open_sign_in(app, tx);
    }
    restart(app, tx);
    let tag = dpop::random_id();
    let strategy = provider.strategy.clone();
    let sent = tag.clone();
    let start = move |client: &Arc<Client>| {
        let back = format!("{}?__clerk_oauth_attempt={}", client.config.redirect, encode(&sent));
        client.clerk.start_browser(&strategy, &back)
    };
    request(app, "browser", start, move |app, tx, started| {
        let (sign_in, url) = (started.id, started.url);
        state(app).step = Step::Browser(Browser { provider, tag, sign_in, url });
        open_browser(app, tx);
        let attempt = state(app).attempt;
        after(app, BROWSER_WAIT, move |app, tx| {
            if state(app).attempt == attempt && matches!(state(app).step, Step::Browser(_)) {
                restart(app, tx);
                state(app).error = Some(Failure::new(
                    Kind::TimedOut,
                    "The browser did not finish signing in. Try again.",
                ));
            }
        });
    });
}

fn open_browser(app: &mut App, tx: &mut Tx) {
    let Step::Browser(browser) = &app.get::<SignIn>().step else { return };
    let refused = |app: &mut App| {
        state(app).error = Some(Failure::new(
            Kind::Other,
            "Could not open your browser. Copy the sign-in link and open it yourself.",
        ));
    };
    let opened = tx.open_url_redacted_then(&browser.url.clone(), move |app: &mut App, done, _| {
        if done.is_err() {
            refused(app);
        }
    });
    if opened.is_err() {
        refused(app);
    }
}

/// Takes a link the system opened this app for. Returns false when it is not a sign-in coming back.
pub fn receive_link(app: &mut App, _: &mut Tx, url: &str) -> bool {
    let Some(client) = crate::account::client(app) else { return false };
    let Some(back) = Callback::read(url, &client.config.redirect) else {
        return false;
    };
    if let Step::Browser(browser) = &app.get::<SignIn>().step
        && back.tag.as_ref().is_none_or(|tag| *tag == browser.tag)
    {
        let id = browser.sign_in.clone();
        let finish = move |client: &Arc<Client>| {
            let next = client.clerk.finish_browser(&id, back.nonce.as_deref())?;
            settle(client, next)
        };
        let done = |app: &mut App, tx: &mut Tx, outcome| go_on(app, tx, outcome);
        request(app, "finish", finish, done);
    }
    true
}

#[derive(Debug, PartialEq)]
struct Callback {
    tag: Option<String>,
    nonce: Option<String>,
}

impl Callback {
    fn read(url: &str, redirect: &str) -> Option<Self> {
        let url = url.split('#').next()?;
        let (address, query) = url.split_once('?').unwrap_or((url, ""));
        if address.trim_end_matches('/') != redirect.trim_end_matches('/') {
            return None;
        }
        let value = |name: &str| {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            pairs.find(|(key, _)| *key == name).map(|(_, value)| decode(value))
        };
        let (tag, nonce) = (value("__clerk_oauth_attempt"), value("rotating_token_nonce"));
        (tag.is_some() || nonce.is_some()).then_some(Self { tag, nonce })
    }
}

fn send_email(app: &mut App, _: &mut Tx) {
    let sign_in = app.get::<SignIn>();
    let email = sign_in.email.text.trim().to_owned();
    let (Some(methods), true) = (sign_in.methods.data.clone(), email.contains('@')) else {
        state(app).error = Some(Failure::new(Kind::Other, "Enter a valid email address."));
        return;
    };
    let start = move |client: &Arc<Client>| {
        let next = client.clerk.start_email(&email, &methods)?;
        settle(client, next)
    };
    request(app, "email", start, go_on);
}

fn send_answer(app: &mut App, _: &mut Tx) {
    let sign_in = app.get::<SignIn>();
    let Step::Answer(challenge) = &sign_in.step else { return };
    let secret = match challenge.factor {
        Factor::Password => sign_in.secret.text.to_string(),
        _ => sign_in.secret.text.split_whitespace().collect(),
    };
    if secret.is_empty() {
        return;
    }
    let challenge = challenge.clone();
    let answer = move |client: &Arc<Client>| {
        let next = client.clerk.answer(&challenge, &secret)?;
        settle(client, next)
    };
    request(app, "answer", answer, go_on);
}

fn resend(app: &mut App, _: &mut Tx) {
    let Step::Answer(challenge) = &app.get::<SignIn>().step else { return };
    let challenge = challenge.clone();
    let send = move |client: &Arc<Client>| client.clerk.send_code(&challenge);
    request(app, "resend", send, |app, _, ()| state(app).resent = true);
}

/// Answers with another of the factors the account has.
fn switch_factor(app: &mut App, index: usize) {
    let Step::Answer(current) = &app.get::<SignIn>().step else { return };
    let mut others = current.others.clone();
    if index >= others.len() {
        return;
    }
    let mut next = others.remove(index);
    let mut left = current.clone();
    left.others.clear();
    others.insert(0, left);
    next.others = others;
    let sent = next.clone();
    let send = move |client: &Arc<Client>| client.clerk.send_code(&sent);
    request(app, "switch", send, move |app, tx, ()| {
        state(app).secret = TextEdit::default();
        state(app).step = Step::Answer(next);
        focus_field(app, tx);
    });
}

fn join_waitlist(app: &mut App, _: &mut Tx) {
    let email = app.get::<SignIn>().email.text.trim().to_owned();
    if !email.contains('@') {
        state(app).error = Some(Failure::new(Kind::Other, "Enter a valid email address."));
        return;
    }
    let join = move |client: &Arc<Client>| client.clerk.join_waitlist(&email);
    request(app, "waitlist", join, |app, _, ()| state(app).step = Step::Waitlisted);
}

pub(crate) fn dialog(app: &App) {
    let sign_in = app.get::<SignIn>();
    let (title, line) = match &sign_in.step {
        Step::Choose => (t!(app, "Sign in to T3 Connect"), None),
        Step::Browser(_) => (t!(app, "Continue in your browser"), None),
        Step::Answer(challenge) => heading(app, challenge),
        Step::Waitlist => (t!(app, "Join the waitlist"), None),
        Step::Waitlisted => (
            t!(app, "You are on the waitlist"),
            Some(t!(app, "You will get an email when your account is ready.")),
        ),
    };
    let mut dialog = Dialog::new(DIALOG, title).width(400.0).on_close(restart);
    if let Some(line) = line {
        dialog = dialog.description(line);
    }
    dialog.build(app, |dialog| {
        let body = match &sign_in.step {
            Step::Choose => choose(app, sign_in),
            Step::Browser(browser) => waiting(app, sign_in, browser),
            Step::Answer(challenge) => question(app, sign_in, challenge),
            Step::Waitlist => waitlist(app, sign_in),
            Step::Waitlisted => done(app),
        };
        let error = sign_in.error.as_ref();
        let error = error.map(|failure| notice(app, Tone::Error, failure.text(app), None));
        let body = body.transition(motion::swap());
        dialog.child(col().w_full().gap(12.0).children(error).child(body))
    });
}

fn heading(app: &App, challenge: &Challenge) -> (String, Option<String>) {
    let sent = challenge.sent_to.as_ref();
    match (challenge.factor, challenge.stage) {
        (Factor::Password, _) => (t!(app, "Enter your password"), sent.cloned()),
        (Factor::EmailCode, Stage::First | Stage::SignUp) => (
            t!(app, "Check your email"),
            sent.map(|to| t!(app, "Enter the code sent to {address}.", address = to)),
        ),
        (Factor::EmailCode | Factor::PhoneCode, _) => (
            t!(app, "Two-step verification"),
            sent.map(|to| t!(app, "Enter the code sent to {address}.", address = to)),
        ),
        (Factor::App, _) => (
            t!(app, "Two-step verification"),
            Some(t!(app, "Enter the code from your authenticator app.")),
        ),
        (Factor::BackupCode, _) => {
            (t!(app, "Two-step verification"), Some(t!(app, "Enter one of your backup codes.")))
        }
    }
}

fn choose(app: &App, sign_in: &SignIn) -> El {
    let Some(methods) = &sign_in.methods.data else {
        return match &sign_in.methods.error {
            Some(failure) => {
                let retry = Button::new(t!(app, "Try again"))
                    .key("methods-retry")
                    .size(ButtonSize::Sm)
                    .busy(sign_in.methods.pending)
                    .on_press(|app, _| load_methods(app));
                notice(app, Tone::Error, failure.text(app), Some(retry))
            }
            None => busy(app, t!(app, "Loading sign-in options…")),
        };
    };
    let providers = provider_buttons(app, methods);
    let mut content = col().w_full().gap(14.0);
    let both = methods.email && !methods.providers.is_empty();
    if !methods.providers.is_empty() {
        content = content.child(col().key("providers").w_full().gap(8.0).children(providers));
    }
    if both {
        let or = text(t!(app, "or")).font(font::SMALL).color(app.colors.text_faint);
        let line = || col().grow(1.0).child(separator(app));
        content = content.child(row().key("or").w_full().gap(10.0).items_center().children([
            line(),
            or,
            line(),
        ]));
    }
    if methods.email {
        content = content.child(email_form(app, sign_in, t!(app, "Continue"), "email", send_email));
    }
    content.key("choose")
}

fn provider_buttons(app: &App, methods: &Methods) -> Vec<El> {
    const SIZE: f32 = 16.0;
    static MICROSOFT: rune::Icon = rune::Icon::svg(
        "microsoft",
        r##"<svg viewBox="0 0 23 23">
            <path fill="#f25022" d="M0 0h11v11H0z"/>
            <path fill="#7fba00" d="M12 0h11v11H12z"/>
            <path fill="#00a4ef" d="M0 12h11v11H0z"/>
            <path fill="#ffb900" d="M12 12h11v11H12z"/>
        </svg>"##,
    );
    let busy = app.get::<SignIn>().busy;
    let button = |provider: &Provider| {
        let label = t!(app, "Continue with {provider}", provider = &provider.name);
        let mark = match provider.strategy.as_str() {
            "oauth_google" => Some(brand(app, Brand::Google, SIZE)),
            "oauth_github" => Some(brand(app, Brand::GitHub, SIZE)),
            "oauth_apple" => Some(brand(app, Brand::Apple, SIZE)),
            "oauth_microsoft" => Some(rune::icon(&MICROSOFT, SIZE).a11y_hidden()),
            _ => None,
        };
        let mut button = Button::new(label)
            .key(provider.strategy.clone())
            .size(ButtonSize::Lg)
            .fill_width()
            .disabled(busy.is_some());
        if let Some(mark) = mark {
            button = button.lead_el(mark);
        }
        let provider = provider.clone();
        button.on_press(move |app, tx| with_provider(app, tx, provider.clone())).build(app)
    };
    methods.providers.iter().map(button).collect()
}

fn email_form(
    app: &App,
    sign_in: &SignIn,
    action: String,
    name: &'static str,
    send: fn(&mut App, &mut Tx),
) -> El {
    let label = t!(app, "Email address");
    let field = input(&sign_in.email, label.clone(), FieldSize::Lg)
        .placeholder("you@example.com")
        .autofocus()
        .on_edit(|app: &mut App| &mut state(app).email)
        .on_submit(send)
        .build(&app.kit)
        .key("cloud-email");
    let submit = Button::new(action)
        .key("email-send")
        .primary()
        .size(ButtonSize::Lg)
        .fill_width()
        .busy(sign_in.busy == Some(name))
        .disabled(sign_in.busy.is_some())
        .on_press(send)
        .build(app);
    col()
        .key("email-form")
        .w_full()
        .gap(12.0)
        .child(labelled(app, label, field, None))
        .child(submit)
}

fn waiting(app: &App, sign_in: &SignIn, browser: &Browser) -> El {
    let c = &app.colors;
    let line = if sign_in.busy == Some("finish") {
        busy(app, t!(app, "Signing in…"))
    } else {
        let name = &browser.provider.name;
        text(t!(app, "Sign in with {provider} there, then come back here.", provider = name))
            .font(font::BODY)
            .color(c.text_muted)
            .wrap()
    };
    let again = Button::new(t!(app, "Open again"))
        .key("open-again")
        .lead(Icon::ExternalLink)
        .disabled(sign_in.busy.is_some())
        .on_press(open_browser);
    let url = browser.url.clone();
    let link = Button::new(t!(app, "Copy link"))
        .key("copy-link")
        .ghost()
        .disabled(sign_in.busy.is_some())
        .on_press(move |_, tx| copy(tx, url.clone()));
    let back = Button::new(t!(app, "Back")).key("back").ghost().on_press(restart);
    let buttons = [again, link, back].map(|button| button.build(app));
    col()
        .key("browser")
        .w_full()
        .gap(16.0)
        .child(line)
        .child(row().w_full().gap(8.0).items_center().children(buttons))
}

fn question(app: &App, sign_in: &SignIn, challenge: &Challenge) -> El {
    let password = challenge.factor == Factor::Password;
    let label = if password { t!(app, "Password") } else { t!(app, "Code") };
    let mut field = input(&sign_in.secret, label.clone(), FieldSize::Lg)
        .autofocus()
        .on_edit(|app: &mut App| &mut state(app).secret)
        .on_submit(send_answer);
    if password {
        field = field.secure();
    }
    let field = field.build(&app.kit).key("cloud-secret");
    let submit = Button::new(t!(app, "Continue"))
        .key("answer")
        .primary()
        .size(ButtonSize::Lg)
        .fill_width()
        .busy(sign_in.busy == Some("answer"))
        .disabled(sign_in.busy.is_some() || sign_in.secret.text.is_empty())
        .on_press(send_answer)
        .build(app);

    let mut ways = Vec::new();
    if matches!(challenge.factor, Factor::EmailCode | Factor::PhoneCode) {
        let label = if sign_in.resent { t!(app, "Code sent again") } else { t!(app, "Resend") };
        ways.push(text_button(app, "resend", label, resend));
    }
    ways.extend(challenge.others.iter().enumerate().map(|(index, other)| {
        let label = match other.factor {
            Factor::Password => t!(app, "Use your password"),
            Factor::EmailCode => t!(app, "Email a code"),
            Factor::PhoneCode => t!(app, "Text a code"),
            Factor::App => t!(app, "Use authenticator app"),
            Factor::BackupCode => t!(app, "Use backup code"),
        };
        text_button(app, format!("other-{index}"), label, move |app, _| switch_factor(app, index))
    }));
    ways.push(text_button(app, "back", t!(app, "Back"), restart));
    col()
        .key("question")
        .w_full()
        .gap(14.0)
        .child(labelled(app, label, field, None))
        .child(submit)
        .child(row().w_full().gap(16.0).flex_wrap().items_center().children(ways))
}

fn waitlist(app: &App, sign_in: &SignIn) -> El {
    email_form(app, sign_in, t!(app, "Join the waitlist"), "waitlist", join_waitlist)
}

fn done(app: &App) -> El {
    Button::new(t!(app, "Done"))
        .key("done")
        .primary()
        .on_press(|app, tx| {
            restart(app, tx);
            close(app, tx, DIALOG);
        })
        .build(app)
}

/// Whether T3 Connect did not say how to sign in, or offers no way that works here.
pub fn has_no_sign_in(app: &App) -> bool {
    let methods = &app.get::<SignIn>().methods;
    match &methods.data {
        Some(ways) => ways.providers.is_empty() && !ways.email,
        None => methods.error.is_some(),
    }
}

/// One button per way to sign in, for a first-run page. `None` while signed in or not yet known;
/// call [`load_methods`] when the page opens.
pub fn sign_in_buttons(app: &App) -> Option<El> {
    let methods = app.try_get::<SignIn>()?.methods.data.as_ref()?;
    if crate::account::account(app).is_some() {
        return None;
    }
    let email = methods.email.then(|| {
        Button::new(t!(app, "Continue with email"))
            .key("email")
            .size(ButtonSize::Lg)
            .fill_width()
            .lead(Icon::Mail)
            .on_press(open_sign_in)
            .build(app)
    });
    Some(col().w_full().gap(8.0).children(provider_buttons(app, methods)).children(email))
}

#[cfg(test)]
mod tests {
    use super::Callback;

    #[test]
    fn only_this_apps_sign_in_link_is_taken() {
        let read = |url| Callback::read(url, "t3code://app/");
        let back = read("t3code://app/?__clerk_oauth_attempt=a%2Bb&rotating_token_nonce=n1#x");
        assert_eq!(back, Some(Callback { tag: Some("a+b".into()), nonce: Some("n1".into()) }));
        assert!(read("t3code://app?rotating_token_nonce=n1").is_some());
        assert_eq!(read("t3code://app/"), None);
        assert_eq!(read("t3code://app/thread/1?rotating_token_nonce=n1"), None);
        assert_eq!(read("t3code-dev://app/?rotating_token_nonce=n1"), None);
    }
}
