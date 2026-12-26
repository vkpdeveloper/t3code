//! Adding a machine without T3 Code, which the primary server reaches over SSH.

use rune::{TextEdit, Tx, col, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::server::{has_setting, primary_environment};
use t3_prefs::t;
use t3_ui::{Button, Dialog, FieldSize, close, font, input, open};

use crate::live::{HOSTS, Machines};

const DIALOG: &str = "machines-add-ssh";

#[derive(Default)]
pub struct AddForm {
    target: TextEdit,
    adding: bool,
    error: Option<String>,
    /// Counts openings, so an answer to an earlier one is ignored.
    opened: u64,
}

/// SSH machines belong to the server this app runs with.
pub fn can_add(app: &App) -> bool {
    let machines = app.get::<Machines>();
    primary_environment(app).is_some_and(|id| {
        has_setting(app, &id, HOSTS)
            && machines.is_connected(&id)
            && machines.grants(&id).change_settings
    })
}

pub fn start(app: &mut App, tx: &mut Tx) {
    let form = &mut app.get_mut::<Machines>().adding;
    *form = AddForm { opened: form.opened + 1, ..AddForm::default() };
    open(app, tx, DIALOG);
}

/// A host or `user@host`: one word that ssh cannot take for an option.
pub(crate) fn is_target(target: &str) -> bool {
    !target.is_empty() && !target.starts_with('-') && !target.contains(char::is_whitespace)
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(environment) = primary_environment(app) else { return };
    let form = &mut app.get_mut::<Machines>().adding;
    let target = form.target.text.trim().to_owned();
    if form.adding || !is_target(&target) {
        return;
    }
    form.adding = true;
    form.error = None;
    let opened = form.opened;
    tx.animated();
    app.call(&environment, "machines.add", json!({ "target": target }), move |app, tx, result| {
        if app.get::<Machines>().adding.opened != opened {
            return;
        }
        let failed = result.err().map(|error| match error.to_string() {
            message if message.is_empty() => t!(app, "Could not add the machine."),
            message => message,
        });
        let form = &mut app.get_mut::<Machines>().adding;
        form.adding = false;
        form.error = failed;
        if form.error.is_none() {
            close(app, tx, DIALOG);
        }
        tx.animated();
    });
}

pub fn dialog(app: &App) {
    let c = &app.colors;
    let form = &app.get::<Machines>().adding;
    Dialog::new(DIALOG, t!(app, "Add SSH machine")).width(448.0).build(app, |dialog| {
        let label = t!(app, "SSH host");
        let field = input(&form.target, label.clone(), FieldSize::Md)
            .placeholder(t!(app, "user@host or an SSH config name"))
            .on_edit(|app: &mut App| &mut app.get_mut::<Machines>().adding.target)
            .on_submit(submit)
            .disabled(form.adding)
            .invalid(form.error.is_some())
            .autofocus()
            .build(&app.kit);
        let hint = match &form.error {
            Some(error) => text(error.clone()).color(c.error).role("alert"),
            None => {
                text(t!(app, "Installs a small agent there that reports load. Key-based SSH only."))
                    .color(c.text_muted)
            }
        };
        let field = col()
            .w_full()
            .gap(6.0)
            .child(text(label).font(font::BODY_MEDIUM).color(c.text))
            .child(field)
            .child(hint.font(font::BODY).wrap_anywhere());
        let submit_label = if form.adding { t!(app, "Installing…") } else { t!(app, "Add") };
        dialog.child(field).cancel(t!(app, "Cancel")).action(
            Button::new(submit_label)
                .key("machines-add-submit")
                .primary()
                .disabled(form.adding || !is_target(form.target.text.trim()))
                .on_press(submit),
        )
    });
}
