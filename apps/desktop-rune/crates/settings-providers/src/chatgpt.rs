//! Adding a ChatGPT account: a Codex of its own that the server downloads and signs in.

use rune::{El, TextEdit, Tx, col, el};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, AuthStatus};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, CONTROL_WIDTH, Dialog, FieldSize, SettingsRow, Toast, close, input, toast,
};

use crate::add::create;
use crate::add_view::accounts_note;
use crate::form::panel;
use crate::instances::Target;
use crate::{accounts, codex, page};

const DIALOG: &str = "add-chatgpt";

#[derive(Default)]
pub struct Adding {
    env: Option<EnvironmentId>,
    name: TextEdit,
    saving: bool,
    created: Option<(Target, String)>,
}

pub fn open(app: &mut App, tx: &mut Tx, env: &EnvironmentId) {
    let name = t_in(app, "default name for a ChatGPT account", "Personal", &[]);
    let name = TextEdit::new(name);
    *app.get_mut::<Adding>() = Adding { env: Some(env.clone()), name, ..Adding::default() };
    t3_ui::open(app, tx, DIALOG);
}

fn add(app: &mut App, _: &mut Tx) {
    let now = app.get_mut::<Adding>();
    let name = now.name.text.trim().to_owned();
    let Some(env) = now.env.clone().filter(|_| !now.saving && !name.is_empty()) else { return };
    now.saving = true;
    let title = format!("ChatGPT - {name}");
    let id = format!("codex_{}", t3_store::new_id());
    let instance = json!({
        "driver": "codex",
        "displayName": title,
        "enabled": true,
        "config": { "enabled": true, "setupMode": "managed" },
    });
    create(app, &env.clone(), id.clone(), instance, move |app, tx, result| {
        app.get_mut::<Adding>().saving = false;
        if let Err(why) = result {
            let title = t!(app, "Could not add provider instance");
            toast(app, tx, Toast::error(title).description(why));
            return;
        }
        let target = Target::new(&env, &id);
        app.get_mut::<Adding>().created = Some((target.clone(), title));
        page::select(app, tx, &target);
        tx.animated();
    });
}

pub fn dialog(app: &App) {
    let now = app.get::<Adding>();
    let Some(env) = &now.env else { return };
    let title = match &now.created {
        Some((_, name)) => name.clone(),
        None => t!(app, "Add ChatGPT account"),
    };
    let words = "Each account has its own Codex instance and sign-in. Choose the other account on \
                 the sign-in page.";
    Dialog::new(DIALOG, title).description(t!(app, words)).width(672.0).build(app, |dialog| {
        if let Some((target, _)) = &now.created {
            let later = Button::new(t!(app, "Finish later"))
                .key("chatgpt-later")
                .kind(ButtonKind::Outline)
                .on_press(|app, tx| close(app, tx, DIALOG));
            return dialog.child(account(app, target)).action(later);
        }
        let label = t!(app, "Account name");
        let name = input(&now.name, label.clone(), FieldSize::Md)
            .placeholder(t!(app, "e.g. Personal or Work"))
            .disabled(now.saving)
            .autofocus()
            .on_edit(|app: &mut App| &mut app.get_mut::<Adding>().name)
            .on_submit(add)
            .build(&app.kit)
            .key("chatgpt-name");
        let row = SettingsRow::new("chatgpt-name-row", label)
            .description(t!(app, "Shown in the provider list and model picker."))
            .control(el().w(CONTROL_WIDTH).child(name));
        let go = if now.saving { "Adding account…" } else { "Continue" };
        let go = Button::new(t!(app, go))
            .key("chatgpt-continue")
            .primary()
            .disabled(now.saving || now.name.text.trim().is_empty())
            .on_press(add);
        let note = accounts_note(app, env, "codex");
        let part = col().w_full().gap(12.0).child(panel(app, [row.build(app)])).children(note);
        dialog.child(part).cancel(t!(app, "Cancel")).action(go)
    });
}

fn account(app: &App, target: &Target) -> El {
    let provider = server::provider(app, &target.env, &target.id);
    let Some(provider) = provider.filter(|provider| provider.rest.contains_key("setup")) else {
        let row = SettingsRow::new("chatgpt-runtime", t!(app, "Codex runtime"));
        let row = row.description(t!(app, "Preparing managed setup."));
        return panel(app, [row.build(app)]);
    };
    let part = col().w_full().child(panel(app, codex::view(app, target, Some(provider))));
    if provider.auth.status == AuthStatus::Authenticated {
        return part.child(el().key("chatgpt-connected").on_mount(|app: &mut App, tx: &mut Tx| {
            close(app, tx, DIALOG);
        }));
    }
    let account = accounts::account(app, target);
    let is_known =
        account.is_some_and(|account| account.install.is_some() && account.auth.is_some());
    // Signing in starts by itself once the server has said what is installed.
    let to = target.clone();
    let start = is_known.then(|| {
        el().key("chatgpt-start").on_mount(move |app: &mut App, tx: &mut Tx| {
            codex::begin(app, tx, &to);
        })
    });
    part.children(start)
}
