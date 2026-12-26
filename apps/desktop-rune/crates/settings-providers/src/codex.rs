//! ChatGPT accounts: the Codex the server downloads for one, and its sign-in.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::server::{AuthStatus, ServerProvider};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, SettingsRow, close,
    disclosure_chevron, font, input, motion, open, open_link, radio_group,
};

use crate::accounts::{self, Account, Auth, Install};
use crate::fields::{self, email};
use crate::instances::{self, Target, set_codex_mode};
use crate::setup::{downloaded, failure};
use crate::sign_in::{callback, setup_flag};

const ANY_ACCOUNT: &str = "chatgpt";
const OTHER_ACCOUNT: &str = "chatgpt-change-account";
const USAGE: &str = "https://chatgpt.com/#settings/Usage";

/// Which saved account the "Change account" dialog has selected.
#[derive(Default)]
pub struct Choice(Option<String>);

fn picker_key(target: &Target) -> String {
    target.key("chatgpt-accounts")
}

pub fn view(app: &App, target: &Target, provider: Option<&ServerProvider>) -> Vec<El> {
    let title = t!(app, "ChatGPT account");
    let Some(provider) = provider.filter(|p| setup_flag(p, "canAuthenticate").is_some()) else {
        let row = SettingsRow::new(target.key("chatgpt"), title);
        return vec![row.description(t!(app, "Preparing sign-in.")).build(app)];
    };
    let none = Account::default();
    let account = accounts::account(app, target).unwrap_or(&none);
    if account.auth.as_ref().is_some_and(|auth| {
        matches!(
            auth.interaction,
            Some(accounts::Interaction::Unknown | accounts::Interaction::PlaintextStorage { .. })
        )
    }) {
        return vec![crate::sign_in::view(app, target, provider)];
    }
    let state = State::new(provider, account);
    picker(app, target, account, &state);

    let mut row_now = SettingsRow::new(target.key("chatgpt"), title).control(
        row().gap(6.0).items_center().flex_wrap().children(controls(app, target, account, &state)),
    );
    row_now = match state.address(provider) {
        Some(address) => {
            let words =
                text(t!(app, "Signed in as")).font(font::SMALL).color(app.colors.text_muted);
            row_now.status(row().gap(4.0).items_center().child(words).child(email(app, address)))
        }
        None => row_now.description(state.description(app, account)),
    };
    let mut rows = vec![row_now.build(app)];
    if state.signed_in && !state.active {
        let usage = Button::new(t!(app, "Manage usage"))
            .key(target.key("usage"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .trail(Icon::ExternalLink)
            .on_press(|app, tx| open_link(app, tx, USAGE));
        rows.push(row().w_full().px(16.0).py(4.0).justify_end().child(usage.build(app)));
    }
    if let Some(message) = state.sign_out_warning(account) {
        let line = text(message).font(font::SMALL).color(app.colors.text_muted).wrap();
        rows.push(col().px(16.0).py(8.0).child(line));
    }
    if state.phase == "waiting" && account.auth.as_ref().is_some_and(|auth| auth.url().is_some()) {
        rows.push(help(app, target, account));
    }
    let install = account.install.as_ref().filter(|install| install.phase == "failed");
    let lost = "Could not read Codex setup status. Reconnect and try again.";
    let error = account
        .error
        .clone()
        .or_else(|| install.and_then(|install| install.message.clone()))
        .or_else(|| account.lost.then(|| t!(app, lost)));
    rows.extend(error.map(|error| failure(app, error)));
    rows
}

struct State<'a> {
    phase: &'a str,
    /// A sign-in is under way.
    active: bool,
    installing: bool,
    signed_in: bool,
    can_install: bool,
    /// Accounts that signed in here before.
    saved: Vec<&'a accounts::Method>,
}

impl<'a> State<'a> {
    fn new(provider: &ServerProvider, account: &'a Account) -> Self {
        let auth = account.auth.as_ref();
        let methods = auth.and_then(|auth| auth.methods.as_deref()).unwrap_or_default();
        let is_saved = |method: &&accounts::Method| method.id.starts_with("chatgpt-profile:");
        Self {
            phase: auth.map_or("", |auth| &auth.phase),
            active: auth.is_some_and(Auth::is_active),
            installing: account.install.as_ref().is_some_and(Install::is_active),
            signed_in: provider.auth.status == AuthStatus::Authenticated,
            can_install: setup_flag(provider, "canInstall") == Some(true),
            saved: methods.iter().filter(is_saved).collect(),
        }
    }

    fn address<'p>(&self, provider: &'p ServerProvider) -> Option<&'p str> {
        let settled = !self.active && !self.installing && self.phase != "failed";
        let address = provider.auth.email.as_deref().map(str::trim)?;
        (settled && self.signed_in && !address.is_empty()).then_some(address)
    }

    fn description(&self, app: &App, account: &Account) -> String {
        let auth = account.auth.as_ref();
        if let Some(install) = account.install.as_ref().filter(|_| self.installing) {
            return match install.phase.as_str() {
                "downloading" => downloaded(app, install),
                "extracting" => t!(app, "Installing Codex."),
                _ => t!(app, "Checking Codex."),
            };
        }
        if self.phase == "verifying" {
            return t!(app, "Finishing sign-in...");
        }
        if self.active || self.phase == "failed" || self.phase == "cancelled" {
            let message = auth.and_then(|auth| auth.message.clone());
            return message.unwrap_or_else(|| t!(app, "Finish signing in in your browser."));
        }
        if self.signed_in {
            return t!(app, "Signed in with ChatGPT.");
        }
        let saved = self.saved.first().and_then(|method| method.account_email.clone());
        saved.unwrap_or_else(|| t!(app, "Use your ChatGPT subscription."))
    }

    fn sign_out_warning(&self, account: &Account) -> Option<String> {
        let message = account.auth.as_ref()?.message.as_ref()?;
        let warns = self.phase == "idle" && message.starts_with("Signed out locally.");
        warns.then(|| message.clone())
    }
}

fn set_up(app: &mut App, tx: &mut Tx, target: &Target, method: &str) {
    let install = accounts::account(app, target).and_then(|account| account.install.as_ref());
    let ready = install.is_some_and(|install| {
        install.installed_version.is_some()
            && (install.source.as_deref() == Some("local") || !install.has_update())
    });
    if ready {
        accounts::sign_in(app, tx, target, Some(method), true);
    } else {
        accounts::install_and_sign_in(app, target, method);
    }
}

/// Starts connecting as soon as the server has said what is installed.
pub fn begin(app: &mut App, tx: &mut Tx, target: &Target) {
    set_up(app, tx, target, ANY_ACCOUNT);
}

fn controls(app: &App, target: &Target, account: &Account, state: &State) -> Vec<El> {
    let busy = account.pending || account.lost;
    let button = |part: &str, label: &str, run: fn(&mut App, &mut Tx, &Target)| {
        let to = target.clone();
        Button::new(t!(app, label))
            .key(target.key(part))
            .size(ButtonSize::Sm)
            .disabled(busy)
            .on_press(move |app, tx| run(app, tx, &to))
    };
    let mut buttons = Vec::new();
    if state.active {
        let label = match state.phase {
            "waiting" => "Open sign-in page",
            "verifying" => "Finishing sign-in...",
            _ => "Signing in...",
        };
        let has_page = account.auth.as_ref().is_some_and(|auth| auth.url().is_some());
        buttons.push(
            button("open-page", label, accounts::open_browser)
                .disabled(busy || state.phase != "waiting" || !has_page),
        );
        if state.phase != "verifying" {
            let cancel = |app: &mut App, _: &mut Tx, to: &Target| accounts::cancel_sign_in(app, to);
            buttons.push(button("cancel", "Cancel", cancel).ghost());
        }
    } else if state.installing {
        let cancel = |app: &mut App, _: &mut Tx, to: &Target| accounts::cancel_install(app, to);
        buttons.push(button("cancel-install", "Cancel", cancel).ghost());
    } else if state.signed_in {
        let install = account.install.as_ref();
        if install.is_some_and(|i| i.has_update() && i.source.as_deref() != Some("local")) {
            let update = |app: &mut App, _: &mut Tx, to: &Target| accounts::install(app, to);
            buttons.push(button("update-codex", "Update Codex", update));
        }
        buttons.push(button("change", "Change account", open_picker));
        let leave = |app: &mut App, _: &mut Tx, to: &Target| accounts::sign_out(app, to);
        buttons.push(button("disconnect", "Disconnect", leave).ghost());
    } else {
        let installed = account.install.as_ref().is_some_and(|i| i.installed_version.is_some());
        let known = account.install.is_some() && account.auth.is_some();
        let can_start = known && (installed || state.can_install);
        let connect = if account.pending {
            button("connect", "Setting up...", begin)
        } else if state.saved.is_empty() {
            button("connect", "Continue with ChatGPT", begin)
        } else {
            button("connect", "Reconnect account", open_picker)
        };
        buttons.push(connect.primary().disabled(busy || !can_start));
        if !state.saved.is_empty() {
            let other =
                |app: &mut App, tx: &mut Tx, to: &Target| set_up(app, tx, to, OTHER_ACCOUNT);
            buttons.push(
                button("other", "Use a different account", other)
                    .ghost()
                    .disabled(busy || !can_start),
            );
        }
        let existing = |app: &mut App, tx: &mut Tx, to: &Target| {
            instances::edit(app, tx, to, |instance| set_codex_mode(instance, "existing"));
        };
        buttons.push(button("existing", "Use existing CLI", existing).ghost());
    }
    buttons.into_iter().map(|button| button.build(app)).collect()
}

fn help(app: &App, target: &Target, account: &Account) -> El {
    let c = &app.colors;
    let key = target.key("sign-in-help");
    let is_open = fields::is_open(app, &key);
    let flip = key.clone();
    let header = row()
        .key(key.clone())
        .gap(4.0)
        .items_center()
        .focusable(true)
        .focus_ring(1.5, 2.0, c.focus)
        .radius(4.0)
        .role("button")
        .expanded(is_open)
        .child(text(t!(app, "Having trouble signing in?")).font(font::SMALL).color(c.text_muted))
        .child(disclosure_chevron(app, is_open, 12.0))
        .on_press(move |app: &mut App, _: &mut Tx| fields::toggle(app, &flip));
    let words =
        "If sign-in doesn't return to T3 Code, paste the URL from the final localhost page.";
    let placeholder = Some(t!(app, "Paste the URL from the sign-in tab"));
    let paste =
        callback(app, target, account, t!(app, words), placeholder, true, t!(app, "Connect"));
    let to = target.clone();
    let browser = Button::new(t!(app, "Try sign-in in your browser"))
        .key(target.key("sign-in-again"))
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .trail(Icon::ExternalLink)
        .on_press(move |app, tx| accounts::open_browser(app, tx, &to));
    let content =
        col().w_full().pt(8.0).gap(8.0).items_start().child(paste).child(browser.build(app));
    let content = motion::expand(format!("{key}-content"), is_open, content);
    col().w_full().px(16.0).py(10.0).items_start().child(header).child(content)
}

fn open_picker(app: &mut App, tx: &mut Tx, target: &Target) {
    app.get_mut::<Choice>().0 = None;
    open(app, tx, &picker_key(target));
}

fn picker(app: &App, target: &Target, account: &Account, state: &State) {
    let key = picker_key(target);
    let first = state.saved.first().map_or(OTHER_ACCOUNT, |method| &method.id);
    let chosen = app.get::<Choice>().0.as_deref().unwrap_or(first).to_owned();
    Dialog::new(key.clone(), t!(app, "Reconnect ChatGPT"))
        .description(t!(app, "On OpenAI, sign in with the account you choose here."))
        .width(440.0)
        .build(app, |dialog| {
            let other = t!(app, "Use a different account");
            let names = state.saved.iter().map(|method| {
                let name = method.account_email.as_deref().unwrap_or(&method.name);
                (method.id.as_str(), name)
            });
            let names: Vec<(&str, &str)> = names.chain([(OTHER_ACCOUNT, other.as_str())]).collect();
            let list = radio_group(
                app,
                target.key("chatgpt-choice"),
                t!(app, "Account"),
                &names,
                &chosen,
                |app, id, _| app.get_mut::<Choice>().0 = Some(id.to_owned()),
            );
            let removable =
                state.saved.iter().any(|method| method.id == chosen && method.can_remove);
            let remove = removable.then(|| {
                let (to, id) = (target.clone(), chosen.clone());
                Button::new(t!(app, "Remove connection"))
                    .key(target.key("remove-connection"))
                    .size(ButtonSize::Sm)
                    .kind(ButtonKind::GhostDanger)
                    .disabled(account.pending)
                    .on_press(move |app, _| {
                        app.get_mut::<Choice>().0 = None;
                        accounts::remove_method(app, &to, &id);
                    })
                    .build(app)
            });
            let error = account.error.clone().map(|error| fields::error_line(app, error));
            let (to, id) = (target.clone(), chosen.clone());
            let go = Button::new(t!(app, "Continue with ChatGPT"))
                .key(target.key("chatgpt-continue"))
                .primary()
                .disabled(account.pending || state.active || state.installing)
                .on_press(move |app, tx| {
                    close(app, tx, &picker_key(&to));
                    set_up(app, tx, &to, &id);
                });
            let content =
                col().w_full().gap(12.0).items_start().child(list).children(remove).children(error);
            dialog.child(content).action(go)
        });
}

/// Where a Codex the server manages lives. Nothing here can be changed.
pub fn runtime_rows(app: &App, target: &Target, provider: Option<&ServerProvider>) -> Vec<El> {
    let install = accounts::account(app, target).and_then(|account| account.install.as_ref());
    let paths = provider.and_then(|provider| provider.rest.get("runtimePaths"));
    let path = |name: &str| paths.and_then(|paths| paths.get(name)?.as_str()).unwrap_or_default();
    let shadow = path("shadowHomePath");
    let shadow_words = if shadow.is_empty() {
        "Uses the shared config folder."
    } else {
        "Separate sign-in for a second account."
    };
    let unused = if paths.is_some() { "Not used" } else { "Unavailable" };
    let binary = install.and_then(|install| install.executable_path.as_deref()).unwrap_or_default();
    let rows = [
        ("binary", "Command", "Selected by T3 Code.", binary, "Not installed"),
        (
            "home",
            "Config folder",
            "Shared Codex config, sessions, and state.",
            path("homePath"),
            "Unavailable",
        ),
        ("shadow", "Account folder", shadow_words, shadow, unused),
    ];
    let row = |(key, title, words, value, missing): (&str, &str, &str, &str, &str)| {
        let shown = rune::TextEdit::new(value);
        let field = input(&shown, t!(app, title), FieldSize::Md)
            .placeholder(t!(app, missing))
            .disabled(true)
            .build(&app.kit);
        let field = rune::el().w(320.0).max_w_full().child(field);
        let field = if value.is_empty() { field } else { field.help(value) };
        SettingsRow::new(target.key(&format!("codex-{key}")), t!(app, title))
            .description(t!(app, words))
            .control(field)
            .build(app)
    };
    rows.into_iter().map(row).collect()
}
