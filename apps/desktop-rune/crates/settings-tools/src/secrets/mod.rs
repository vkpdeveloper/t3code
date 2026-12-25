//! Settings, Secrets: the password managers a server may read secrets from.

mod field;
mod logic;

use rune::{Cx, El, TextEdit, Tx, col, row};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, Slot};
use t3_prefs::server;
use t3_ui::{
    Brand, Button, ButtonKind, ButtonSize, Confirm, Dialog, FieldSize, Icon, SettingsRow,
    SettingsSection, brand, close, confirm, icon, input, is_open, labelled, open,
};

use crate::common::{Item, hidden, muted, page, problem, save_settings, string, t};
use crate::scope;
pub use field::{SecretField, secret_field};
use logic::{ONE_PASSWORD, account_problem, new_id, uses};

const PAGE: &str = "secrets";
const DIALOG: &str = "secret-provider";

struct Draft {
    environment: EnvironmentId,
    /// The provider being edited, `None` for a new one.
    id: Option<String>,
    name: TextEdit,
    account: TextEdit,
    tried: bool,
    saving: bool,
    failure: Option<String>,
}

#[derive(Default)]
struct Secrets {
    draft: Option<Draft>,
}

fn draft(app: &mut App) -> Option<&mut Draft> {
    app.get_mut::<Secrets>().draft.as_mut()
}

pub fn register(app: &mut App) {
    app.insert(Secrets::default());
    app.fill(Slot::Settings(PAGE), view);
}

fn begin(app: &mut App, tx: &mut Tx, environment: EnvironmentId, id: Option<String>) {
    let providers = &server::settings(app, &environment).secret_providers;
    let saved = id.as_ref().and_then(|id| providers.get(id)).cloned().unwrap_or_default();
    app.get_mut::<Secrets>().draft = Some(Draft {
        environment,
        id,
        name: TextEdit::new(string(&saved, "label")),
        account: TextEdit::new(string(&saved["config"], "account")),
        tried: false,
        saving: false,
        failure: None,
    });
    open(app, tx, DIALOG);
}

fn end(app: &mut App, tx: &mut Tx) {
    close(app, tx, DIALOG);
    app.get_mut::<Secrets>().draft = None;
}

fn name_problem(app: &App, draft: &Draft) -> Option<&'static str> {
    let name = draft.name.text.trim();
    if name.is_empty() {
        return Some("Enter a name.");
    }
    let providers = &server::settings(app, &draft.environment).secret_providers;
    let taken = draft.id.is_none() && new_id(name, |id| providers.contains_key(id)).is_none();
    taken.then_some("A secret provider with this name exists.")
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(form) = &app.get::<Secrets>().draft else { return };
    let (name, account) = (form.name.text.trim(), form.account.text.trim());
    let wrong = name_problem(app, form).or_else(|| account_problem(account)).is_some();
    let providers = &server::settings(app, &form.environment).secret_providers;
    let id = form.id.clone().or_else(|| new_id(name, |id| providers.contains_key(id)));
    let provider = json!({"kind": ONE_PASSWORD, "label": name, "config": {"account": account}});
    let (environment, saving) = (form.environment.clone(), form.saving);
    let Some(form) = draft(app) else { return };
    form.tried = true;
    tx.animated();
    let Some(id) = id.filter(|_| !wrong && !saving) else { return };
    form.saving = true;
    form.failure = None;
    let patch = json!({"secretProviders": {id: provider}});
    save_settings(app, &environment, patch, Vec::new(), |app, tx, done| {
        match done {
            Ok(()) if draft(app).is_some_and(|form| form.saving) => end(app, tx),
            Ok(()) => {}
            Err(why) => {
                if let Some(form) = draft(app) {
                    form.saving = false;
                    form.failure = Some(why);
                }
            }
        }
        tx.animated();
    });
}

fn dialog(app: &App) {
    let Some(form) = app.get::<Secrets>().draft.as_ref().filter(|_| is_open(app, DIALOG)) else {
        return;
    };
    let environment = scope::environment_label(app, &form.environment);
    let title = match &form.id {
        Some(id) => {
            let saved = server::settings(app, &form.environment).secret_providers.get(id);
            let label = saved.map(|saved| string(saved, "label")).unwrap_or_default();
            t(app, "Edit {label}", &[("label", &label)])
        }
        None => t(app, "Add a 1Password provider", &[]),
    };
    let about = "Provider variables on {environment} can read values from it by name. Values are \
                 read with the op CLI on that server when a provider starts.";
    let name_error = name_problem(app, form).filter(|_| form.tried).map(|line| t(app, line, &[]));
    let account_error = account_problem(form.account.text.trim()).filter(|_| form.tried);
    let account_error = account_error.map(|line| t(app, line, &[]));
    let name_label = t(app, "Name", &[]);
    let name = input(&form.name, name_label.clone(), FieldSize::Md)
        .placeholder("Personal")
        .max_len(64)
        .autofocus()
        .invalid(name_error.is_some())
        .on_edit_opt(|app: &mut App| draft(app).map(|form| &mut form.name))
        .on_submit(submit)
        .build(&app.kit)
        .key("secret-provider-name");
    let account_label = t(app, "Account", &[]);
    let account = input(&form.account, account_label.clone(), FieldSize::Md)
        .placeholder("my.1password.com")
        .max_len(253)
        .invalid(account_error.is_some())
        .on_edit_opt(|app: &mut App| draft(app).map(|form| &mut form.account))
        .on_submit(submit)
        .build(&app.kit)
        .key("secret-provider-account");
    let help = "The account shorthand, sign-in address without https://, or ID that op account \
                list shows.";
    let content = col()
        .w_full()
        .gap(16.0)
        .child(labelled(app, name_label, name, name_error.as_deref()))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(labelled(app, account_label, account, account_error.as_deref()))
                .child(muted(app, t(app, help, &[]))),
        )
        .children(form.failure.as_ref().map(|why| problem(app, why)));
    let save = match (form.saving, &form.id) {
        (true, _) => "Saving\u{2026}",
        (_, Some(_)) => "Save changes",
        (_, None) => "Add provider",
    };
    let cancel = Button::new(t(app, "Cancel", &[])).key("secret-provider-cancel").on_press(end);
    let save = Button::new(t(app, save, &[]))
        .key("secret-provider-save")
        .primary()
        .disabled(form.saving)
        .on_press(submit);
    Dialog::new(DIALOG, title)
        .description(t(app, about, &[("environment", &environment)]))
        .child(content)
        .action(cancel)
        .action(save)
        .on_close(|app: &mut App, _: &mut Tx| app.get_mut::<Secrets>().draft = None)
        .build(app, |dialog| dialog);
}

fn ask_to_remove(app: &mut App, tx: &mut Tx, environment: EnvironmentId, id: String, label: &str) {
    let uses = uses(server::settings(app, &environment), &id);
    let named = [("label", label)];
    let body = if uses.is_empty() {
        t(app, "Nothing reads from {label}. The secrets themselves are untouched.", &named)
    } else {
        let line =
            "These read from {label} and will be unset. The secrets themselves are untouched.";
        let uses: String = uses.iter().map(|it| format!("\n\u{2022} {it}")).collect();
        format!("{}\n{uses}", t(app, line, &named))
    };
    let question = Confirm::new(t(app, "Remove {label}?", &named))
        .body(body)
        .action(t(app, "Remove provider", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            let patch = json!({id.clone(): null});
            let patch = Map::from_iter([("secretProviders".to_owned(), patch)]);
            server::patch(app, tx, &environment, patch);
        });
    confirm(app, tx, question);
}

fn provider_row(
    app: &App,
    environment: &EnvironmentId,
    id: &str,
    value: &Value,
    locked: bool,
) -> El {
    let known = value["kind"] == ONE_PASSWORD;
    let label = string(value, "label");
    let edit = known.then(|| {
        let (environment, id) = (environment.clone(), id.to_owned());
        Button::new(t(app, "Edit", &[]))
            .key(format!("edit-{id}"))
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| begin(app, tx, environment.clone(), Some(id.clone())))
            .build(app)
    });
    let remove = {
        let (environment, id, label) = (environment.clone(), id.to_owned(), label.clone());
        Button::new(t(app, "Remove", &[]))
            .key(format!("remove-{id}"))
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| {
                ask_to_remove(app, tx, environment.clone(), id.clone(), &label);
            })
            .build(app)
    };
    let about = if known {
        row().gap(4.0).min_w(0.0).items_center().child(muted(app, "1Password \u{b7}")).child(
            hidden(
                app,
                &format!("account-{id}"),
                &string(&value["config"], "account"),
                "Click to reveal account",
                "Click to hide account",
            ),
        )
    } else {
        let kind = string(value, "kind");
        muted(app, t(app, "Unsupported provider ({kind})", &[("kind", &kind)]))
    };
    let mark = match known {
        true => brand(app, Brand::OnePassword, 18.0),
        false => icon(Icon::KeyRound, 16.0).color(app.colors.text_muted),
    };
    let control = (!locked).then(|| row().gap(4.0).items_center().children(edit).child(remove));
    let key = format!("secret-provider-{id}");
    Item { key, mark, dot: None, title: label, after: Vec::new(), about, control }.build(app)
}

fn section(app: &App) -> El {
    let title = t(app, "Secret providers", &[]);
    let note = |app: &App, line: String| row().w_full().px(16.0).py(12.0).child(muted(app, line));
    let Some(environment) = scope::environment(app) else {
        let line = "Connect an environment to manage the secret providers its provider variables \
                    read from.";
        return SettingsSection::new(title).row(note(app, t(app, line, &[]))).build(app);
    };
    let Some(config) = server::config(app, &environment) else {
        return SettingsSection::new(title)
            .row(note(app, t(app, "Loading\u{2026}", &[])))
            .build(app);
    };
    if config.get("secretProviderSettings") != Some(&Value::Bool(true)) {
        let label = scope::environment_label(app, &environment);
        let line = "Update T3 Code on {label} to manage its secret providers.";
        let line = t(app, line, &[("label", &label)]);
        return SettingsSection::new(title).row(note(app, line)).build(app);
    }
    let locked = scope::project(app).is_some();
    let providers = &server::settings(app, &environment).secret_providers;
    let mut section = SettingsSection::new(title);
    if locked {
        let line = "Environment-wide setting. Select All projects to change it.";
        section = section.row(note(app, t(app, line, &[])));
    } else {
        let environment = environment.clone();
        let add = Button::new(t(app, "Add provider", &[]))
            .key("add-secret-provider")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::Plus)
            .on_press(move |app, tx| begin(app, tx, environment.clone(), None));
        section = section.action(add.build(app));
    }
    if providers.is_empty() {
        let line = "Add a 1Password account, then pick it as the source of a provider variable.";
        let empty =
            SettingsRow::new("no-secret-providers", t(app, "No secret providers configured.", &[]))
                .description(t(app, line, &[]));
        return section.row(empty.build(app)).build(app);
    }
    let rows =
        providers.iter().map(|(id, value)| provider_row(app, &environment, id, value, locked));
    section.rows(rows).build(app)
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    dialog(app);
    page("secrets-page", [("providers", section(app))], |_, _| {})
}
