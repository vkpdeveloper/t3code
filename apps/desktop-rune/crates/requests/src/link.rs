//! Requests to link this environment to another machine, so its agents can work there.

use std::sync::Arc;

use rune::{El, TextEdit, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, t_in};
use t3_store::{Item, ItemBody, LinkRequest};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Select, SelectOption, Tone, font, notice,
};
use t3_ui::{Icon, icon};

use crate::approval::problem;
use crate::machines::{self, Machine, Target, by_hint, origin};
use crate::send;
use crate::state::{Key, Requests};

pub const DIALOG: &str = "link-request";
const METHOD: &str = "peerLinks.answerRequest";
/// The radio button for a machine this app does not know.
const OTHER: &str = "other";

/// The open dialog. It is dropped with the pairing code in it whenever the dialog closes.
pub struct LinkDraft {
    pub key: Key,
    item: Arc<Item>,
    choosing: bool,
    /// None while nothing is picked. [`OTHER`] for an address.
    machine: Option<String>,
    address: TextEdit,
    access: String,
    code: TextEdit,
    /// Getting a code by ourselves failed, so ask for one.
    paste: bool,
    minting: bool,
}

fn request(item: &Item) -> Option<&LinkRequest> {
    match &item.body {
        ItemBody::LinkRequest(request) => Some(request),
        _ => None,
    }
}

fn machines_for(app: &App, thread: &ThreadRef, request: &LinkRequest) -> Vec<Machine> {
    by_hint(machines::known(app, &thread.environment), request.hint.as_deref())
}

fn state(app: &mut App) -> Option<&mut LinkDraft> {
    app.get_mut::<Requests>().link.as_mut()
}

fn review(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Arc<Item>) {
    let Some(request) = request(item) else { return };
    let machines = machines_for(app, thread, request);
    let (url, hint) = (request.url.as_deref(), request.hint.as_deref());
    let target = machines::target(&machines, request.environment_id.as_deref(), url, hint);
    let (machine, address) = match target {
        Target::Machine(id) => (Some(id), String::new()),
        Target::Address(url) => (Some(OTHER.to_owned()), url),
        Target::Unknown => (None, String::new()),
    };
    let named = request.environment_id.is_some() || request.url.is_some();
    let access = request.requested_access.as_deref().unwrap_or("approval-required");
    let draft = LinkDraft {
        key: (thread.clone(), item.id.clone()),
        item: item.clone(),
        choosing: !named || machine.is_none(),
        machine,
        address: TextEdit::new(address),
        access: access.to_owned(),
        code: TextEdit::new("").secure(),
        paste: false,
        minting: false,
    };
    app.get_mut::<Requests>().link = Some(draft);
    t3_ui::open(app, tx, DIALOG);
    load_links(app, thread);
}

fn load_links(app: &mut App, thread: &ThreadRef) {
    let environment = thread.environment.clone();
    app.call(&thread.environment, "peerLinks.list", json!({}), move |app, _, result| {
        let Ok(list) = result else { return };
        let links = list["links"].as_array().into_iter().flatten();
        let live = links.filter(|link| link["status"] != "expired");
        let ids = live.filter_map(|link| link["environmentId"].as_str()).map(Into::into).collect();
        app.get_mut::<Requests>().linked.insert(environment, ids);
    });
}

fn is_linked(app: &App, draft: &LinkDraft) -> bool {
    let linked = app.get::<Requests>().linked.get(&draft.key.0.environment);
    linked.is_some_and(|ids| ids.iter().any(|id| Some(&**id) == draft.machine.as_deref()))
}

/// Whether this app can get a pairing code from the machine by itself.
fn can_mint(app: &App, machine: &Machine) -> bool {
    !machine.urls.is_empty()
        && server::capability(app, &machine.environment, "peerLinkPairingCodes")
}

struct Destination {
    machine: Option<Machine>,
    name: String,
    urls: Vec<String>,
}

fn destination(app: &App, draft: &LinkDraft) -> Option<Destination> {
    let picked = draft.machine.as_deref()?;
    if picked == OTHER {
        let address = draft.address.text.trim();
        let name = origin(address)?;
        return Some(Destination { machine: None, name, urls: vec![address.to_owned()] });
    }
    let machines = machines::known(app, &draft.key.0.environment);
    let machine = machines.into_iter().find(|machine| machine.environment == picked)?;
    let (name, urls) = (machine.label.clone(), machine.urls.clone());
    Some(Destination { machine: Some(machine), name, urls })
}

fn confirm(app: &mut App, tx: &mut Tx) {
    let Some(draft) = app.get::<Requests>().link.as_ref() else { return };
    if draft.minting {
        return;
    }
    let Some(to) = destination(app, draft) else { return };
    if is_linked(app, draft) {
        let answer = json!({ "type": "use-existing", "environmentId": draft.machine });
        finish(app, tx, answer);
        return;
    }
    if to.urls.is_empty() {
        return;
    }
    match &to.machine {
        Some(machine) if !draft.paste && can_mint(app, machine) => mint(app, machine.clone()),
        _ => {
            let code = draft.code.text.trim().to_owned();
            link(app, tx, &to, &code);
        }
    }
}

fn link(app: &mut App, tx: &mut Tx, to: &Destination, code: &str) {
    let Some(draft) = app.get::<Requests>().link.as_ref().filter(|_| !code.is_empty()) else {
        return;
    };
    let mut answer = json!({
        "type": "link",
        "urls": to.urls,
        "access": draft.access,
        "pairingCode": code,
    });
    if let Some(machine) = &to.machine {
        answer["environmentId"] = machine.environment.as_str().into();
        answer["label"] = machine.label.as_str().into();
    }
    finish(app, tx, answer);
}

fn finish(app: &mut App, tx: &mut Tx, answer: Value) {
    let Some(draft) = app.get_mut::<Requests>().link.take() else { return };
    t3_ui::close(app, tx, DIALOG);
    send::answer_item(app, tx, &draft.key.0, &draft.item, METHOD, answer, |_, _, _| {});
}

/// Asks the machine for a pairing code, then links with it.
fn mint(app: &mut App, machine: Machine) {
    let (Some(handle), Some(environment), Some(signer)) = (
        app.handle.clone(),
        app.environments.get(machine.environment.as_str()),
        t3_cloud::signer(app, &machine.environment),
    ) else {
        return;
    };
    let url = format!("{}/api/auth/pairing-token", environment.http_base.trim_end_matches('/'));
    let Some(draft) = state(app) else { return };
    draft.minting = true;
    let (key, access) = (draft.key.clone(), draft.access.clone());
    let ask = json!({ "label": "T3 Code link", "access": access, "purpose": "peer-link" });
    std::thread::spawn(move || {
        let reply = signer.sign(ureq::post(&url)).send_json(ask);
        let reply = reply.and_then(|mut reply| reply.body_mut().read_json::<Value>());
        let code = reply.ok().and_then(|reply| Some(reply["credential"].as_str()?.to_owned()));
        handle.update(move |app: &mut App, tx: &mut Tx| {
            // The person may have closed the dialog, or be at another request by now.
            let Some(draft) = state(app).filter(|it| it.key == key && it.minting) else { return };
            draft.minting = false;
            tx.animated();
            let picked = draft.machine.as_deref() == Some(&machine.environment);
            match code.filter(|_| picked && draft.access == access) {
                Some(code) => {
                    let (name, urls) = (machine.label.clone(), machine.urls.clone());
                    link(app, tx, &Destination { machine: Some(machine), name, urls }, &code);
                }
                None => draft.paste = true,
            }
        });
    });
}

pub fn view(app: &App, thread: &ThreadRef, item: &Arc<Item>, request: &LinkRequest) -> El {
    let c = &app.colors;
    let key: Key = (thread.clone(), item.id.clone());
    let sent = app.get::<Requests>().outbox.contains(&key);
    let named = request.environment_id.is_some() || request.url.is_some();
    let target = request.url.as_deref().map(|url| origin(url).unwrap_or_else(|| url.to_owned()));
    let target = target.or_else(|| {
        let known = request.environment_id.as_ref().and_then(|id| app.environments.get(id));
        known.map(|known| known.label.clone()).or_else(|| request.label.clone())
    });
    let title = match target {
        Some(target) => t!(app, "Link {target} to this environment", target = target),
        None => t(app, "Link a machine to this environment", &[]),
    };
    let head = row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(row().h(20.0).center_y().child(icon(Icon::Link2, 16.0).color(c.attention)))
        .child(text(title).font(font::BODY_MEDIUM).color(c.text_strong).wrap_anywhere().shrink());
    let label = if named { "Review link…" } else { "Choose machine…" };
    let (declined, reviewed) = ((thread.clone(), item.clone()), (thread.clone(), item.clone()));
    let buttons = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0))
        .child(
            Button::new(t(app, "Decline", &[]))
                .key("decline")
                .kind(ButtonKind::Secondary)
                .size(ButtonSize::Sm)
                .disabled(sent)
                .on_press(move |app, tx| {
                    let answer = json!({ "type": "decline" });
                    let (thread, item) = &declined;
                    send::answer_item(app, tx, thread, item, METHOD, answer, |_, _, _| {});
                })
                .build(app),
        )
        .child(
            Button::new(t(app, label, &[]))
                .key("review")
                .primary()
                .size(ButtonSize::Sm)
                .disabled(sent)
                .on_press(move |app, tx| review(app, tx, &reviewed.0, &reviewed.1))
                .build(app),
        );
    if let Some(draft) = app.get::<Requests>().link.as_ref().filter(|draft| draft.key == key) {
        dialog(app, draft, request);
    }
    let reason = request.reason.trim();
    col()
        .w_full()
        .px(16.0)
        .pt(14.0)
        .pb(12.0)
        .gap(10.0)
        .child(head)
        .children(
            (!reason.is_empty())
                .then(|| text(reason).font(font::ROW).color(c.text_muted).wrap().selectable(true)),
        )
        .children(problem(app, &key))
        .child(buttons)
}

fn dialog(app: &App, draft: &LinkDraft, request: &LinkRequest) {
    let to = destination(app, draft);
    let title = match (&to, draft.choosing) {
        (Some(to), false) => t!(app, "Link {name}", name = to.name.as_str()),
        _ => t(app, "Link a machine", &[]),
    };
    let about = "Agents here can then launch, message and wait on threads there. Revoke it in that \
                 machine's Sharing & access.";
    let shell = Dialog::new(DIALOG, title)
        .description(t(app, about, &[]))
        .width(480.0)
        .on_close(|app, _| app.get_mut::<Requests>().link = None);
    shell.build(app, |dialog| {
        if draft.choosing {
            choose(app, dialog, draft, request, to.is_some())
        } else {
            settle(app, dialog, draft, to)
        }
    });
}

fn choose(
    app: &App,
    dialog: Dialog,
    draft: &LinkDraft,
    request: &LinkRequest,
    ready: bool,
) -> Dialog {
    let c = &app.colors;
    let machines = machines_for(app, &draft.key.0, request);
    let linked = app.get::<Requests>().linked.get(&draft.key.0.environment);
    let picked = draft.machine.as_deref();
    let row_for = |id: &str, label: String, note: Option<(String, Tone)>| {
        let (on, id) = (picked == Some(id), id.to_owned());
        let (fill, edge) = if on { (c.accent, c.accent) } else { (c.raised, c.text_faint) };
        let dot = el().size(16.0, 16.0).radius(8.0).fill(fill).border(1.0, edge).center().children(
            on.then(|| {
                let white = rune::Color::WHITE;
                el().size(6.0, 6.0)
                    .radius(3.0)
                    .fill(white)
                    .key("on")
                    .transition(t3_ui::motion::pop())
            }),
        );
        row()
            .key(format!("machine-{id}"))
            .w_full()
            .h(36.0)
            .px(10.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .role("radio")
            .label(label.clone())
            .checked(on)
            .focusable(true)
            .press_on_return()
            .fill(if on { c.accent_soft() } else { rune::Color::TRANSPARENT })
            .hover_fill(if on { c.accent_soft() } else { c.hover() })
            .focus_ring(1.5, -1.5, c.focus)
            .child(dot)
            .child(text(label).font(font::BODY).color(c.text).truncate().shrink())
            .child(el().grow(1.0))
            .children(note.map(|(words, tone)| t3_ui::badge(app, words, tone)))
            .on_press(move |app: &mut App, _: &mut Tx| {
                if let Some(draft) = state(app) {
                    draft.machine = Some(id.clone());
                    draft.paste = false;
                }
            })
    };
    let rows = machines.iter().map(|machine| {
        let is_linked = linked.is_some_and(|ids| ids.iter().any(|id| **id == *machine.environment));
        let note = if is_linked {
            Some((t(app, "Linked", &[]), Tone::Success))
        } else if server::config(app, &machine.environment).is_none() {
            Some((t(app, "Not connected", &[]), Tone::Neutral))
        } else {
            None
        };
        row_for(&machine.environment, machine.label.clone(), note)
    });
    let list = col()
        .w_full()
        .gap(2.0)
        .role("radiogroup")
        .children(rows.collect::<Vec<_>>())
        .child(row_for(OTHER, t(app, "Another address…", &[]), None));
    let other = picked == Some(OTHER);
    let address = other.then(|| {
        let label = t(app, "Address", &[]);
        let field = t3_ui::input(&draft.address, label.clone(), FieldSize::Md)
            .placeholder("https://machine.tailnet.ts.net")
            .on_edit_opt(|app: &mut App| state(app).map(|draft| &mut draft.address))
            .on_submit(|app: &mut App, _: &mut Tx| go_on(app))
            .autofocus();
        t3_ui::labelled(app, label, field.build(&app.kit), None).key("address")
    });
    let mut dialog = dialog.child(list);
    if let Some(address) = address {
        dialog = dialog.child(address);
    }
    let next = Button::new(t(app, "Continue", &[])).key("continue").primary().disabled(!ready);
    dialog.cancel(t(app, "Cancel", &[])).action(next.on_press(|app, _| go_on(app)))
}

fn go_on(app: &mut App) {
    let draft = app.get::<Requests>().link.as_ref();
    if draft.is_some_and(|draft| destination(app, draft).is_some())
        && let Some(draft) = state(app)
    {
        draft.choosing = false;
    }
}

fn access_options(app: &App) -> Vec<SelectOption> {
    let plain = |id: &str, label: &str, detail: &str| {
        SelectOption::new(id, t(app, label, &[])).detail(t(app, detail, &[]))
    };
    let mode = |id: &str, context: &str, label: &str, detail: &str| {
        SelectOption::new(id, t_in(app, context, label, &[])).detail(t(app, detail, &[]))
    };
    vec![
        plain(
            "read-only",
            "Read only",
            "Read projects and threads. Cannot start, message or change anything.",
        ),
        mode(
            "approval-required",
            "permission mode, agent asks before acting",
            "Supervised",
            "Ask before commands and file changes.",
        ),
        plain(
            "auto-accept-edits",
            "Auto-accept edits",
            "Auto-approve edits, ask before other actions.",
        ),
        mode(
            "auto",
            "permission mode, provider approves routine actions",
            "Auto",
            "Supported providers approve routine actions; others still ask.",
        ),
        plain("full-access", "Full access", "Allow commands and edits without prompts."),
    ]
}

fn settle(app: &App, dialog: Dialog, draft: &LinkDraft, to: Option<Destination>) -> Dialog {
    let c = &app.colors;
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let back = Button::new(t(app, "Back", &[]))
        .key("back")
        .kind(ButtonKind::Ghost)
        .disabled(draft.minting)
        .on_press(|app, _| {
            if let Some(draft) = state(app) {
                draft.choosing = true;
            }
        });
    let dialog = dialog.footer_lead(back.build(app)).cancel(t(app, "Cancel", &[]));
    let Some(to) = to else { return dialog };
    let name = to.name.as_str();
    if is_linked(app, draft) {
        let words = "This environment is already linked to {name}. The agent can use that link as it \
                     is; change its access in Settings → Environments.";
        let words = text(t!(app, words, name = name)).font(font::BODY).color(c.text).wrap();
        let action = Button::new(t(app, "Use this link", &[])).key("link").primary();
        return dialog.child(words).action(action.on_press(confirm));
    }
    let mut dialog = dialog;
    if to.machine.is_none() {
        let words = "This app cannot confirm it is one of your machines. The pairing code you paste \
                     is sent there.";
        let warning = col()
            .w_full()
            .gap(6.0)
            .child(notice(app, Tone::Warning, t(app, "Check this address", &[]), None))
            .child(text(name).font(font::MONO).color(c.text_strong).wrap_anywhere())
            .child(small(t(app, words, &[])));
        dialog = dialog.child(warning);
    }
    let mints = !draft.paste && to.machine.as_ref().is_some_and(|machine| can_mint(app, machine));
    if !mints {
        let label = t(app, "Pairing code", &[]);
        let field = t3_ui::input(&draft.code, label.clone(), FieldSize::Md)
            .placeholder(t(app, "Paste the code", &[]))
            .secure()
            .on_edit_opt(|app: &mut App| state(app).map(|draft| &mut draft.code))
            .on_submit(confirm)
            .autofocus();
        let help = "Create a link on {name}: Settings → Sharing & access → Authorized clients → \
                    Create link, then paste its code here.";
        let field = t3_ui::labelled(app, label, field.build(&app.kit), None).key("code");
        dialog = dialog.child(col().w_full().gap(6.0).child(field).child(small(t!(
            app,
            help,
            name = name
        ))));
    }
    let label = t(app, "What agents here may do there", &[]);
    let access = Select::new("link-access", label.clone())
        .items(access_options(app))
        .current(draft.access.as_str())
        .fill_width()
        .disabled(draft.minting)
        .on_change(|app, id, _| {
            if let Some(draft) = state(app) {
                draft.access = id.to_owned();
            }
        });
    let limits = "An agent never gets more access there than its own mode here. Below full access, \
                  it can change only threads this link started, not that machine's own threads, \
                  projects or settings.";
    dialog = dialog.child(
        col()
            .w_full()
            .gap(6.0)
            .child(t3_ui::labelled(app, label, access.build(app), None))
            .child(small(t(app, limits, &[]))),
    );
    let ready = !to.urls.is_empty() && (mints || !draft.code.text.trim().is_empty());
    let words = if draft.minting { "Linking…" } else { "Link" };
    let action = Button::new(t(app, words, &[])).key("link").primary();
    dialog.action(action.disabled(!ready || draft.minting).on_press(confirm))
}
