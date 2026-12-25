//! Ending a client's access: the question, the calls, and a way to try again where one failed.

use rune::{Tx, col, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Translator, t, tr};
use t3_ui::{Button, Dialog, Toast, Toggle, font};

use super::live::{self, Env, Read};
use super::model::Session;
use super::rows::{Place, Row, labels};
use super::{details, state};
use crate::http;

const DIALOG: &str = "revoke-access";

#[derive(Clone, Debug)]
enum What {
    /// Everything a device key holds: its sessions and its T3 Connect approval.
    Device {
        proof_key: String,
    },
    Session {
        id: String,
    },
    Others,
}

#[derive(Clone, Debug)]
pub struct Ask {
    what: What,
    title: String,
    message: Vec<String>,
    confirm: String,
    /// Said in place of the question once a call has failed.
    failure_title: String,
    /// Id and name of each environment still to do.
    targets: Vec<(EnvironmentId, String)>,
    /// The environment on which to offer approval for new devices, and whether it is picked.
    /// Without it a revoked T3 Connect device signs straight back in.
    approval: Option<(EnvironmentId, bool)>,
    /// Whether the client's details have nothing left to show afterwards.
    ends_client: bool,
    failed: bool,
    busy: bool,
    waiting: usize,
    done: Vec<String>,
    revoked: i64,
    problems: Vec<(EnvironmentId, String, String)>,
}

impl Ask {
    fn new(what: What, title: String, message: Vec<String>, targets: &[&Env]) -> Self {
        Self {
            what,
            title,
            message,
            confirm: String::new(),
            failure_title: String::new(),
            targets: targets.iter().map(|env| (env.id.clone(), env.label.to_owned())).collect(),
            approval: None,
            ends_client: false,
            failed: false,
            busy: false,
            waiting: 0,
            done: Vec::new(),
            revoked: 0,
            problems: Vec::new(),
        }
    }

    fn offering_approval(mut self, targets: &[&Env], signs_back_in: bool) -> Self {
        if let [env] = targets
            && signs_back_in
            && lets_devices_in(env)
            && env.can_write
        {
            self.approval = Some((env.id.clone(), true));
        }
        self
    }
}

/// Whether new T3 Connect devices get in unasked. Servers without device approval always let them.
fn lets_devices_in(env: &Env) -> bool {
    !env.approval_required && env.lists.is_some_and(|lists| lists.connect_devices.is_some())
}

fn uses_connect(places: &[Place]) -> bool {
    places.iter().any(|place| {
        place.approved.is_some() || place.sessions.iter().any(|session| session.uses_connect())
    })
}

/// Where a device can be revoked, and where this app may not.
pub fn device_places<'a>(client: &Row<'a>) -> (Vec<&'a Env<'a>>, Vec<&'a Env<'a>>) {
    let known = client.places.iter().map(|place| place.env).filter(|env| env.read == Read::Ready);
    known.partition(|env| env.can_write)
}

/// `kept` are the environments that may go on letting the device in.
pub fn ask_device(tr: &Translator, client: &Row, targets: &[&Env], kept: &[&Env]) -> Option<Ask> {
    let proof_key = client.proof_key?.to_owned();
    let name = &client.name;
    let first = targets.first()?;
    let single = targets.len() == 1;
    let title = if single {
        let args = [("name", name.as_str().into()), ("environment", first.label.into())];
        tr.t("Revoke {name} on {environment}?", &args)
    } else {
        let args = [("name", name.as_str().into()), ("count", targets.len().into())];
        tr.t("Revoke {name} on {count} environments?", &args)
    };
    let looks_alike = |session: &Session| {
        !session.current && session.proof_key_thumbprint.is_none() && session.name() == *name
    };
    let mut message = vec![named(tr, "This signs this client out of {environments}.", targets)];
    let mut sessions = targets.iter().filter_map(|env| env.lists).flat_map(|l| &l.client_sessions);
    if sessions.any(looks_alike) {
        message.push(tr.t(
            "If the other {name} is the same device, revoke that one too.",
            &[("name", name.as_str().into())],
        ));
    }
    if !kept.is_empty() {
        message.push(named(tr, "It may keep its access to {environments}.", kept));
    }
    let signs_back_in = uses_connect(&client.places);
    let open: Vec<_> = targets.iter().copied().filter(|env| !env.approval_required).collect();
    if signs_back_in && !open.is_empty() {
        let words =
            "On {environments} it can sign back in through T3 Connect, because approval is off.";
        message.push(named(tr, words, &open));
    }
    let mut ask = Ask::new(What::Device { proof_key }, title, message, targets)
        .offering_approval(targets, signs_back_in);
    ask.confirm = if single {
        tr.t("Revoke", &[])
    } else {
        tr.t("Revoke on {count}", &[("count", targets.len().into())])
    };
    ask.failure_title = tr.t("{name} may still have access", &[("name", name.as_str().into())]);
    ask.ends_client = targets.len() == client.places.len();
    Some(ask)
}

pub fn ask_session(tr: &Translator, client: &Row, place: &Place) -> Option<Ask> {
    let session = place.sessions.first()?;
    let env = place.env;
    let title = tr.t("Revoke this session on {environment}?", &[("environment", env.label.into())]);
    let (name, paired) = (session.name(), tr.date_time(session.issued_at));
    let who = match &session.client.ip_address {
        Some(address) => tr.t(
            "{name} at {address}, paired {date}.",
            &[("name", name.into()), ("address", address.as_str().into()), ("date", paired.into())],
        ),
        None => tr.t("{name}, paired {date}.", &[("name", name.into()), ("date", paired.into())]),
    };
    let targets = [env];
    let message = vec![who, consequence(tr, session, env.approval_required)];
    let mut ask =
        Ask::new(What::Session { id: session.session_id.clone() }, title, message, &targets)
            .offering_approval(&targets, session.uses_connect());
    ask.confirm = tr.t("Revoke", &[]);
    ask.failure_title = tr.t("Could not revoke client access", &[]);
    ask.ends_client = client.places.len() == 1;
    Some(ask)
}

fn consequence(tr: &Translator, session: &Session, approval_required: bool) -> String {
    let others = if session.proof_key_thumbprint.is_some() {
        Some(tr.t("Its other sessions here end too.", &[]))
    } else if session.method == "dpop-access-token" {
        Some(tr.t("Its other sessions here can end too.", &[]))
    } else {
        None
    };
    let back = if !session.uses_connect() {
        "It needs a new pairing link to connect again."
    } else if approval_required {
        "It needs approval to connect again."
    } else {
        "It can sign back in through T3 Connect, because approval is off."
    };
    others.into_iter().chain([tr.t(back, &[])]).collect::<Vec<_>>().join(" ")
}

/// Where signing out all others would end something.
pub fn others<'a>(envs: &'a [Env<'a>]) -> Vec<&'a Env<'a>> {
    let applies = |env: &&Env| {
        let known = env.lists;
        env.online
            && env.can_write
            && known.is_some_and(|lists| lists.has_others() || !lists.pairing_links.is_empty())
    };
    envs.iter().filter(applies).collect()
}

pub fn ask_others(tr: &Translator, targets: &[&Env]) -> Ask {
    let title = match targets {
        [env] => tr.t(
            "Sign out all other clients on {environment}?",
            &[("environment", env.label.into())],
        ),
        _ => tr.t(
            "Sign out all other clients on {count} environments?",
            &[("count", targets.len().into())],
        ),
    };
    let words =
        "This signs every other client out of {environments} and ends unused pairing links.";
    let mut message = vec![named(tr, words, targets)];
    let mut machines: Vec<&str> = targets
        .iter()
        .filter_map(|env| env.lists)
        .flat_map(|lists| &lists.client_sessions)
        .filter_map(super::rows::linked_machine)
        .collect();
    machines.sort_unstable();
    machines.dedup();
    if !machines.is_empty() {
        message.push(tr.t(
            "Links from other machines stop working: {machines}.",
            &[("machines", machines.join(", ").into())],
        ));
    }
    let connects = |env: &&&Env| env.lists.is_some_and(|lists| lists.has_connect_devices());
    let open: Vec<_> =
        targets.iter().filter(|env| !env.approval_required).filter(connects).copied().collect();
    if !open.is_empty() {
        let words =
            "On {environments} they can sign back in through T3 Connect, because approval is off.";
        message.push(named(tr, words, &open));
    }
    let signs_back_in = targets.iter().any(|env| connects(&env));
    let mut ask =
        Ask::new(What::Others, title, message, targets).offering_approval(targets, signs_back_in);
    ask.confirm = tr.t("Sign out all other clients", &[]);
    ask.failure_title = tr.t("Could not revoke other clients", &[]);
    ask
}

fn named(tr: &Translator, words: &str, envs: &[&Env]) -> String {
    tr.t(words, &[("environments", labels(envs.iter().copied()).into())])
}

pub fn open(app: &mut App, tx: &mut Tx, ask: Ask) {
    state(app).revoke = Some(ask);
    t3_ui::open(app, tx, DIALOG);
}

pub fn dialog(app: &App) {
    let Some(ask) = &app.get::<super::Access>().revoke else { return };
    let title = if ask.failed { &ask.failure_title } else { &ask.title };
    Dialog::new(DIALOG, title.clone()).alert().width(448.0).locked(ask.busy).build(app, |dialog| {
        let c = &app.colors;
        let mut body = col().w_full().gap(if ask.failed { 4.0 } else { 10.0 });
        for line in &ask.message {
            body = body.child(text(line.clone()).font(font::BODY).color(c.text_prose).wrap());
        }
        if let Some((_, on)) = &ask.approval {
            let toggle = Toggle::new(
                "revoke-approval",
                t(app, "Require approval for new devices", &[]),
                *on,
            )
            .description(t(
                app,
                "The device has to be approved here before it can connect again.",
                &[],
            ))
            .disabled(ask.busy)
            .on_change(|app, on, tx| {
                if let Some((_, picked)) =
                    state(app).revoke.as_mut().and_then(|ask| ask.approval.as_mut())
                {
                    *picked = on;
                }
                tx.animated();
            });
            body = body.child(toggle.checkbox(app));
        }
        let (close, confirm) = if ask.failed {
            (t(app, "Close", &[]), t(app, "Try again", &[]))
        } else {
            (t(app, "Cancel", &[]), ask.confirm.clone())
        };
        let confirm =
            Button::new(confirm).key("revoke-confirm").danger().busy(ask.busy).on_press(start);
        dialog.child(body).cancel(close).action(confirm)
    });
}

fn start(app: &mut App, tx: &mut Tx) {
    let Some(ask) = &mut state(app).revoke else { return };
    if std::mem::replace(&mut ask.busy, true) {
        return;
    }
    tx.animated();
    let Some((environment, true)) = ask.approval.clone() else { return run(app, tx) };
    // Approval comes first: a revoked device that is online signs back in at once.
    let payload = json!({ "patch": { "requireConnectDeviceApproval": true } });
    let known = app.environments.contains_key(&environment);
    if !known {
        return run(app, tx);
    }
    app.call(&environment, "server.updateSettings", payload, |app, tx, result| match result {
        Ok(_) => run(app, tx),
        Err(error) => {
            if let Some(ask) = &mut state(app).revoke {
                ask.busy = false;
            }
            http::failed(app, tx, "The settings could not be saved.", &error.to_string());
            tx.animated();
        }
    });
}

fn run(app: &mut App, tx: &mut Tx) {
    let Some(ask) = &mut state(app).revoke else { return };
    let what = ask.what.clone();
    let targets = std::mem::take(&mut ask.targets);
    ask.waiting = targets.len();
    ask.problems.clear();
    for (id, label) in targets {
        let env = live::environment(app, &id);
        let refused = match env {
            Some(env) if env.online && env.can_write => None,
            Some(env) if env.online => Some("You can't manage access to {environment}."),
            _ => Some("{environment} isn't connected."),
        };
        if let Some(words) = refused {
            let reason = t(app, words, &[("environment", label.as_str().into())]);
            finish(app, tx, id, label, Err(reason));
            continue;
        }
        let (path, body) = match &what {
            What::Device { proof_key } => {
                ("/api/auth/connect-devices/revoke", json!({ "proofKeyThumbprint": proof_key }))
            }
            What::Session { id } => ("/api/auth/clients/revoke", json!({ "sessionId": id })),
            What::Others => ("/api/auth/clients/revoke-others", json!({})),
        };
        let env = id.clone();
        http::post(app, &id, path, body, move |app, tx, result| {
            let result = result.map_err(|reason| format!("{label}: {reason}"));
            finish(app, tx, env, label, result);
        });
    }
}

fn finish(
    app: &mut App,
    tx: &mut Tx,
    id: EnvironmentId,
    label: String,
    result: Result<Value, String>,
) {
    let tr = tr(app);
    let Some(ask) = &mut state(app).revoke else { return };
    match result {
        Ok(reply) => {
            ask.revoked += count(&reply);
            ask.done.push(label);
        }
        Err(reason) => ask.problems.push((id, label, reason)),
    }
    ask.waiting -= 1;
    if ask.waiting > 0 {
        return;
    }
    ask.busy = false;
    tx.animated();
    if !ask.problems.is_empty() {
        ask.failed = true;
        ask.approval = None;
        ask.message = ask.problems.iter().map(|(.., reason)| reason.clone()).collect();
        ask.targets =
            ask.problems.iter().map(|(id, label, _)| (id.clone(), label.clone())).collect();
        if !ask.done.is_empty() {
            let done = ask.done.join(", ");
            ask.message.push(tr.t("Revoked on: {environments}", &[("environments", done.into())]));
        }
        return;
    }
    let (ends_client, others, revoked) =
        (ask.ends_client, matches!(ask.what, What::Others), ask.revoked);
    t3_ui::close(app, tx, DIALOG);
    if ends_client {
        t3_ui::close(app, tx, details::DIALOG);
    }
    if others {
        let title = match revoked {
            0 => tr.t("Revoked access for all other devices", &[]),
            1 => tr.t("Revoked 1 other client", &[]),
            count => tr.t("Revoked {count} clients", &[("count", count.into())]),
        };
        let words = "Other paired clients will need a new pairing link before reconnecting.";
        t3_ui::toast(app, tx, Toast::success(title).description(tr.t(words, &[])));
    }
}

fn count(reply: &Value) -> i64 {
    reply["revokedCount"].as_i64().unwrap_or(0)
}
