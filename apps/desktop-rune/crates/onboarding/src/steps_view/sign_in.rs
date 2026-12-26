//! The steps that sign an agent in: opening the page, codes and keys.

use rune::{Align, El, TextEdit, Tx, col, el, row, text};
use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonSize, FieldSize, Icon, copy_marked, font, input, is_copied, labelled, motion,
    text_button,
};

use super::{At, Body, Open, button};
use crate::agents;
use crate::setup;
use crate::steps::{Auth, AuthPhase, Field, Interaction, SignIn, Via};

pub fn sign_in(open: Open, body: Body, status: SignIn, message: Option<String>) -> El {
    let Open { app, provider, agent, .. } = open;
    let id = provider.instance_id.clone();
    if let Some(error) = agent.auth_error.clone().filter(|_| agent.auth.is_none()) {
        let retry = button("retry-auth", t(app, "Retry", &[])).primary();
        let retry = retry.on_press(move |app, tx| setup::retry_auth(app, tx, &id)).build(app);
        return body.error(error).actions(std::iter::once(retry).chain(other_ways(open))).done();
    }
    if status == SignIn::Unsupported {
        let words =
            "This sign-in step needs a newer version of T3 Code. Update the app and try again.";
        return body.error(t(app, words, &[])).actions(other_ways(open)).done();
    }
    let failed = agent.sign_in_error.is_some() || status == SignIn::Failed;
    let body = if failed {
        let error = agent.sign_in_error.clone().or(message);
        body.error(error.unwrap_or_else(|| t(app, "Could not sign in.", &[])))
    } else {
        let line = match status {
            SignIn::Verifying => "Checking your sign-in…",
            SignIn::Stopped if !agent.starting => "Sign-in stopped.",
            _ => "Getting the sign-in page ready…",
        };
        body.note(message.unwrap_or_else(|| t(app, line, &[])))
    };
    let again = (!agent.starting && (failed || status == SignIn::Stopped)).then(|| {
        button("start-again", t(app, "Start again", &[]))
            .primary()
            .on_press(move |app, tx| {
                setup::start_sign_in(app, &id);
                tx.animated();
            })
            .build(app)
    });
    body.actions(again.into_iter().chain(other_ways(open))).done()
}

fn host_name(app: &App, host: Option<&str>) -> String {
    host.map_or_else(|| t(app, "the sign-in page", &[]), str::to_owned)
}

/// Opens the vendor's page and moves on once it opened. A consent the server asked for follows.
fn open_in_browser(app: &mut App, tx: &mut Tx, id: &str, url: &str) {
    let form = &mut setup::agent(app, id).form;
    form.error = None;
    form.unopened = None;
    let web = url.starts_with("https://") || url.starts_with("http://");
    let (owned, address) = (id.to_owned(), url.to_owned());
    let opened = web
        && tx
            .open_url_redacted_then(url, move |app: &mut App, result, tx| {
                show_opened(app, tx, &owned, &address, result.is_ok());
            })
            .is_ok();
    if !opened {
        show_opened(app, tx, id, url, false);
    }
    let auth = setup::agent(app, id).auth.as_ref();
    let consent = auth.and_then(|auth| match &auth.interaction {
        Some(Interaction::Browser { id, requires_consent: true, .. }) => Some(id.clone()),
        _ => None,
    });
    if let Some(interaction) = consent {
        let response = json!({"type": "browser", "action": "accept"});
        let answer = json!({"interactionId": interaction, "response": response});
        setup::answer(app, tx, id, "provider.auth.respond", answer);
    }
}

fn show_opened(app: &mut App, tx: &mut Tx, id: &str, url: &str, opened: bool) {
    let form = &mut setup::agent(app, id).form;
    form.marks.opened |= opened;
    form.unopened = (!opened).then(|| url.to_owned());
    tx.animated();
}

const UNOPENED: &str =
    "Could not open the sign-in page. Copy the link and open it in your browser.";

fn copy_link(open: Open) -> Option<El> {
    let Open { app, provider, agent, .. } = open;
    let (url, id) = (agent.form.unopened.clone()?, provider.instance_id.clone());
    let mark = if is_copied(app, "sign-in-link") { Icon::Check } else { Icon::Copy };
    let copy = button("sign-in-link", t(app, "Copy link", &[])).lead(mark);
    let copy = copy.on_press(move |app, tx| {
        copy_marked(app, tx, "sign-in-link", url.clone());
        // The copied link opens the page by hand, so the code step can follow.
        setup::agent(app, &id).form.marks.opened = true;
    });
    Some(copy.build(app))
}

fn open_again(open: Open, url: &str) -> El {
    let (id, url) = (open.provider.instance_id.clone(), url.to_owned());
    text_button(open.app, "open-again", t(open.app, "Open again", &[]), move |app, tx| {
        open_in_browser(app, tx, &id, &url);
    })
}

fn open_button(open: Open, url: &str, host: &str) -> El {
    let Open { app, provider, agent, .. } = open;
    let (id, url) = (provider.instance_id.clone(), url.to_owned());
    button("open-link", t(app, "Open {host}", &[("host", host.into())]))
        .primary()
        .disabled(agent.form.pending)
        .on_press(move |app, tx| open_in_browser(app, tx, &id, &url))
        .build(app)
}

pub fn open_page(open: Open, at: At, url: &str, host: Option<&str>) -> El {
    let Open { app, agent, .. } = open;
    let c = &app.colors;
    let host = host_name(app, host);
    let args = [("host", host.as_str().into())];
    let title = || t(app, "Sign in at {host}", &args);
    if at == At::Done && agent.form.unopened.is_some() {
        let body = Body::new(open, at, title()).note(t(app, UNOPENED, &[]));
        return body.actions(copy_link(open)).done();
    }
    if at == At::Done {
        let opened = text(t(app, "{host} opened", &args)).font(font::BODY).color(c.text);
        let dot = text("·").font(font::BODY).color(c.text_muted);
        let line = row().gap(6.0).items_baseline().flex_wrap();
        return line.child(opened).child(dot).child(open_again(open, url));
    }
    let body = Body::new(open, at, title());
    if at == At::Todo {
        return body.done();
    }
    let opened = agent.form.marks.opened;
    let note = if opened {
        "Finish signing in at {host}. This page updates when you are done."
    } else {
        "This opens {host} in a new tab. Sign in with your account, then come back here."
    };
    let action = if opened { open_again(open, url) } else { open_button(open, url, &host) };
    let actions = std::iter::once(action).chain(copy_link(open)).chain(other_ways(open));
    finish(open, body.note(t(app, note, &args)).actions(actions))
}

pub fn enter_code(open: Open, at: At, url: &str, host: Option<&str>) -> El {
    let Open { app, agent, provider, .. } = open;
    let host = host_name(app, host);
    let args = [("host", host.as_str().into())];
    let mut body = Body::new(open, at, t(app, "Enter it at {host}", &args));
    if at != At::Current {
        return body.done();
    }
    let opened = agent.form.marks.opened;
    let note = if opened {
        "Finish at {host}. This page updates when you are done."
    } else {
        "This opens {host} in a new tab. Paste your code there."
    };
    body = body.note(t(app, note, &args));
    if provider.driver == "codex" {
        let hint = "First time? Turn on device code sign-in in ChatGPT security settings.";
        let hint = text(t(app, hint, &[])).font(font::SMALL).color(app.colors.text_muted);
        body = body.child(hint.mt(4.0).wrap());
    }
    let action = if opened { open_again(open, url) } else { open_button(open, url, &host) };
    let actions = std::iter::once(action).chain(copy_link(open)).chain(other_ways(open));
    finish(open, body.actions(actions))
}

pub fn copy_code(open: Open, at: At, code: &str) -> El {
    let Open { app, provider, .. } = open;
    let c = &app.colors;
    if at == At::Done {
        let label = text(t(app, "Your code", &[])).font(font::BODY).color(c.text);
        let code = text(code).font(font::BODY.mono()).color(c.text).selectable(true);
        return row().gap(6.0).items_baseline().child(label).child(code);
    }
    let body = Body::new(open, at, t(app, "Copy your code", &[]));
    if at == At::Todo {
        return body.done();
    }
    let big = rune::TextStyle::new(24.0, 400.0).lh(32.0).mono().tracking(2.4);
    let shown = text(code).font(big).color(c.text).mt(4.0).wrap().selectable(true);
    let mark = if is_copied(app, "sign-in-code") { Icon::Check } else { Icon::Copy };
    let (id, code) = (provider.instance_id.clone(), code.to_owned());
    let copy = button("sign-in-code", t(app, "Copy code", &[])).primary().lead(mark);
    let copy = copy.on_press(move |app, tx| {
        copy_marked(app, tx, "sign-in-code", code.clone());
        setup::agent(app, &id).form.marks.copied = true;
        tx.animated();
    });
    let actions = std::iter::once(copy.build(app)).chain(other_ways(open));
    finish(open, body.child(shown).actions(actions))
}

pub fn paste_code(open: Open, body: Body, host: Option<&str>, via: &Via) -> El {
    let Open { app, provider, agent, .. } = open;
    let host = host_name(app, host);
    let args = [("host", host.as_str().into())];
    let note = "{host} shows a code when you finish. Paste it here.";
    let body = body.note(t(app, note, &args));
    if let Via::Respond { interaction, fields } = via
        && fields.len() != 1
    {
        let body = body.child(credentials(open, interaction, fields));
        return finish(open, body.actions(other_ways(open)));
    }
    let checking = agent.auth.as_ref().is_some_and(|auth| auth.phase == AuthPhase::Verifying);
    let disabled = agent.form.pending || checking;
    let id = provider.instance_id.clone();
    let send = {
        let (id, via) = (id.clone(), via.clone());
        move |app: &mut App, tx: &mut Tx| {
            let code = field(app, &id, 0).text.trim().to_owned();
            if code.is_empty() {
                return;
            }
            match &via {
                Via::Complete => {
                    let answer = json!({"callbackUrl": code});
                    setup::answer(app, tx, &id, "provider.auth.complete", answer);
                }
                Via::Respond { interaction, fields } => {
                    let values = Map::from_iter([(fields[0].name.clone(), Value::from(code))]);
                    respond(app, tx, &id, interaction, values);
                }
            }
        }
    };
    let blank = TextEdit::default();
    let code = agent.form.fields.first().unwrap_or(&blank);
    let empty = code.text.trim().is_empty();
    let label = t(app, "Code from {host}", &args);
    let field = input(code, label.clone(), FieldSize::Sm)
        .placeholder(label)
        .secure()
        .disabled(disabled)
        .on_edit(move |app: &mut App| field(app, &id, 0))
        .on_submit(send.clone())
        .build(&app.kit);
    let finish_button = Button::new(t(app, "Finish", &[]))
        .key("finish")
        .size(ButtonSize::Sm)
        .primary()
        .disabled(disabled || empty)
        .on_press(send)
        .build(app);
    let form = row().w_full().max_w(448.0).mt(8.0).gap(8.0).items_center();
    let form = form.child(el().grow(1.0).min_w(0.0).child(field.w_full())).child(finish_button);
    finish(open, body.child(form).actions(other_ways(open)))
}

/// The text of a sign-in field, made the first time it is typed in.
fn field<'a>(app: &'a mut App, id: &str, index: usize) -> &'a mut TextEdit {
    let fields = &mut setup::agent(app, id).form.fields;
    if fields.len() <= index {
        fields.resize_with(index + 1, TextEdit::default);
    }
    &mut fields[index]
}

fn respond(app: &mut App, tx: &mut Tx, id: &str, interaction: &str, values: Map<String, Value>) {
    let response = json!({"type": "credentials", "values": values});
    let answer = json!({"interactionId": interaction, "response": response});
    setup::answer(app, tx, id, "provider.auth.respond", answer);
}

pub fn credentials(open: Open, interaction: &str, fields: &[Field]) -> El {
    let Open { app, provider, agent, .. } = open;
    let id = provider.instance_id.clone();
    let send = {
        let (id, interaction) = (id.clone(), interaction.to_owned());
        let names: Vec<String> = fields.iter().map(|field| field.name.clone()).collect();
        move |app: &mut App, tx: &mut Tx| {
            let typed = names
                .iter()
                .enumerate()
                .map(|(index, name)| (name.clone(), field(app, &id, index).text.trim().to_owned()));
            let typed: Vec<_> = typed.collect();
            if typed.iter().any(|(_, value)| value.is_empty()) {
                return;
            }
            let values = typed.into_iter().map(|(name, value)| (name, value.into())).collect();
            respond(app, tx, &id, &interaction, values);
        }
    };
    let blank = TextEdit::default();
    let texts = || (0..fields.len()).map(|index| agent.form.fields.get(index).unwrap_or(&blank));
    let missing = texts().any(|text| text.text.trim().is_empty());
    let pending = agent.form.pending;
    let inputs = fields.iter().zip(texts()).enumerate().map(|(index, (it, value))| {
        let id = id.clone();
        let box_ = input(value, it.label.clone(), FieldSize::Sm)
            .disabled(pending)
            .on_edit(move |app: &mut App| field(app, &id, index))
            .on_submit(send.clone());
        let box_ = if it.secret { box_.secure() } else { box_ };
        labelled(app, it.label.clone(), box_.build(&app.kit).w_full(), None).key(it.name.clone())
    });
    let finish = Button::new(t(app, "Finish", &[]))
        .key("finish")
        .size(ButtonSize::Sm)
        .primary()
        .disabled(pending || missing)
        .on_press(send.clone())
        .build(app);
    col().w_full().max_w(448.0).mt(8.0).gap(10.0).children(inputs).child(row().child(finish))
}

pub fn plaintext(open: Open, body: Body, interaction: &str) -> El {
    let Open { app, provider, agent, home } = open;
    let label = app.environments.get(home).map_or_else(String::new, |it| it.label.clone());
    let args = [("provider", agents::name(provider).into()), ("environment", label.into())];
    let question = "{provider} found no system keychain on {environment}. It can save your sign-in in a file there without encryption. Anyone who can read your files could use it.";
    let choice = |key: &'static str, label: &str, allow: bool| {
        let (id, interaction) = (provider.instance_id.clone(), interaction.to_owned());
        button(key, t(app, label, &[])).disabled(agent.form.pending).on_press(move |app, tx| {
            let response = json!({"type": "plaintextStorage", "allow": allow});
            let answer = json!({"interactionId": interaction, "response": response});
            setup::answer(app, tx, &id, "provider.auth.respond", answer);
        })
    };
    let save = choice("plaintext-save", "Save without encryption", true).build(app);
    let skip = choice("plaintext-skip", "Don't save", false).ghost().build(app);
    finish(open, body.note(t(app, question, &args)).actions([save, skip]))
}

/// The error of the last thing the person did on this step.
pub fn finish(open: Open, body: Body) -> El {
    let Open { app, agent, .. } = open;
    let unopened = agent.form.unopened.as_ref().map(|_| t(app, UNOPENED, &[]));
    let error = unopened.or(agent.form.error.clone()).or(agent.sign_in_error.clone());
    let Some(error) = error.filter(|_| body.at == At::Current) else { return body.done() };
    let line = text(error).font(font::SMALL).color(app.colors.error).align(Align::Start).wrap();
    body.child(line.mt(6.0).role("alert").transition(motion::rise())).done()
}

/// The server's other methods, such as an API key. Picking one restarts the sign-in with it.
pub fn other_ways(open: Open) -> Option<El> {
    let Open { app, provider, agent, .. } = open;
    let methods = agent.auth.as_ref().map_or(&[][..], |auth: &Auth| &auth.methods);
    let active = agent.method.as_deref().or(methods.first().map(|method| method.id.as_str()));
    let others: Vec<_> =
        methods.iter().filter(|method| Some(method.id.as_str()) != active).collect();
    if others.is_empty() {
        return None;
    }
    let id = provider.instance_id.clone();
    if !agent.form.other_ways {
        let label = t(app, "Other ways to sign in", &[]);
        let open = text_button(app, "other-ways", label, move |app, tx| {
            setup::agent(app, &id).form.other_ways = true;
            tx.animated();
        });
        return Some(open.expanded(false));
    }
    let buttons = others.into_iter().enumerate().map(|(index, method)| {
        let (id, method_id) = (id.clone(), method.id.clone());
        button(&format!("method-{method_id}"), method.name.clone())
            .disabled(agent.form.pending)
            .on_press(move |app, tx| {
                setup::agent(app, &id).form.other_ways = false;
                setup::switch_method(app, &id, method_id.clone());
                tx.animated();
            })
            .build(app)
            .transition(motion::rise())
            .enter_delay(motion::stagger(index))
    });
    Some(row().gap(8.0).flex_wrap().items_center().children(buttons))
}
