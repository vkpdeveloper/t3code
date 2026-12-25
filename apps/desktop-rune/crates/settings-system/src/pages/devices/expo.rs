//! Expo Simulators: the account, the project that is billed, and the limits.

use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, FieldSize, Select, font, input, labelled};

use super::model::{self, Eas, GONE};
use super::sources::{hosts, write};
use super::{Editing, beside, devices, devices_mut, note, wrong};
use crate::pages::scoped::Scoped;
use crate::pages::secret::{Secret, SecretField};
use crate::pages::words;

pub const DIALOG: &str = "expo-host-editor";
const FROM_THREAD: &str = "thread-project";

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    signed_in_as: String,
    credential_source: String,
    apps: Vec<Project>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    id: String,
    full_name: String,
}

pub struct Draft {
    host: Eas,
    new: bool,
    /// The server that checks the account.
    environment: EnvironmentId,
    label: TextEdit,
    token: Secret,
    sessions: TextEdit,
    minutes: TextEdit,
    idle: TextEdit,
    /// The token that was asked about, and the answer once there is one. An answer for another
    /// token no longer counts.
    asked: Option<(Value, Option<Result<Account, String>>)>,
}

fn number(edit: &TextEdit) -> u32 {
    edit.text.trim().parse().unwrap_or(0)
}

impl Draft {
    fn read(&self) -> Eas {
        Eas {
            label: self.label.text.trim().to_owned(),
            access_token: self.token.value(),
            max_concurrent_sessions: number(&self.sessions),
            max_session_minutes: number(&self.minutes),
            idle_minutes: number(&self.idle),
            ..self.host.clone()
        }
    }

    fn problem(&self) -> Option<&'static str> {
        if !self.token.is_valid() {
            return Some("Enter a valid secret reference.");
        }
        self.read().problem()
    }

    /// `None` when nobody asked about this token.
    fn account(&self) -> Option<Option<&Result<Account, String>>> {
        let (token, answer) = self.asked.as_ref()?;
        (*token == self.token.value()).then_some(answer.as_ref())
    }
}

fn draft(app: &App) -> Option<&Draft> {
    match &devices(app).editing {
        Some(Editing::Expo(draft)) => Some(draft),
        _ => None,
    }
}

fn draft_mut(app: &mut App) -> Option<&mut Draft> {
    match &mut devices_mut(app).editing {
        Some(Editing::Expo(draft)) => Some(draft),
        _ => None,
    }
}

pub fn open(app: &mut App, tx: &mut Tx, environment: EnvironmentId, saved: Option<Eas>) {
    let new = saved.is_none();
    let host = saved.unwrap_or_else(|| {
        Eas::new(t3_store::new_id().to_string(), t(app, "Expo Simulators", &[]))
    });
    let digits = |number: u32| TextEdit::new(number.to_string());
    let draft = Draft {
        new,
        environment,
        label: TextEdit::new(&*host.label),
        token: Secret::new(&host.access_token),
        sessions: digits(host.max_concurrent_sessions),
        minutes: digits(host.max_session_minutes),
        idle: digits(host.idle_minutes),
        asked: None,
        host,
    };
    devices_mut(app).editing = Some(Editing::Expo(Box::new(draft)));
    t3_ui::open(app, tx, DIALOG);
    // Shows a rejected token, and names the saved project, before anything changes.
    check(app, tx);
}

fn check(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft_mut(app) else { return };
    let token = draft.token.value();
    // A saved token is asked about by its host. An emptied one is sent empty, so the server does
    // not fall back to the one that saving is about to drop.
    let input = if draft.token.is_saved() && !draft.new {
        json!({"hostId": draft.host.id})
    } else {
        json!({"accessToken": token})
    };
    draft.asked = Some((token.clone(), None));
    let environment = draft.environment.clone();
    tx.animated();
    app.call(&environment, "device.easAccount", input, move |app, tx, result| {
        let answer = result
            .map_err(|error| words::why(app, &error))
            .and_then(|it| Account::deserialize(it).map_err(|error| error.to_string()));
        if let Some((asked, slot)) = draft_mut(app).and_then(|draft| draft.asked.as_mut())
            && *asked == token
        {
            *slot = Some(answer);
            tx.animated();
        }
    });
}

fn is_gone(app: &App, draft: &Draft) -> bool {
    let all = Scoped::new(app).environments();
    let lists = |id: &EnvironmentId| hosts::<Eas>(app, id).iter().any(|it| it.id == draft.host.id);
    !draft.new && !all.is_empty() && !all.iter().any(lists)
}

fn can_save(app: &App, draft: &Draft) -> bool {
    devices(app).batch.is_none() && draft.problem().is_none() && !is_gone(app, draft)
}

fn save(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft(app) else { return };
    if !can_save(app, draft) {
        return;
    }
    let host = draft.read();
    let keep = !draft.new && draft.token.is_saved();
    let lists = Scoped::new(app).environments().into_iter().map(|environment| {
        let before = hosts::<Eas>(app, &environment);
        let mut host = host.clone();
        if keep {
            // Each server keeps the token it has: one server's says nothing about another's.
            let there = before.iter().find(|it| it.id == host.id);
            host.access_token = there.map_or_else(|| json!(""), |it| it.access_token.clone());
        }
        (environment, model::put(before, host))
    });
    let lists = lists.collect();
    write(app, tx, lists, "Expo host not saved everywhere");
}

pub fn dialog(app: &App) {
    let Some(draft) = draft(app) else { return };
    let busy = devices(app).batch.is_some();
    let field = |label: &str, edit: &TextEdit, pick: fn(&mut Draft) -> &mut TextEdit| {
        let label = t(app, label, &[]);
        let field = input(edit, label.clone(), FieldSize::Md)
            .disabled(busy)
            .on_edit_opt(move |app: &mut App| draft_mut(app).map(pick))
            .on_submit(save);
        (label, field)
    };
    let (label, name) = field("Name", &draft.label, |draft| &mut draft.label);
    let name = labelled(app, label, name.autofocus().build(&app.kit), None);
    let limits = [
        field("Sessions at once", &draft.sessions, |draft| &mut draft.sessions),
        field("Session minutes", &draft.minutes, |draft| &mut draft.minutes),
        field("Idle minutes", &draft.idle, |draft| &mut draft.idle),
    ];
    let limits = beside(limits.map(|(label, it)| labelled(app, label, it.build(&app.kit), None)));
    let mut advice = t(
        app,
        "Expo Simulators needs a paid Expo account. A session runs for up to 115 minutes and stops early when it is idle for the idle minutes, so idle minutes must be less than session minutes.",
        &[],
    );
    if !draft.new {
        advice.push(' ');
        advice += &t(app, "Saving restarts this host and stops its running sessions.", &[]);
    }
    let advice = text(advice).font(font::SMALL).color(app.colors.text_muted).wrap();
    let problem = draft.problem().map(|words| wrong(app, t(app, words, &[])));
    let gone = is_gone(app, draft).then(|| wrong(app, t(app, GONE, &[])));
    let title = if draft.new { "Add Expo host" } else { "Edit Expo host" };
    let about = "The environment's server signs in to Expo and starts the sessions. Without a token here it uses EXPO_TOKEN, then its eas login.";
    let save_button = Button::new(t(app, "Save host", &[]))
        .key("expo-host-save")
        .primary()
        .busy(busy)
        .disabled(!can_save(app, draft))
        .on_press(save);
    Dialog::new(DIALOG, t(app, title, &[]))
        .description(t(app, about, &[]))
        .width(480.0)
        .locked(busy)
        .on_close(|app, _| devices_mut(app).editing = None)
        .build(app, |dialog| {
            dialog
                .child(
                    col()
                        .w_full()
                        .gap(16.0)
                        .child(name)
                        .child(token(app, draft, busy))
                        .child(project(app, draft, busy))
                        .child(limits)
                        .child(advice)
                        .children(problem)
                        .children(gone),
                )
                .cancel(t(app, "Cancel", &[]))
                .action(save_button)
        });
}

fn token(app: &App, draft: &Draft, busy: bool) -> El {
    let label = t(app, "Expo access token", &[]);
    let field = SecretField {
        environment: &draft.environment,
        key: "expo-token",
        label: label.clone(),
        clear: Some(t(app, "Clear access token", &[])),
        submit: None,
        placeholder: t(app, "Optional", &[]),
        secret: &draft.token,
        disabled: busy,
        changed: Rc::new(|_, tx| tx.animated()),
    };
    let field = field.build(app, |app: &mut App| draft_mut(app).map(|draft| &mut draft.token));
    let c = &app.colors;
    let account = draft.account();
    let checking = matches!(account, Some(None));
    let (words, ink) = match account {
        None => (t(app, "Check the Expo account before choosing a project.", &[]), c.text_muted),
        Some(None) => (t(app, "Checking the Expo account…", &[]), c.text_muted),
        Some(Some(Err(error))) => (error.clone(), c.error),
        Some(Some(Ok(account))) => {
            let words = match account.credential_source.as_str() {
                "settings" => "Signed in as {account} with the access token saved here.",
                "env" => "Signed in as {account} with EXPO_TOKEN on the server.",
                _ => "Signed in as {account} with the server's eas login.",
            };
            (t(app, words, &[("account", (&account.signed_in_as).into())]), c.text_muted)
        }
    };
    let button = Button::new(t(app, "Check account", &[]))
        .key("expo-account-check")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(busy || checking || !draft.token.is_valid())
        .on_press(check);
    let words = text(words).font(font::SMALL).color(ink).wrap().grow(1.0).w(0.0).role("status");
    let line = row().w_full().gap(12.0).items_center().child(words).child(button.build(app));
    col().w_full().gap(8.0).child(labelled(app, label, field, None)).child(line)
}

fn project(app: &App, draft: &Draft, busy: bool) -> El {
    let apps: &[Project] = match draft.account() {
        Some(Some(Ok(account))) => &account.apps,
        _ => &[],
    };
    let label = t(app, "Expo project", &[]);
    let mut select = Select::new("expo-project", label.clone())
        .size(FieldSize::Md)
        .fill_width()
        .disabled(busy)
        .option(FROM_THREAD, t(app, "From the thread's project", &[]))
        .current(draft.host.app_id.as_deref().unwrap_or(FROM_THREAD));
    let saved = draft.host.app_id.as_ref();
    if let Some(id) = saved.filter(|id| !apps.iter().any(|app| app.id == **id)) {
        select = select.option(id, id);
    }
    for app in apps {
        select = select.option(&app.id, &app.full_name);
    }
    let select = select.on_change(|app, id, _| {
        if let Some(draft) = draft_mut(app) {
            draft.host.app_id = (id != FROM_THREAD).then(|| id.to_owned());
        }
    });
    let about = "Sessions bill the project's Expo account. \"From the thread's project\" reads extra.eas.projectId from the project's app config.";
    col()
        .w_full()
        .gap(6.0)
        .child(labelled(app, label, select.build(app), None))
        .child(note(app, about))
}
