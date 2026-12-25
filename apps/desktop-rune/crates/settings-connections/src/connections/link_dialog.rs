//! "Link": lets one environment's agents work on another machine.

use rune::{El, TextEdit, Tx, col};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t, t_in};
use t3_ui::{Button, Dialog, Select, SelectOption, Toast};

use super::{Connections, field, linked, state};
use crate::access::create::mint_link_code;
use crate::{machine, share};

const DIALOG: &str = "link-environment";
const ANOTHER: &str = "";

#[derive(Default)]
pub struct Form {
    host: Option<EnvironmentId>,
    /// A connected environment, or `None` for an address typed by hand.
    machine: Option<EnvironmentId>,
    address: TextEdit,
    code: TextEdit,
    access: Option<&'static str>,
    /// The picked machine would not give a code, so one has to be pasted.
    ask_code: bool,
    busy: bool,
}

struct Access {
    id: &'static str,
    label: &'static str,
    context: Option<&'static str>,
    detail: &'static str,
}

static ACCESS: [Access; 5] = [
    Access {
        id: "read-only",
        label: "Read only",
        context: None,
        detail: "Read projects and threads. Cannot start, message or change anything.",
    },
    Access {
        id: SUPERVISED,
        label: "Supervised",
        context: Some("permission mode, agent asks before acting"),
        detail: "Ask before commands and file changes.",
    },
    Access {
        id: "auto-accept-edits",
        label: "Auto-accept edits",
        context: None,
        detail: "Auto-approve edits, ask before other actions.",
    },
    Access {
        id: "auto",
        label: "Auto",
        context: Some("permission mode, provider approves routine actions"),
        detail: "Supported providers approve routine actions; others still ask.",
    },
    Access {
        id: "full-access",
        label: "Full access",
        context: None,
        detail: "Allow commands and edits without prompts.",
    },
];
const SUPERVISED: &str = "approval-required";

pub fn access_label(app: &App, id: &str) -> String {
    match ACCESS.iter().find(|access| access.id == id) {
        Some(Access { label, context: Some(context), .. }) => t_in(app, context, label, &[]),
        Some(access) => t(app, access.label, &[]),
        None => id.to_owned(),
    }
}

fn form(app: &mut App) -> &mut Form {
    &mut state(app).link
}

fn address_field(app: &mut App) -> &mut TextEdit {
    &mut form(app).address
}

fn code_field(app: &mut App) -> &mut TextEdit {
    &mut form(app).code
}

/// Other connected machines the host can be linked with.
fn machines(app: &App, host: &str) -> Vec<EnvironmentId> {
    let mut ids = machine::ordered(app);
    ids.retain(|id| **id != *host && server::capability(app, id, "peerLinks"));
    ids
}

pub fn open(app: &mut App, tx: &mut Tx, host: &EnvironmentId) {
    let machine = machines(app, host).into_iter().next();
    *form(app) = Form { host: Some(host.clone()), machine, ..Form::default() };
    t3_ui::open(app, tx, DIALOG);
}

/// The picked machine's address, unless only this computer can reach it there.
fn known_address(app: &App, form: &Form) -> Option<String> {
    let base = &app.environments.get(form.machine.as_ref()?)?.http_base;
    (!share::is_loopback(base)).then(|| base.trim_end_matches('/').to_owned())
}

/// Whether the picked machine gives this app a code, so that none has to be pasted.
fn can_mint(app: &App, form: &Form) -> bool {
    !form.ask_code
        && form.machine.as_ref().is_some_and(|id| {
            machine::may(app, id, "access:write")
                && server::capability(app, id, "peerLinkPairingCodes")
        })
}

fn is_ready(app: &App, form: &Form) -> bool {
    (known_address(app, form).is_some() || !form.address.text.trim().is_empty())
        && (can_mint(app, form) || !form.code.text.trim().is_empty())
}

pub fn dialog(app: &App) {
    let form = &app.get::<Connections>().link;
    let host = form.host.as_deref().unwrap_or_default();
    let source = machine::label(app, host);
    let title = match &form.machine {
        Some(id) => {
            let target = machine::label(app, id);
            let args = [("source", source.into()), ("target", target.into())];
            t(app, "Link {source} to {target}", &args)
        }
        None => t(app, "Link {label} to another machine", &[("label", source.into())]),
    };
    Dialog::new(DIALOG, title).width(448.0).locked(form.busy).build(app, |dialog| {
        let words = "Agents here can then launch, message and wait on threads there. It appears under Authorized clients in that environment's Sharing & access, where it can be revoked.";
        let label = if form.busy {
            t(app, "Linking…", &[])
        } else {
            t_in(app, "verb, links an environment", "Link", &[])
        };
        let submit = Button::new(label)
            .key("link-submit")
            .primary()
            .busy(form.busy)
            .disabled(!is_ready(app, form))
            .on_press(submit);
        dialog
            .description(t(app, words, &[]))
            .child(body(app, form, host))
            .cancel(t(app, "Cancel", &[]))
            .action(submit)
    });
}

fn body(app: &App, form: &Form, host: &str) -> El {
    let machines = machines(app, host);
    let mut body = col().w_full().gap(14.0);
    if !machines.is_empty() {
        body = body.child(machine_select(app, form, &machines));
    }
    if form.machine.as_ref().is_some_and(|id| linked::is_linked(app, host, id)) {
        let words = "Already linked. Linking again renews it with the access you pick.";
        body = body.child(crate::note(app, t(app, words, &[])));
    }
    if known_address(app, form).is_none() {
        let placeholder = "https://box.example.ts.net".to_owned();
        let address = field(
            app,
            "link-address",
            "Address",
            placeholder,
            &form.address,
            form.busy,
            address_field,
            submit,
        );
        let why = form.machine.as_ref().map(|id| {
            let words = "This app has no address for {label} that another machine can reach. Enter its https or Tailscale address.";
            let label = machine::label(app, id);
            crate::note(app, t(app, words, &[("label", label.into())]))
        });
        body = body.child(col().w_full().gap(6.0).child(address).children(why));
    }
    if !can_mint(app, form) {
        let placeholder = t(app, "From Sharing & access there, or t3 pair", &[]);
        body = body.child(field(
            app,
            "link-code",
            "Pairing code",
            placeholder,
            &form.code,
            form.busy,
            code_field,
            submit,
        ));
    }
    body.child(access_select(app, form))
}

fn machine_select(app: &App, form: &Form, machines: &[EnvironmentId]) -> El {
    let label = t(app, "Machine", &[]);
    let mut select = Select::new("link-machine", label.clone())
        .current(form.machine.as_deref().unwrap_or(ANOTHER))
        .fill_width()
        .disabled(form.busy)
        .on_change(|app, id, tx| {
            let form = self::form(app);
            form.machine = (id != ANOTHER).then(|| id.into());
            form.ask_code = false;
            form.code = TextEdit::default();
            tx.animated();
        });
    for id in machines {
        select = select.option(id.to_string(), machine::label(app, id).to_owned());
    }
    let select = select.option(ANOTHER, t(app, "Another address…", &[]));
    t3_ui::labelled(app, label, select.build(app), None)
}

fn access_select(app: &App, form: &Form) -> El {
    let label = t(app, "What agents here may do there", &[]);
    let options = ACCESS.iter().map(|access| {
        SelectOption::new(access.id, access_label(app, access.id)).detail(t(
            app,
            access.detail,
            &[],
        ))
    });
    let select = Select::new("link-access", label.clone())
        .items(options)
        .current(form.access.unwrap_or(SUPERVISED))
        .fill_width()
        .disabled(form.busy)
        .on_change(|app, id, tx| {
            form_access(app, id);
            tx.animated();
        })
        .build(app);
    let words = "An agent never gets more access there than its own mode here. Below full access, it can change only threads this link started, not that machine's own threads, projects or settings.";
    let note = crate::note(app, t(app, words, &[]));
    col().w_full().gap(6.0).child(t3_ui::labelled(app, label, select, None)).child(note)
}

fn form_access(app: &mut App, id: &str) {
    form(app).access = ACCESS.iter().map(|access| access.id).find(|known| *known == id);
}

fn submit(app: &mut App, tx: &mut Tx) {
    let form = &app.get::<Connections>().link;
    let Some(host) = form.host.clone().filter(|_| !form.busy && is_ready(app, form)) else {
        return;
    };
    let access = form.access.unwrap_or(SUPERVISED);
    let known = known_address(app, form);
    let typed = form.address.text.trim().to_owned();
    // An address typed by hand may answer as any machine, so only a known one names its own.
    let expected = form.machine.clone().filter(|_| known.is_some());
    let mut payload = json!({ "url": known.unwrap_or(typed), "access": access });
    if let Some(id) = expected {
        payload["expectedLabel"] = machine::label(app, &id).into();
        payload["expectedEnvironmentId"] = (*id).into();
    }
    let code = form.code.text.trim().to_owned();
    let mint = form.machine.clone().filter(|_| can_mint(app, form));
    self::form(app).busy = true;
    tx.animated();
    let Some(target) = mint else { return link(app, host, payload, code) };
    mint_link_code(app, &target, access, move |app, tx, code| match code {
        Ok(code) => link(app, host, payload, code),
        Err(reason) => {
            let form = self::form(app);
            form.busy = false;
            form.ask_code = true;
            failed(app, tx, reason);
        }
    });
}

fn link(app: &mut App, host: EnvironmentId, mut payload: serde_json::Value, code: String) {
    payload["pairingCode"] = code.into();
    let id = host.clone();
    app.call(&host, "peerLinks.link", payload, move |app, tx, result| {
        form(app).busy = false;
        match result {
            Ok(reply) => {
                linked::refresh(app, &id);
                t3_ui::close(app, tx, DIALOG);
                let label = reply["label"].as_str().unwrap_or_default();
                let toast = Toast::success(t(app, "Linked {label}", &[("label", label.into())]));
                t3_ui::toast(app, tx, toast);
            }
            Err(error) => failed(app, tx, error.to_string()),
        }
    });
}

fn failed(app: &mut App, tx: &mut Tx, reason: String) {
    let toast = Toast::error(t(app, "Could not link the environment", &[])).description(reason);
    t3_ui::toast(app, tx, toast);
    tx.animated();
}
