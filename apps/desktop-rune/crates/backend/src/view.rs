//! The two dialogs that must work before anything else does: why the server will not start, and
//! the password an SSH host asks for.

use std::time::Duration;

use rune::{Cx, El, ScrollSpec, TextEdit, Tx, col, el, text};
use t3_core::App;
use t3_prefs::Arg;
use t3_ui::{Button, Dialog, FieldSize, font, input};

use crate::manifest::SERVER;
use crate::server::{FailureKind, ServerStatus, StartupFailure};
use crate::ssh::PasswordQuestion;
use crate::state::Backend;
use crate::{LOCAL, WSL};

const FAILED: &str = "backend-failed";
const PASSWORD: &str = "backend-password";
const RELEASES: &str = "https://github.com/pingdotgg/t3code/releases";

pub fn overlay(app: &App, _: &mut Cx<App>) -> El {
    failed(app);
    password(app);
    el()
}

/// The failure of the server this window depends on, and its connection id.
fn failure(app: &App) -> Option<(&'static str, &StartupFailure)> {
    let id = [LOCAL, WSL].into_iter().find(|id| crate::server(app, id).is_some())?;
    Some((id, crate::server(app, id)?.failure.as_ref()?))
}

/// Opens the dialog for a new failure and closes it once the server answers. One that was
/// dismissed stays away.
pub fn on_server(app: &mut App, tx: &mut Tx, before: &ServerStatus) {
    match (before.failure.is_some(), failure(app).is_some()) {
        (false, true) => t3_ui::open(app, tx, FAILED),
        (_, false) => t3_ui::close(app, tx, FAILED),
        (true, true) => {}
    }
}

fn failed(app: &App) {
    let Some((id, failure)) = failure(app) else { return };
    let title = t3_prefs::t(app, "T3 Code could not start", &[]);
    Dialog::new(FAILED, title).width(600.0).build(app, |dialog| {
        let c = &app.colors;
        let reason = failure.reason.show(app);
        let version = SERVER.version.as_str();
        let logs = crate::server_log(app, id).map(|log| log.folder.display().to_string());
        let footnote = if failure.retrying {
            "Version {version}. T3 Code tries again in the background. Logs: {logDir}"
        } else {
            "Version {version}. Logs: {logDir}"
        };
        let args = [
            ("version", Arg::from(version)),
            ("logDir", Arg::from(logs.as_deref().unwrap_or_default())),
        ];
        let output = if failure.output.trim().is_empty() {
            t3_prefs::t(app, "The server wrote no output.", &[])
        } else {
            failure.output.clone()
        };
        let details = format!(
            "T3 Code {version} ({} {}) could not start.\n{reason}\n\n{}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            failure.output,
        );
        let output = col()
            .key("backend-output")
            .w_full()
            .max_h(240.0)
            .px(10.0)
            .py(8.0)
            .radius(8.0)
            .border(1.0, c.border)
            .scroll(ScrollSpec::default())
            .child(text(output).font(font::MONO).color(c.text_muted).wrap().selectable(true));
        let updates = t3_prefs::t(app, "Check the releases page for updates.", &[]);
        let button = |label: &str, key: &str| {
            Button::new(t3_prefs::t(app, label, &[])).key(format!("backend-{key}"))
        };
        let mut dialog = dialog
            .child(text(reason).font(font::BODY).color(c.text).wrap().selectable(true))
            .child(output);
        // A policy is not something a newer version fixes.
        let offers_releases = failure.kind != FailureKind::ManagedPolicy;
        if offers_releases {
            dialog = dialog.child(text(updates).font(font::BODY).color(c.text_muted).wrap());
        }
        dialog = dialog
            .child(
                text(t3_prefs::t(app, footnote, &args))
                    .font(font::SMALL)
                    .color(c.text_muted)
                    .wrap()
                    .selectable(true),
            )
            .action(button("Quit", "quit").on_press(|app, _| {
                if let Some(handle) = &app.handle {
                    handle.quit();
                }
            }))
            .action(button("Copy details", "copy").on_press(move |_, tx| {
                t3_ui::copy(tx, details.clone());
            }));
        if offers_releases {
            let releases = button("Open releases", "releases")
                .on_press(|app, tx| t3_ui::open_link(app, tx, RELEASES));
            dialog = dialog.action(if failure.retrying { releases.primary() } else { releases });
        }
        if !failure.retrying {
            let again = button("Try again", "again")
                .primary()
                .on_press(move |app, tx| crate::restart_server(app, tx, id));
            dialog = dialog.action(again);
        }
        dialog
    });
}

/// Queues a question from an SSH connection that is waiting on another thread.
pub fn ask(app: &mut App, tx: &mut Tx, question: PasswordQuestion) {
    let left = question.expires_at_ms - t3_prefs::now_ms();
    let expires_at = question.expires_at_ms;
    let backend = app.get_mut::<Backend>();
    backend.questions.push_back(question);
    if backend.questions.len() == 1 {
        t3_ui::open(app, tx, PASSWORD);
    }
    let left = Duration::from_millis(left.max(0).unsigned_abs());
    // The answer box goes and the dialog says why.
    t3_ui::after(app, left, move |app, _| {
        let first = app.get::<Backend>().questions.front();
        if first.is_some_and(|question| question.expires_at_ms == expires_at) {
            app.get_mut::<Backend>().answer = TextEdit::default();
        }
    });
}

/// Answers the question on screen, or cancels it with `None`, and moves on to the next.
fn answer(app: &mut App, tx: &mut Tx, answer: Option<String>) {
    let backend = app.get_mut::<Backend>();
    backend.answer = TextEdit::default();
    if let Some(question) = backend.questions.pop_front() {
        let _ = question.answer.send(answer);
    }
    if backend.questions.is_empty() {
        t3_ui::close(app, tx, PASSWORD);
    } else {
        t3_ui::open(app, tx, PASSWORD);
    }
}

fn submit(app: &mut App, tx: &mut Tx) {
    let typed = app.get::<Backend>().answer.text.to_owned();
    if !typed.is_empty() {
        answer(app, tx, Some(typed));
    }
}

fn password(app: &App) {
    let backend = app.get::<Backend>();
    let Some(question) = backend.questions.front() else { return };
    let t = |source: &str, args: &[(&str, Arg)]| t3_prefs::t(app, source, args);
    let host = Arg::from(question.host.as_str());
    let title = t("SSH verification required", &[]);
    Dialog::new(PASSWORD, title).on_close(|app, tx| answer(app, tx, None)).build(app, |dialog| {
        let c = &app.colors;
        if question.expires_at_ms <= t3_prefs::now_ms() {
            let expired = t("This SSH verification prompt expired. Try connecting again.", &[]);
            return dialog.child(text(expired).font(font::BODY).color(c.error).wrap()).action(
                Button::new(t("Dismiss", &[]))
                    .key("backend-dismiss")
                    .on_press(|app, tx| answer(app, tx, None)),
            );
        }
        let label = t("Enter the SSH password or verification code for {hostSpec}.", &[("hostSpec", host.clone())]);
        let field = input(&backend.answer, label.clone(), FieldSize::Md)
            .secure()
            .autofocus()
            .on_edit(|app: &mut App| &mut app.get_mut::<Backend>().answer)
            .on_submit(submit);
        dialog
            .description(t("Enter the password or verification code required by {code}. T3 Code passes your response to the local SSH process and keeps it in memory to reuse for this host. T3 Code does not write it to disk.", &[("code", host)]))
            .child(t3_ui::labelled(app, &label, field.build(&app.kit).key("backend-answer"), None))
            .child(
                text(t("SSH keys may replace a password, but your server can still require a verification code.", &[]))
                    .font(font::SMALL)
                    .color(c.text_muted)
                    .wrap(),
            )
            .action(
                Button::new(t("Cancel", &[]))
                    .key("backend-cancel")
                    .on_press(|app, tx| answer(app, tx, None)),
            )
            .action(
                Button::new(t("Continue", &[]))
                    .key("backend-continue")
                    .primary()
                    .disabled(backend.answer.text.is_empty())
                    .on_press(submit),
            )
    });
}
