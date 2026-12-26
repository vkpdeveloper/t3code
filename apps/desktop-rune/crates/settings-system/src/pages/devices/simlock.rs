//! A Simlock pool: its gateway, one agent token per server, and the limits.

use std::rc::Rc;
use std::time::Duration;

use rune::{El, TextEdit, Tx, col, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_settings_general::scope;
use t3_ui::{Button, Dialog, FieldSize, after, font, input, labelled};

use super::model::{self, Simlock};
use super::sources::{hosts, open_to_pools, write};
use super::{Editing, beside, devices, devices_mut, note, wrong};
use crate::pages::scoped::Scoped;
use crate::pages::secret::{Secret, SecretField};
use crate::pages::words;

pub const DIALOG: &str = "simlock-host-editor";
/// How long after the last key a gateway is asked about a token.
const PAUSE: Duration = Duration::from_millis(500);

struct Token {
    environment: EnvironmentId,
    name: String,
    secret: Secret,
    /// The gateway and token asked about, and what the gateway said of it.
    asked: Option<(String, Value)>,
    answer: Option<Result<String, String>>,
}

pub struct Draft {
    host: Simlock,
    new: bool,
    label: TextEdit,
    url: TextEdit,
    url_edited: bool,
    leases: TextEdit,
    minutes: TextEdit,
    /// A lease counts per token, so each server has its own.
    tokens: Vec<Token>,
    /// Counts edits, so only the last one asks.
    edits: u64,
}

fn number(edit: &TextEdit) -> u32 {
    edit.text.trim().parse().unwrap_or(0)
}

impl Draft {
    fn read(&self) -> Simlock {
        Simlock {
            label: self.label.text.trim().to_owned(),
            gateway_url: self.url.text.trim().to_owned(),
            max_leases: number(&self.leases),
            max_lease_minutes: number(&self.minutes),
            ..self.host.clone()
        }
    }

    fn problem(&self) -> Option<&'static str> {
        let wrong = || {
            let valid = self.tokens.iter().all(|token| token.secret.is_valid());
            (!valid).then_some("Enter a valid secret reference.")
        };
        self.read().problem().or_else(wrong)
    }
}

fn draft(app: &App) -> Option<&Draft> {
    match &devices(app).editing {
        Some(Editing::Simlock(draft)) => Some(draft),
        _ => None,
    }
}

fn draft_mut(app: &mut App) -> Option<&mut Draft> {
    match &mut devices_mut(app).editing {
        Some(Editing::Simlock(draft)) => Some(draft),
        _ => None,
    }
}

fn token_mut<'a>(app: &'a mut App, environment: &EnvironmentId) -> Option<&'a mut Token> {
    draft_mut(app)?.tokens.iter_mut().find(|token| token.environment == *environment)
}

pub fn open(app: &mut App, tx: &mut Tx, saved: Option<Simlock>) {
    let new = saved.is_none();
    let host = saved.unwrap_or_else(|| Simlock::new(t3_store::new_id().to_string()));
    let servers = open_to_pools(app, &Scoped::new(app).environments());
    let token = |environment: &EnvironmentId| {
        let here = hosts::<Simlock>(app, environment);
        let kept = here.iter().find(|it| it.id == host.id).map(|it| it.agent_token.clone());
        Token {
            environment: environment.clone(),
            name: scope::environment_label(app, environment),
            secret: Secret::new(&kept.unwrap_or_else(|| json!(""))),
            asked: None,
            answer: None,
        }
    };
    let digits = |number: u32| TextEdit::new(number.to_string());
    let draft = Draft {
        new,
        label: TextEdit::new(&*host.label),
        url: TextEdit::new(&*host.gateway_url),
        url_edited: false,
        leases: digits(host.max_leases),
        minutes: digits(host.max_lease_minutes),
        tokens: servers.iter().map(token).collect(),
        edits: 0,
        host,
    };
    devices_mut(app).editing = Some(Editing::Simlock(Box::new(draft)));
    t3_ui::open(app, tx, DIALOG);
    if !new {
        return ask(app, tx);
    }
    // A new pool starts at the gateway a server's own agent-device already uses.
    for environment in servers {
        app.call(&environment, "device.simlockIdentity", json!({}), |app, tx, result| {
            let url = result.ok().and_then(|it| Some(it["gatewayUrl"].as_str()?.to_owned()));
            let empty = |draft: &&mut Draft| !draft.url_edited && draft.url.text.is_empty();
            if let (Some(url), Some(draft)) = (url, draft_mut(app).filter(empty)) {
                draft.url = TextEdit::new(url);
                ask(app, tx);
            }
        });
    }
}

/// Asks each gateway whether it takes the token, for the servers where that is not known yet.
fn ask(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft_mut(app) else { return };
    let next = draft.read();
    let (known, id) = (!draft.new, draft.host.id.clone());
    if next.problem().is_some() {
        return;
    }
    let mut questions = Vec::new();
    for token in draft.tokens.iter_mut().filter(|token| token.secret.is_valid()) {
        let question = (next.gateway_url.clone(), token.secret.value());
        if token.asked.as_ref() == Some(&question) {
            continue;
        }
        let mut input = json!({"gatewayUrl": question.0});
        if token.secret.is_saved() && known {
            input["hostId"] = json!(id);
        } else if question.1 != "" {
            input["agentToken"] = question.1.clone();
        }
        token.asked = Some(question.clone());
        token.answer = None;
        questions.push((token.environment.clone(), question, input));
    }
    tx.animated();
    for (environment, question, input) in questions {
        let from = environment.clone();
        app.call(&environment, "device.simlockIdentity", input, move |app, tx, result| {
            let answer = match result {
                Ok(it) => {
                    let words = if it["tokenSource"] == "env" {
                        "Using this machine's agent-device token ({signedInAs})."
                    } else {
                        "Accepted as {signedInAs}."
                    };
                    let name = it["signedInAs"].as_str().unwrap_or_default();
                    Ok(t(app, words, &[("signedInAs", name.into())]))
                }
                Err(error) => Err(words::why(app, &error)),
            };
            let mine = token_mut(app, &from).filter(|it| it.asked.as_ref() == Some(&question));
            if let Some(token) = mine {
                token.answer = Some(answer);
                tx.animated();
            }
        });
    }
}

fn edited(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft_mut(app) else { return };
    draft.edits += 1;
    let edits = draft.edits;
    tx.animated();
    after(app, PAUSE, move |app, tx| {
        if draft_mut(app).is_some_and(|draft| draft.edits == edits) {
            ask(app, tx);
        }
    });
}

fn can_save(app: &App, draft: &Draft) -> bool {
    devices(app).batch.is_none() && draft.problem().is_none()
}

fn save(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft(app) else { return };
    if !can_save(app, draft) {
        return;
    }
    let host = draft.read();
    let list = |token: &Token| {
        let host = Simlock { agent_token: token.secret.value(), ..host.clone() };
        (token.environment.clone(), model::put(hosts(app, &token.environment), host))
    };
    let lists = draft.tokens.iter().map(list).collect();
    write(app, tx, lists, "Simlock host not saved everywhere");
}

pub fn dialog(app: &App) {
    let Some(draft) = draft(app) else { return };
    let busy = devices(app).batch.is_some();
    let several = draft.tokens.len() > 1;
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
    let (label, url) = field("Gateway URL", &draft.url, |draft| &mut draft.url);
    let url = url.placeholder("https://gateway.example.ts.net:4700").on_change(
        |app: &mut App, tx: &mut Tx| {
            if let Some(draft) = draft_mut(app) {
                draft.url_edited = true;
            }
            edited(app, tx);
        },
    );
    let url = labelled(app, label, url.build(&app.kit), None);
    let limits = [
        field("Devices at once", &draft.leases, |draft| &mut draft.leases),
        field("Lease minutes", &draft.minutes, |draft| &mut draft.minutes),
    ];
    let limits = beside(limits.map(|(label, it)| labelled(app, label, it.build(&app.kit), None)));
    let tokens = draft.tokens.iter().map(|it| token(app, draft, it, several, busy));
    let how = if several {
        "Leases, drives, and streams devices. Create one per environment with simlock --gateway token create --role agent, or leave it blank to add it later. A blank token uses the machine's AGENT_DEVICE_DAEMON_AUTH_TOKEN when its AGENT_DEVICE_DAEMON_BASE_URL is this gateway."
    } else {
        "Leases, drives, and streams devices. Create one with simlock --gateway token create --role agent, or leave it blank to add it later. A blank token uses the machine's AGENT_DEVICE_DAEMON_AUTH_TOKEN when its AGENT_DEVICE_DAEMON_BASE_URL is this gateway."
    };
    let tokens = col().w_full().gap(12.0).children(tokens).child(note(app, how));
    let ends = if draft.new {
        "A lease ends after the lease minutes even while in use."
    } else {
        "A lease ends after the lease minutes even while in use. Saving restarts this host, which releases its devices."
    };
    let shown = draft.problem().filter(|_| !draft.url.text.trim().is_empty());
    let problem = shown.map(|words| wrong(app, t(app, words, &[])));
    let title = if draft.new { "Add Simlock host" } else { "Edit Simlock host" };
    let about = if several {
        "Each selected environment's server leases devices from your Simlock gateway with its own agent token, and releases them when they close."
    } else {
        "The environment's server leases devices from your Simlock gateway and releases them when they close."
    };
    let save_button = Button::new(t(app, "Save host", &[]))
        .key("simlock-host-save")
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
                        .child(url)
                        .child(tokens)
                        .child(limits)
                        .child(note(app, ends))
                        .children(problem),
                )
                .cancel(t(app, "Cancel", &[]))
                .action(save_button)
        });
}

fn token(app: &App, draft: &Draft, token: &Token, several: bool, busy: bool) -> El {
    let c = &app.colors;
    let label = if several {
        t(app, "Agent token \u{b7} {label}", &[("label", (&token.name).into())])
    } else {
        t(app, "Agent token", &[])
    };
    let field = SecretField {
        environment: &token.environment,
        key: &format!("simlock-token-{}", token.environment),
        label: t(app, "Agent token", &[]),
        clear: Some(t(app, "Clear agent token", &[])),
        submit: None,
        placeholder: String::new(),
        secret: &token.secret,
        disabled: busy,
        changed: Rc::new(edited),
    };
    let of = token.environment.clone();
    let field =
        field.build(app, move |app: &mut App| token_mut(app, &of).map(|token| &mut token.secret));
    let now = (draft.url.text.trim(), token.secret.value());
    let asked =
        token.asked.as_ref().filter(|(url, secret)| (url.as_str(), secret) == (now.0, &now.1));
    let empty = now.1 == "";
    let said = asked.map(|_| match &token.answer {
        None => (t(app, "Checking…", &[]), c.text_muted),
        Some(Ok(words)) => (words.clone(), c.text_muted),
        Some(Err(why)) => (why.clone(), if empty { c.text_muted } else { c.error }),
    });
    let said =
        said.map(|(words, ink)| text(words).font(font::SMALL).color(ink).wrap().role("status"));
    col().w_full().gap(6.0).child(labelled(app, label, field, None)).children(said)
}
