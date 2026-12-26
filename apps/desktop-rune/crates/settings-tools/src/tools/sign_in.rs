//! The paste-back sign-in: approve in a browser, then paste the address it lands on, which is
//! often a localhost page on another machine.

use rune::{Cx, El, TextEdit, Tx, col, el, row};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_ui::{
    Button, ButtonSize, Dialog, FieldSize, Icon, Toast, close, copy_marked, input, is_copied,
    is_open, labelled, open, open_link, toast,
};

use super::{in_chat, state};
use crate::common::{muted, problem, t};

const DIALOG: &str = "mcp-sign-in";

/// Who signs in: T3 Code for everyone, or one agent's running session.
#[derive(Clone)]
pub enum Target {
    Gateway { project: Option<String> },
    Session { thread: ThreadRef, session: String },
}

pub struct SignIn {
    environment: EnvironmentId,
    server: String,
    target: Target,
    url: Option<String>,
    /// The address the browser ended on, which holds a one-time code.
    callback: TextEdit,
    busy: bool,
    failure: Option<String>,
}

impl SignIn {
    fn input(&self) -> Value {
        match &self.target {
            Target::Gateway { project: Some(project) } => {
                json!({"server": self.server, "projectId": project})
            }
            Target::Gateway { project: None } => json!({"server": self.server}),
            Target::Session { thread, session } => {
                json!({"server": self.server, "threadId": thread.thread, "providerThreadId": session})
            }
        }
    }

    fn method(&self, step: &str) -> String {
        match self.target {
            Target::Gateway { .. } => format!("mcpGateway.signIn.{step}"),
            Target::Session { .. } => format!("provider.mcpSignIn.{step}"),
        }
    }
}

pub fn begin(
    app: &mut App,
    tx: &mut Tx,
    environment: EnvironmentId,
    server: String,
    target: Target,
) {
    state(app).sign_in = Some(SignIn {
        environment,
        server,
        target,
        url: None,
        callback: TextEdit::new("").secure(),
        busy: true,
        failure: None,
    });
    open(app, tx, DIALOG);
    start(app);
}

/// Signs in to the server that was just added, once the list says it can be.
pub fn start_next(app: &mut App, tx: &mut Tx) {
    let tools = state(app);
    let Some(name) = &tools.sign_in_next else { return };
    let servers = tools.servers.ready();
    let Some(found) = servers.and_then(|g| g.servers.iter().find(|s| s.name == *name)) else {
        return;
    };
    let (offers, environment) = (found.offers_sign_in(), tools.environment.clone());
    if let (Some(server), Some(environment), true) =
        (tools.sign_in_next.take(), environment, offers)
    {
        begin(app, tx, environment, server, Target::Gateway { project: None });
    }
}

fn start(app: &mut App) {
    let tools = state(app);
    tools.attempt += 1;
    let attempt = tools.attempt;
    let Some(flow) = &mut tools.sign_in else { return };
    flow.busy = true;
    flow.failure = None;
    let (environment, method, input) =
        (flow.environment.clone(), flow.method("start"), flow.input());
    app.call(&environment, &method, input, move |app, tx, answer| {
        let tools = state(app);
        let Some(flow) = tools.sign_in.as_mut().filter(|_| tools.attempt == attempt) else {
            return;
        };
        flow.busy = false;
        match answer {
            Err(why) => flow.failure = Some(why.to_string()),
            Ok(answer) => match answer["authorizationUrl"].as_str() {
                Some(url) => flow.url = Some(url.into()),
                None => done(app, tx, &answer),
            },
        }
        tx.animated();
    });
}

fn finish(app: &mut App, _: &mut Tx) {
    let tools = state(app);
    let attempt = tools.attempt;
    let Some(flow) = &mut tools.sign_in else { return };
    let address = flow.callback.text.trim().to_owned();
    if address.is_empty() || flow.busy || flow.url.is_none() {
        return;
    }
    flow.busy = true;
    flow.failure = None;
    let mut input = flow.input();
    input["callbackUrl"] = json!(address);
    let (environment, method) = (flow.environment.clone(), flow.method("complete"));
    app.call(&environment, &method, input, move |app, tx, answer| {
        let tools = state(app);
        let Some(flow) = tools.sign_in.as_mut().filter(|_| tools.attempt == attempt) else {
            return;
        };
        flow.busy = false;
        match answer {
            Ok(answer) => done(app, tx, &answer),
            Err(why) => {
                flow.failure = Some(crate::common::without(&why.to_string(), &[address]));
                tx.animated();
            }
        }
    });
}

fn done(app: &mut App, tx: &mut Tx, answer: &Value) {
    let flow = state(app).sign_in.as_ref();
    let Some((server, target)) = flow.map(|it| (it.server.clone(), it.target.clone())) else {
        return;
    };
    end(app, tx);
    if let Target::Session { thread, .. } = target {
        in_chat::signed_in(app, thread, server.clone(), answer["signedInAt"].as_str());
    }
    let title = t(app, "Signed in to {server}", &[("server", &server)]);
    toast(app, tx, Toast::success(title));
    super::ask_servers(app, tx);
}

/// Closes the dialog. What it showed stays while it fades, without the pasted address.
fn end(app: &mut App, tx: &mut Tx) {
    close(app, tx, DIALOG);
    let tools = state(app);
    tools.attempt += 1;
    if let Some(flow) = &mut tools.sign_in {
        flow.callback.clear();
        flow.url = None;
    }
}

pub fn overlay(app: &App, _: &mut Cx<App>) -> El {
    build(app);
    el()
}

fn build(app: &App) {
    let Some(flow) = &app.get::<super::Tools>().sign_in else { return };
    if !is_open(app, DIALOG) {
        return;
    }
    let title = t(app, "Sign in to {server}", &[("server", &flow.server)]);
    Dialog::new(DIALOG, title).on_close(end).build(app, |dialog| {
        let mut dialog = dialog.description(t(
            app,
            "Approve access in your browser. It then opens a page that may not load: copy that page's address and paste it here.",
            &[],
        ));
        let can_finish = flow.url.is_some() && !flow.busy && !flow.callback.text.trim().is_empty();
        if let Some(url) = &flow.url {
            dialog = dialog.child(form(app, flow, url));
        } else if flow.failure.is_none() {
            dialog = dialog.child(muted(app, t(app, "Starting the sign-in…", &[])));
        }
        if let Some(why) = &flow.failure {
            dialog = dialog.child(problem(app, why));
        }
        let main = if flow.url.is_none() && flow.failure.is_some() {
            Button::new(t(app, "Try again", &[])).on_press(|app, _| start(app))
        } else {
            Button::new(t(app, "Finish sign-in", &[])).disabled(!can_finish).on_press(finish)
        };
        dialog
            .action(Button::new(t(app, "Cancel", &[])).key("sign-in-cancel").on_press(end))
            .action(main.key("sign-in-go").primary())
    });
}

fn form(app: &App, flow: &SignIn, url: &str) -> El {
    let (page, link) = (url.to_owned(), url.to_owned());
    let copied = if is_copied(app, "sign-in-link") { Icon::Check } else { Icon::Copy };
    let buttons = row()
        .gap(8.0)
        .flex_wrap()
        .child(
            Button::new(t(app, "Open sign-in page", &[]))
                .key("sign-in-open")
                .size(ButtonSize::Sm)
                .lead(Icon::ExternalLink)
                .on_press(move |app, tx| open_link(app, tx, &page))
                .build(app),
        )
        .child(
            Button::new(t(app, "Copy link", &[]))
                .key("sign-in-copy")
                .size(ButtonSize::Sm)
                .ghost()
                .lead(copied)
                .on_press(move |app, tx| copy_marked(app, tx, "sign-in-link", link.clone()))
                .build(app),
        );
    let label = t(app, "Address of the page your browser opened", &[]);
    let field = input(&flow.callback, label.clone(), FieldSize::Md)
        .disabled(flow.busy)
        .on_edit_opt(|app: &mut App| state(app).sign_in.as_mut().map(|flow| &mut flow.callback))
        .on_submit(finish)
        .build(&app.kit)
        .key("sign-in-callback");
    col().w_full().gap(16.0).child(buttons).child(labelled(app, label, field, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disconnected_callback_can_be_retried_without_pasting_again() {
        let size = (320.0, 240.0);
        let app = rune::App::new(rune::AppSpec::new("test", size, App::default, |_, _| el()));
        let handle = app.handle();
        let mut rt = app.headless_runtime(size, rune::Env::default());
        rt.state.handle = Some(handle);
        super::super::register(&mut rt.state);
        let address = "http://localhost/callback?code=example";
        state(&mut rt.state).sign_in = Some(SignIn {
            environment: "away".into(),
            server: "test".into(),
            target: Target::Gateway { project: None },
            url: Some("https://example.org".into()),
            callback: TextEdit::new(address).secure(),
            busy: false,
            failure: None,
        });
        finish(&mut rt.state, &mut Tx::default());
        rt.frame(0.0);
        let flow = state(&mut rt.state).sign_in.as_ref().unwrap();
        assert!(!flow.busy);
        assert_eq!(flow.callback.text, address);
        assert!(!flow.failure.as_ref().unwrap().contains(address));
    }
}
