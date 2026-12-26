//! The account row: signing in and out, and whatever the provider asks for on the way.

use rune::{El, ScrollSpec, Tx, col, row, text};
use t3_core::App;
use t3_prefs::server::{AuthStatus, ServerProvider};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, FieldSize, Icon, Select, SettingsRow, confirm, font,
    input, labelled, open_link,
};

use crate::accounts::{self, Account, Auth, Interaction, account_mut};
use crate::catalog::{ACP_REGISTRY, COPILOT, find};
use crate::fields::{self, email, error_line};
use crate::instances::{Target, driver_label};
use crate::page::environment_label;

pub fn can_manage(provider: &ServerProvider) -> bool {
    setup_flag(provider, "canAuthenticate") == Some(true)
        || provider.auth.rest.get("canLogout").is_some_and(|v| v == true)
        || (provider.driver == ACP_REGISTRY && provider.installed)
}

pub fn setup_flag(provider: &ServerProvider, name: &str) -> Option<bool> {
    provider.rest.get("setup")?.get(name)?.as_bool()
}

fn signed_in(provider: &ServerProvider, auth: Option<&Auth>) -> bool {
    match provider.auth.status {
        AuthStatus::Authenticated => true,
        AuthStatus::Unknown => auth.is_some_and(|auth| auth.phase == "succeeded"),
        AuthStatus::Unauthenticated => false,
    }
}

pub fn view(app: &App, target: &Target, provider: &ServerProvider) -> El {
    let c = &app.colors;
    let none = Account::default();
    let account = accounts::account(app, target).unwrap_or(&none);
    let auth = account.auth.as_ref();
    let active = auth.is_some_and(Auth::is_active);
    let signed_in = signed_in(provider, auth);
    let is_acp = provider.driver == ACP_REGISTRY;
    let methods = auth.and_then(|auth| auth.methods.as_deref());
    let discovering = is_acp && !active && !signed_in && !account.lost && methods.is_none();
    let external = !active
        && !signed_in
        && (setup_flag(provider, "canAuthenticate") == Some(false)
            || (is_acp && methods.is_some_and(<[_]>::is_empty)));
    let by_key = provider.driver == "antigravity"
        && matches!(provider.auth.kind.as_deref(), Some("gemini-api-key" | "agent-platform"));

    let says = Words { active, signed_in, discovering, external, by_key };
    let borrowed = provider.driver == COPILOT
        && provider.auth.status == AuthStatus::Authenticated
        && !active
        && provider.auth.rest.get("canLogout").is_some_and(|v| v == false)
        && setup_flag(provider, "canAuthenticate") != Some(false);
    let mut setting = SettingsRow::new(target.key("account"), t!(app, "Account"));
    let address = provider.auth.email.as_deref().map(str::trim).filter(|email| !email.is_empty());
    let failure = auth.filter(|auth| auth.phase == "failed").and_then(|auth| auth.message.clone());
    let borrowed = borrowed.then(|| {
        t!(
            app,
            "Copilot is using your GitHub CLI login, so you can't sign out here. Use Switch account to give Copilot its own login."
        )
    });
    let failure = failure.or(borrowed);
    let failure = failure.map(|why| text(why).font(font::SMALL).color(c.text_muted).wrap());
    if let Some(address) = address.filter(|_| signed_in && !active) {
        let words = text(t!(app, "Signed in as")).font(font::SMALL).color(c.text_muted);
        let line = row().gap(4.0).items_center().child(words).child(email(app, address));
        setting = setting.status(col().gap(2.0).child(line).children(failure));
    } else {
        setting = setting.description(says.description(app, provider, auth));
        if let Some(failure) = failure {
            setting = setting.status(failure);
        }
    }
    let disabled = account.pending || account.lost || discovering;
    let controls = controls(app, target, provider, account, &says, disabled);
    setting =
        setting.control(row().max_w_full().gap(6.0).items_center().flex_wrap().children(controls));
    match below(app, target, provider, account, disabled) {
        Some(below) => setting.below(below).build(app),
        None => setting.build(app),
    }
}

struct Words {
    active: bool,
    signed_in: bool,
    discovering: bool,
    /// Signing in happens outside the app.
    external: bool,
    /// The provider takes a key from its settings, so there is nobody to sign in.
    by_key: bool,
}

impl Words {
    fn description(&self, app: &App, provider: &ServerProvider, auth: Option<&Auth>) -> String {
        if let Some(auth) = auth.filter(|_| self.active) {
            let said = auth.message.clone();
            if matches!(auth.interaction, Some(Interaction::Unknown)) {
                return t!(
                    app,
                    "This sign-in step needs a newer version of T3 Code. Update the app and try again."
                );
            }
            if auth.phase == "starting" && auth.interaction.is_none() {
                let words = if self.by_key { "Connecting…" } else { "Starting sign-in…" };
                return said.unwrap_or_else(|| t!(app, words));
            }
            if let Some(said) = said.filter(|_| auth.interaction.is_none()) {
                return said;
            }
            let words = match (&auth.interaction, auth.phase.as_str()) {
                (_, "verifying") if self.by_key => "Checking credentials and loading models…",
                (_, "verifying") => "Checking your account…",
                (Some(Interaction::Terminal { .. }), _) => {
                    "Complete sign-in in the terminal below."
                }
                (Some(Interaction::Credentials { .. }), _) => "Enter your credentials below.",
                (Some(Interaction::PlaintextStorage { .. }), _) => {
                    "Choose how to save your sign-in."
                }
                _ => "Finish signing in in your browser.",
            };
            return t!(app, words);
        }
        let name = provider_name(provider);
        if self.signed_in {
            t!(app, "Signed in.")
        } else if !provider.enabled {
            t!(app, "Turn on {provider} to sign in.", provider = name)
        } else if self.discovering {
            t!(app, "Checking how to sign in…")
        } else if self.external {
            t!(app, "If {provider} needs an account, sign in outside T3 Code.", provider = name)
        } else if !provider.installed {
            t!(app, "Install {provider} to sign in.", provider = name)
        } else if self.by_key {
            t!(app, "Not connected.")
        } else if provider.auth.status == AuthStatus::Unknown {
            t!(app, "T3 Code can't tell whether you're signed in.")
        } else {
            t!(app, "Sign in to use it here.")
        }
    }

    fn start(&self, app: &App, auth: Option<&Auth>) -> String {
        let again = auth.is_some_and(|auth| auth.phase == "failed" || auth.phase == "cancelled");
        t!(
            app,
            match (self.signed_in, again, self.by_key) {
                (true, ..) => "Switch account",
                (_, true, true) => "Retry connection",
                (_, true, false) => "Retry sign-in",
                (_, false, true) => "Connect",
                _ => "Sign in",
            }
        )
    }
}

fn controls(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    account: &Account,
    says: &Words,
    disabled: bool,
) -> Vec<El> {
    let auth = account.auth.as_ref();
    let methods = auth.and_then(|auth| auth.methods.as_deref()).unwrap_or_default();
    let chosen = methods.iter().find(|method| method.id == account.method);
    let button = |part: &str, label: String| {
        Button::new(label).key(target.key(part)).size(ButtonSize::Sm).disabled(disabled)
    };
    let mut controls = Vec::new();
    if !says.active && methods.len() > 1 {
        let to = target.clone();
        let select = Select::new(target.key("method"), t!(app, "Sign-in method"))
            .option("", t!(app, "Provider default"))
            .current(chosen.map_or("", |method| &method.id))
            .size(FieldSize::Sm)
            .width(176.0)
            .disabled(disabled)
            .on_change(move |app, id, _| account_mut(app, &to).method = id.to_owned());
        let select =
            methods.iter().fold(select, |select, method| select.option(&method.id, &method.name));
        controls.push(select.build(app));
    }
    if auth.is_some_and(|auth| auth.url().is_some()) {
        let (open, link) = (target.clone(), target.clone());
        let copied = t3_ui::is_copied(app, &target.key("copy-link"));
        let mark = if copied { Icon::Check } else { Icon::Copy };
        let copy = t!(app, "Copy sign-in link");
        controls.push(
            button("open-browser", t!(app, "Open browser"))
                .on_press(move |app, tx| accounts::open_browser(app, tx, &open))
                .build(app),
        );
        controls.push(
            Button::icon(mark, copy.clone())
                .key(target.key("copy-link"))
                .size(ButtonSize::Sm)
                .tooltip(copy)
                .disabled(disabled)
                .on_press(move |app, tx| accounts::copy_link(app, tx, &link))
                .build(app),
        );
    }
    let docs = provider.rest.get("setup").and_then(|setup| setup.get("documentationUrl")?.as_str());
    if let Some(docs) = docs.filter(|_| says.external) {
        let docs = docs.to_owned();
        controls.push(
            button("docs", t!(app, "Open docs"))
                .on_press(move |app, tx| open_link(app, tx, &docs))
                .build(app),
        );
    } else if says.active && auth.is_some_and(|auth| auth.flow_id.is_some()) {
        let to = target.clone();
        controls.push(
            button("cancel", t!(app, "Cancel"))
                .kind(ButtonKind::GhostMuted)
                .on_press(move |app, _| accounts::cancel_sign_in(app, &to))
                .build(app),
        );
    } else if !says.active
        && !says.external
        && setup_flag(provider, "canAuthenticate") != Some(false)
    {
        let (to, method) = (target.clone(), chosen.map(|method| method.id.clone()));
        let ready = provider.enabled && provider.installed && auth.is_some();
        controls.push(
            button("sign-in", says.start(app, auth))
                .disabled(disabled || !ready)
                .on_press(move |app, tx| accounts::sign_in(app, tx, &to, method.as_deref(), false))
                .build(app),
        );
    }
    if !says.active
        && let Some(field) = find(&provider.driver).and_then(|driver| driver.environment.first())
    {
        let key = target.key(field.name);
        let stored = crate::instances::row(app, target).is_some_and(|row| {
            crate::secret::is_stored(&crate::variables::stored(&row, field.name))
        });
        if !stored {
            let label = if fields::is_open(app, &key) {
                "Cancel"
            } else if provider.driver == COPILOT {
                "Use GitHub token"
            } else {
                "Use API key"
            };
            controls.push(
                button("use-key", t!(app, label))
                    .ghost()
                    .on_press(move |app, tx| {
                        fields::toggle(app, &key);
                        tx.animated();
                    })
                    .build(app),
            );
        }
    }
    if !says.active && says.signed_in && can_sign_out(provider) {
        let (to, name) = (target.clone(), provider_name(provider));
        let is_copilot = provider.driver == COPILOT;
        controls.push(
            button("sign-out", t!(app, "Sign out"))
                .ghost()
                .disabled(disabled || auth.is_none())
                .on_press(move |app, tx| ask_sign_out(app, tx, &to, &name, is_copilot))
                .build(app),
        );
    }
    controls
}

fn can_sign_out(provider: &ServerProvider) -> bool {
    let said = provider.auth.rest.get("canLogout").and_then(|value| value.as_bool());
    said.or(setup_flag(provider, "canAuthenticate")).unwrap_or(false)
}

fn provider_name(provider: &ServerProvider) -> String {
    provider.display_name.clone().unwrap_or_else(|| driver_label(&provider.driver).to_owned())
}

fn ask_sign_out(app: &mut App, tx: &mut Tx, target: &Target, name: &str, is_copilot: bool) {
    let environment = environment_label(app, &target.env);
    let title = t!(
        app,
        "Sign out of {provider} on {environment}?",
        provider = name,
        environment = environment.as_str()
    );
    let mut body =
        t!(app, "This stops running threads that share this sign-in. Thread history is kept.");
    if is_copilot {
        let also = "This also signs out Copilot in the terminal and every other GitHub Copilot provider that uses this login on {environment}.";
        body = format!("{body} {}", t!(app, also, environment = environment));
    }
    let to = target.clone();
    let question = Confirm::new(title)
        .body(body)
        .action(t!(app, "Sign out"))
        .on_confirm(move |app, _| accounts::sign_out(app, &to));
    confirm(app, tx, question);
}

fn below(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    account: &Account,
    disabled: bool,
) -> Option<El> {
    let c = &app.colors;
    let auth = account.auth.as_ref();
    let mut parts = Vec::new();
    match auth.and_then(|auth| auth.interaction.as_ref()) {
        Some(Interaction::DeviceCode { user_code, .. }) => parts.push(
            text(t!(app, "Enter code {code} in your browser.", code = user_code))
                .font(font::BODY)
                .color(c.text)
                .wrap()
                .selectable(true),
        ),
        Some(Interaction::Terminal { output, .. }) => {
            parts.push(terminal(app, target, account, output));
        }
        Some(Interaction::Credentials { fields, .. }) => {
            let empty = rune::TextEdit::default();
            let fields: Vec<El> = fields
                .iter()
                .map(|field| {
                    let edit = account.credentials.get(&field.name).unwrap_or(&empty);
                    let (to, name) = (target.clone(), field.name.clone());
                    let input = input(edit, field.label.clone(), FieldSize::Md)
                        .disabled(disabled)
                        .on_edit(move |app: &mut App| {
                            account_mut(app, &to).credentials.entry(name.clone()).or_default()
                        });
                    let to = target.clone();
                    let input = input.on_submit(move |app: &mut App, _: &mut Tx| {
                        accounts::send_credentials(app, &to);
                    });
                    let input = if field.secret { input.secure() } else { input };
                    let key = target.key(&format!("credential-{}", field.name));
                    labelled(app, field.label.clone(), input.build(&app.kit).key(key), None)
                })
                .collect();
            let to = target.clone();
            let send = Button::new(t!(app, "Connect"))
                .key(target.key("credentials-send"))
                .size(ButtonSize::Sm)
                .disabled(disabled)
                .on_press(move |app, _| accounts::send_credentials(app, &to));
            parts.push(
                col()
                    .max_w(420.0)
                    .w_full()
                    .gap(10.0)
                    .items_start()
                    .children(fields)
                    .child(send.build(app)),
            );
        }
        Some(Interaction::PlaintextStorage { .. }) => {
            parts.push(plaintext_question(app, target, &provider_name(provider), disabled));
        }
        _ => {}
    }
    if auth.is_some_and(Auth::takes_callback) {
        let is_code = provider.driver == "claudeAgent";
        let label = if is_code {
            t!(app, "Paste the code")
        } else {
            t!(app, "If the final localhost page does not load, paste its full URL here.")
        };
        parts.push(callback(app, target, account, label, None, is_code, t!(app, "Continue")));
    }
    let lost =
        account.lost.then(|| t!(app, "Could not read setup status. Reconnect and try again."));
    if let Some(error) = account.error.clone().or(lost) {
        parts.push(error_line(app, error));
    }
    (!parts.is_empty()).then(|| col().w_full().gap(10.0).children(parts))
}

fn plaintext_question(app: &App, target: &Target, provider: &str, disabled: bool) -> El {
    let environment = environment_label(app, &target.env);
    let question = t!(
        app,
        "{provider} found no system keychain on {environment}. It can save your sign-in in a file there without encryption. Anyone who can read your files could use it.",
        provider = provider,
        environment = environment
    );
    let choice = |part: &str, label: String, allow: bool| {
        let to = target.clone();
        Button::new(label)
            .key(target.key(part))
            .size(ButtonSize::Sm)
            .disabled(disabled)
            .on_press(move |app, _| accounts::allow_plaintext(app, &to, allow))
    };
    let save = choice("plaintext-save", t!(app, "Save without encryption"), true);
    let skip = choice("plaintext-skip", t!(app, "Don't save"), false).kind(ButtonKind::GhostMuted);
    let question = text(question).font(font::BODY).color(app.colors.text_muted).wrap();
    let buttons = row().w_full().gap(8.0).flex_wrap().child(save.build(app)).child(skip.build(app));
    col().w_full().max_w(520.0).gap(10.0).child(question).child(buttons)
}

/// A field for the address (or code) the browser ended on.
pub fn callback(
    app: &App,
    target: &Target,
    account: &Account,
    label: String,
    placeholder: Option<String>,
    masked: bool,
    action: String,
) -> El {
    let (edit, submit, press) = (target.clone(), target.clone(), target.clone());
    let field = input(&account.callback, label.clone(), FieldSize::Md)
        .placeholder(placeholder.unwrap_or_default())
        .disabled(account.pending)
        .on_edit(move |app: &mut App| &mut account_mut(app, &edit).callback)
        .on_submit(move |app: &mut App, _: &mut Tx| accounts::send_callback(app, &submit));
    let field = if masked { field.secure() } else { field };
    let send = Button::new(action)
        .key(target.key("callback-send"))
        .disabled(account.pending || account.callback.text.trim().is_empty())
        .on_press(move |app, _| accounts::send_callback(app, &press));
    let field = field.build(&app.kit).key(target.key("callback")).grow(1.0).w(0.0);
    let line = row().w_full().gap(8.0).items_center().child(field).child(send.build(app));
    let label = text(label).font(font::SMALL).color(app.colors.text_muted).wrap();
    col().w_full().max_w(520.0).gap(6.0).child(label).child(line)
}

/// What the provider's own sign-in prints, with a line to answer it.
fn terminal(app: &App, target: &Target, account: &Account, output: &str) -> El {
    let c = &app.colors;
    let shown = text(plain(output)).font(font::MONO).color(c.text).wrap().selectable(true);
    let screen = col()
        .key(target.key("terminal"))
        .w_full()
        .max_h(240.0)
        .padding(10.0)
        .radius(8.0)
        .fill(c.terminal)
        .border(1.0, c.hairline)
        .scroll(ScrollSpec::default())
        .child(shown);
    let (edit, submit) = (target.clone(), target.clone());
    let answer = input(&account.terminal, t!(app, "Terminal input"), FieldSize::Md)
        .text_style(font::MONO)
        .on_edit(move |app: &mut App| &mut account_mut(app, &edit).terminal)
        .on_submit(move |app: &mut App, _: &mut Tx| accounts::send_to_terminal(app, &submit, None))
        .build(&app.kit)
        .key(target.key("terminal-input"));
    let keys = [
        (Icon::ArrowUp, "Up", "\u{1b}[A"),
        (Icon::ArrowDown, "Down", "\u{1b}[B"),
        (Icon::CornerDownRight, "Return", "\r"),
    ];
    let keys = keys.map(|(mark, name, data)| {
        let to = target.clone();
        Button::icon(mark, t!(app, name))
            .key(target.key(&format!("terminal-{name}")))
            .size(ButtonSize::Sm)
            .on_press(move |app, _| accounts::send_to_terminal(app, &to, Some(data)))
            .build(app)
    });
    let line = row().w_full().gap(4.0).items_center().child(answer.grow(1.0).w(0.0)).children(keys);
    col().w_full().gap(6.0).child(screen).child(line)
}

/// Terminal output without its control codes; a carriage return starts its line over.
fn plain(output: &str) -> String {
    let mut lines = vec![String::new()];
    let mut input = output.chars().peekable();
    while let Some(character) = input.next() {
        let last = lines.len() - 1;
        match character {
            '\u{1b}' => match input.next() {
                Some('[') => while input.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => {
                    while let Some(c) = input.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && input.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => lines.push(String::new()),
            '\r' if input.peek() != Some(&'\n') => lines[last].clear(),
            '\u{8}' => drop(lines[last].pop()),
            c if c.is_control() && c != '\t' => {}
            c => lines[last].push(c),
        }
    }
    lines.join("\n").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::plain;

    #[test]
    fn control_codes_are_dropped() {
        let printed = "\u{1b}[1mSign in\u{1b}[0m\r\nloading 1\rdone\n\u{1b}]8;;https://x\u{7}link\u{1b}]8;;\u{7}\n";
        assert_eq!(plain(printed), "Sign in\ndone\nlink");
    }
}
