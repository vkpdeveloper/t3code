//! Adding, editing and importing an MCP server.

use rune::{El, TextEdit, Tx, col, el, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::server;
use t3_ui::{
    Button, ButtonSize, Dialog, FieldSize, Icon, Segmented, Toast, Toggle, close, font, input,
    is_open, labelled, toast,
};

use super::form::{Draft, Field, Mode, Variable};
use super::logic::saved_config;
use super::{Tools, state};
use crate::common::{explained, muted, policy_lock, problem, save_settings, t};

pub const DIALOG: &str = "mcp-server";

fn draft(app: &mut App) -> Option<&mut Draft> {
    state(app).draft.as_mut()
}

/// Another client or an agent can remove the server while its form is open, and saving would add
/// it back. Once gone it stays gone, so a new server with the same name is never overwritten.
pub fn follow_settings(app: &mut App) {
    let tools = app.get::<Tools>();
    let (Some(draft), Some(environment)) = (&tools.draft, &tools.environment) else { return };
    let gone = matches!(draft.mode, Mode::Edit { .. }) && !still_there(app, environment, draft);
    if gone && let Some(draft) = self::draft(app) {
        draft.removed = true;
    }
}

fn still_there(app: &App, environment: &str, draft: &Draft) -> bool {
    let settings = server::settings(app, environment);
    saved_config(settings, draft.project(), draft.name.text.trim()).is_some()
}

/// Drops the form with whatever secrets were typed into it.
fn end(app: &mut App, tx: &mut Tx) {
    close(app, tx, DIALOG);
    state(app).draft = None;
}

fn can_set_startup(app: &App, environment: &str) -> bool {
    policy_lock(app, environment, "eagerMcpServers").is_none()
}

fn submit(app: &mut App, tx: &mut Tx) {
    let tools = app.get::<Tools>();
    let (Some(form), Some(environment)) = (&tools.draft, tools.environment.clone()) else { return };
    let saved = &server::settings(app, &environment).mcp_servers;
    let wrong = form.problem(|name| saved.contains_key(name)).is_some();
    let blocked = form.saving || form.removed || wrong;
    let patch = (!blocked).then(|| form.patch(can_set_startup(app, &environment)));
    let (secrets, leaves) = (form.secrets(), form.leaves_address());
    let (name, project) = (form.name.text.trim().to_owned(), form.project().map(str::to_owned));
    let (editing, http) = (matches!(form.mode, Mode::Edit { .. }), form.http);
    let Some(form) = draft(app) else { return };
    form.tried = true;
    tx.animated();
    let Some(patch) = patch else { return };
    form.saving = true;
    form.failure = None;
    let saved_name = name.clone();
    let target = environment.clone();
    let save = move |app: &mut App| {
        save_settings(app, &target, patch, secrets, move |app, tx, done| match done {
            Err(why) => fail(app, tx, &saved_name, why),
            Ok(()) => {
                // A form opened after this one was closed stays open.
                if draft(app).is_some_and(|d| d.saving && d.name.text.trim() == saved_name) {
                    end(app, tx);
                }
                if !editing && http {
                    state(app).sign_in_next = Some(saved_name.clone());
                }
                let title = if editing { "Saved {server}" } else { "Added {server}" };
                let title = t(app, title, &[("server", &saved_name)]);
                toast(app, tx, Toast::success(title));
                super::ask_servers(app, tx);
            }
        });
    };
    if !leaves {
        return save(app);
    }
    let mut input = json!({"server": name});
    if let Some(project) = project {
        input["removingFrom"] = json!(project);
    }
    let asked = environment.clone();
    app.call(&environment, "mcpGateway.signOut", input, move |app, tx, answer| {
        if let Err(why) = answer {
            return fail(app, tx, &name, why.to_string());
        }
        let Some(form) = &app.get::<Tools>().draft else { return };
        if still_there(app, &asked, form) {
            save(app);
        } else if let Some(form) = draft(app) {
            form.saving = false;
            form.removed = true;
            tx.animated();
        }
    });
}

fn fail(app: &mut App, tx: &mut Tx, name: &str, why: String) {
    match draft(app).filter(|form| form.saving && form.name.text.trim() == name) {
        Some(form) => {
            form.saving = false;
            form.failure = Some(why);
            tx.animated();
        }
        None => {
            let title = t(app, "Couldn't save {server}", &[("server", name)]);
            crate::common::failed(app, tx, title, why);
        }
    }
}

pub fn build(app: &App, environment: &str) {
    let Some(form) = &app.get::<Tools>().draft else { return };
    if !is_open(app, DIALOG) {
        return;
    }
    let name = [("server", &*form.name.text)];
    let (title, note) = match &form.mode {
        Mode::Add => (t(app, "Add an MCP server", &[]), "Every agent in this environment gets it."),
        Mode::Edit { project } => (
            t(app, "Edit {server}", &name),
            if project.is_some() {
                "Only agents working in this project get it."
            } else {
                "Every agent in this environment gets it."
            },
        ),
        Mode::Import { from, .. } => (
            t(app, "Add {server} to T3 Code", &[("server", from)]),
            "Every agent gets it from T3 Code. The agent's own config stays as it is.",
        ),
    };
    let saved = &server::settings(app, environment).mcp_servers;
    let wrong = form.tried.then(|| form.problem(|name| saved.contains_key(name))).flatten();
    let error = |field: Field| {
        wrong.filter(|(at, _)| *at == field).map(|(_, message)| t(app, message, &[]))
    };
    let editing = matches!(form.mode, Mode::Edit { .. });
    Dialog::new(DIALOG, title).width(576.0).on_close(end).build(app, |dialog| {
        let mut dialog = dialog.description(t(app, note, &[])).child(field(
            app,
            "Name",
            "name",
            &form.name,
            "",
            !editing,
            error(Field::Name),
            |form| &mut form.name,
        ));
        if form.mode == Mode::Add {
            dialog = dialog.child(kind(app, form));
        }
        if form.http {
            dialog = dialog.child(field(
                app,
                "URL",
                "url",
                &form.url,
                "https://",
                true,
                error(Field::Url),
                |form| &mut form.url,
            ));
        } else {
            dialog = dialog
                .child(field(
                    app,
                    "Command",
                    "command",
                    &form.command,
                    "npx",
                    true,
                    error(Field::Command),
                    |form| &mut form.command,
                ))
                .child(arguments(app, form));
        }
        dialog = dialog.child(variables(app, form, &error));
        if form.http {
            dialog = dialog.child(client(app, form, &error));
        } else {
            dialog = dialog.child(startup(app, environment, form));
        }
        if let Mode::Import { dropped, .. } = &form.mode
            && !dropped.is_empty()
        {
            let settings = dropped.join(", ");
            let line = "T3 Code doesn't keep these settings: {settings}.";
            dialog = dialog.child(muted(app, t(app, line, &[("settings", &settings)])));
        }
        if form.removed {
            dialog = dialog.child(problem(app, t(app, "This MCP server no longer exists.", &[])));
        }
        if let Some(why) = &form.failure {
            dialog = dialog.child(problem(app, why));
        }
        let save = t(app, if editing { "Save" } else { "Add server" }, &[]);
        dialog.action(Button::new(t(app, "Cancel", &[])).key("mcp-cancel").on_press(end)).action(
            Button::new(save)
                .key("mcp-save")
                .primary()
                .busy(form.saving)
                .disabled(form.saving || form.removed)
                .on_press(submit),
        )
    });
}

#[allow(clippy::too_many_arguments)]
fn field(
    app: &App,
    label: &str,
    key: &str,
    edit: &TextEdit,
    placeholder: &str,
    enabled: bool,
    error: Option<String>,
    of: fn(&mut Draft) -> &mut TextEdit,
) -> El {
    let label = t(app, label, &[]);
    let built = input(edit, label.clone(), FieldSize::Md)
        .placeholder(placeholder)
        .disabled(!enabled)
        .invalid(error.is_some())
        .on_edit_opt(move |app: &mut App| draft(app).map(of))
        .on_submit(submit)
        .build(&app.kit)
        .key(format!("mcp-{key}"));
    labelled(app, label, built, error.as_deref())
}

fn kind(app: &App, form: &Draft) -> El {
    let labels = [t(app, "Command", &[]), t(app, "URL", &[])];
    Segmented::new("mcp-kind", &[&labels[0], &labels[1]], usize::from(form.http))
        .on_change(|app, chosen, tx| {
            if let Some(form) = draft(app) {
                form.http = chosen == 1;
                tx.animated();
            }
        })
        .build(app)
}

/// A list's name with its add button.
fn heading(app: &App, label: &str, action: El) -> El {
    row()
        .w_full()
        .items_center()
        .child(text(t(app, label, &[])).font(font::BODY_MEDIUM).color(app.colors.text))
        .child(el().grow(1.0))
        .child(action)
}

fn add(app: &App, label: &str, run: fn(&mut Draft)) -> El {
    Button::new(t(app, label, &[]))
        .key(format!("mcp-{label}"))
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .on_press(move |app, tx| {
            if let Some(form) = draft(app) {
                run(form);
                tx.animated();
            }
        })
        .build(app)
}

fn remove(app: &App, key: String, label: &str, run: impl Fn(&mut Draft) + 'static) -> El {
    Button::icon(Icon::X, t(app, label, &[]))
        .key(key)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            if let Some(form) = draft(app) {
                run(form);
                tx.animated();
            }
        })
        .build(app)
}

fn arguments(app: &App, form: &Draft) -> El {
    let add = add(app, "Add argument", |form| form.add_argument(""));
    let rows = form.args.iter().map(|(id, edit)| {
        let id = *id;
        let field = input(edit, t(app, "Argument", &[]), FieldSize::Sm)
            .on_edit_opt(move |app: &mut App| {
                let args = &mut draft(app)?.args;
                args.iter_mut().find(|(other, _)| *other == id).map(|(_, edit)| edit)
            })
            .on_input_paste(move |app: &mut App, content, tx: &mut Tx| {
                let text = content.text().to_owned();
                let split = draft(app).is_some_and(|form| form.split_argument(id, &text));
                if split {
                    tx.animated();
                }
                split
            })
            .on_submit(submit)
            .build(&app.kit);
        let remove = remove(app, format!("drop-{id}"), "Remove argument", move |form| {
            form.args.retain(|(other, _)| *other != id);
        });
        row()
            .key(format!("arg-{id}"))
            .w_full()
            .gap(8.0)
            .items_center()
            .child(field.grow(1.0).shrink())
            .child(remove)
    });
    let hint = t(app, "One literal argument per row, in launch order.", &[]);
    col()
        .w_full()
        .gap(8.0)
        .child(heading(app, "Arguments", add))
        .children(rows)
        .child(muted(app, hint))
}

fn variables(app: &App, form: &Draft, error: &dyn Fn(Field) -> Option<String>) -> El {
    let (title, label) = if form.http {
        ("Headers", "Add header")
    } else {
        ("Environment variables", "Add variable")
    };
    let rows = form.variables.iter().map(|variable| variable_row(app, form.http, variable, error));
    let hint = "Write {reference} to read a value from the environment's variables instead of saving it here.";
    col()
        .w_full()
        .gap(8.0)
        .child(heading(app, title, add(app, label, Draft::add_variable)))
        .children(rows)
        .child(muted(app, t(app, hint, &[("reference", "${NAME}")])))
}

fn variable_row(
    app: &App,
    http: bool,
    variable: &Variable,
    error: &dyn Fn(Field) -> Option<String>,
) -> El {
    let id = variable.id;
    let (name_error, value_error) =
        (error(Field::VariableName(id)), error(Field::VariableValue(id)));
    let kept = variable.keeps_saved();
    let name = input(
        &variable.name,
        t(app, if http { "Header name" } else { "Variable name" }, &[]),
        FieldSize::Sm,
    )
    .placeholder(if http { "Authorization" } else { "API_KEY" })
    .invalid(name_error.is_some())
    .on_edit_opt(move |app: &mut App| of(app, id).map(|variable| &mut variable.name))
    .on_submit(submit)
    .build(&app.kit);
    let label = if http { "Value of header {name}" } else { "Value of {name}" };
    let placeholder = if kept { "Saved. Type to replace it." } else { "Value" };
    let value =
        input(&variable.value, t(app, label, &[("name", &variable.name.text)]), FieldSize::Sm)
            .placeholder(t(app, placeholder, &[]))
            .invalid(value_error.is_some())
            .on_edit_opt(move |app: &mut App| of(app, id).map(|variable| &mut variable.value))
            .on_submit(submit);
    let value = if variable.sensitive { value.secure() } else { value };
    let secret = Toggle::new(format!("secret-{id}"), t(app, "Secret", &[]), variable.sensitive)
        // A saved secret becomes plain text only once its value is typed again.
        .disabled(kept)
        .on_change(move |app, on, _| {
            if let Some(variable) = of(app, id) {
                variable.sensitive = on;
            }
        })
        .checkbox(app);
    let label = if http { "Remove header" } else { "Remove variable" };
    let remove = remove(app, format!("drop-{id}"), label, move |form| {
        form.variables.retain(|variable| variable.id != id);
    });
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(row().w(150.0).child(name.key("name")))
        .child(row().grow(1.0).w(0.0).child(value.build(&app.kit).key("value")))
        .child(secret)
        .child(remove);
    col()
        .key(format!("var-{id}"))
        .w_full()
        .gap(4.0)
        .child(line)
        .children(name_error.or(value_error).map(|line| problem(app, line)))
}

fn of(app: &mut App, id: u32) -> Option<&mut Variable> {
    draft(app)?.variables.iter_mut().find(|variable| variable.id == id)
}

fn startup(app: &App, environment: &str, form: &Draft) -> El {
    let label = t(app, "Start with every session", &[]);
    let hint = "Agents otherwise start it when they first use one of its tools. Turn this on for a server that watches files or opens a port.";
    let toggle = Toggle::new("mcp-eager", label.clone(), form.eager)
        .hide_label()
        .disabled(form.saving)
        .on_change(|app, on, _| {
            if let Some(form) = draft(app) {
                form.eager = on;
            }
        })
        .switch(app);
    let locked = policy_lock(app, environment, "eagerMcpServers");
    let words = col()
        .gap(2.0)
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .child(text(label).font(font::BODY_MEDIUM).color(app.colors.text))
        .child(muted(app, t(app, hint, &[])));
    row().w_full().gap(24.0).items_start().child(words).child(explained(app, locked, toggle))
}

fn client(app: &App, form: &Draft, error: &dyn Fn(Field) -> Option<String>) -> El {
    let oauth = &form.oauth;
    let labels = [t(app, "Automatic", &[]), t(app, "Manual", &[])];
    let choice = Segmented::new("mcp-oauth", &[&labels[0], &labels[1]], usize::from(oauth.manual))
        .on_change(|app, chosen, tx| {
            if let Some(form) = draft(app) {
                form.oauth.manual = chosen == 1;
                tx.animated();
            }
        })
        .build(app);
    let hint = if oauth.manual {
        "Use a client you registered with the server, for servers such as Google's that don't let T3 Code register one."
    } else {
        "T3 Code registers a client itself when the server signs in with OAuth and allows it."
    };
    let mut content = col()
        .w_full()
        .gap(12.0)
        .child(heading(app, "Client registration", choice))
        .child(muted(app, t(app, hint, &[])));
    if !oauth.manual {
        return content;
    }
    let label = t(app, "Client secret", &[]);
    let placeholder = if oauth.secret_saved {
        "Saved. Type to replace it."
    } else {
        "Only if the client has one"
    };
    let secret = input(&oauth.client_secret, label.clone(), FieldSize::Md)
        .secure()
        .placeholder(t(app, placeholder, &[]))
        .on_edit_opt(|app: &mut App| draft(app).map(|form| &mut form.oauth.client_secret))
        .on_submit(submit)
        .build(&app.kit)
        .key("mcp-client-secret");
    let line =
        |label, key, edit, hint, at, of| field(app, label, key, edit, hint, true, error(at), of);
    content = content
        .child(line("Client ID", "client-id", &oauth.client_id, "", Field::ClientId, |form| {
            &mut form.oauth.client_id
        }))
        .child(labelled(app, label, secret, None))
        .child(line(
            "Issuer, if not the server's own",
            "issuer",
            &oauth.issuer,
            "https://",
            Field::Issuer,
            |form| &mut form.oauth.issuer,
        ))
        .child(line(
            "Token endpoint, if not on the issuer's address",
            "token-endpoint",
            &oauth.token_endpoint,
            "https://",
            Field::TokenEndpoint,
            |form| &mut form.oauth.token_endpoint,
        ));
    content
}
