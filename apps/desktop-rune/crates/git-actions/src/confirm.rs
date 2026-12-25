//! The question before pushing to the default branch.

use rune::{Tx, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, Dialog, close, font, open};

use crate::logic::{Action, Step, new_branch_block};
use crate::repos::{Git, Target, status_of};
use crate::run::{Request, request};
use crate::words;

const KEY: &str = "git-default-branch";

/// The action waiting for an answer. It stays after the answer so the dialog can fade out.
#[derive(Clone)]
pub(crate) struct Pending {
    target: Target,
    step: Step,
    action: Action,
    request: Request,
    branch: String,
    commits: bool,
}

pub(crate) fn ask(
    app: &mut App,
    tx: &mut Tx,
    target: Target,
    step: Step,
    action: Action,
    request: Request,
) {
    let Some(status) = status_of(app, &target.checkout) else { return };
    let Some(branch) = status.local.ref_name.clone() else { return };
    let commits = action.commits() && status.local.has_working_tree_changes;
    let pending = Pending { target, step, action, request, branch, commits };
    app.get_mut::<Git>().pending = Some(pending);
    open(app, tx, KEY);
}

fn go(app: &mut App, tx: &mut Tx, new_branch: bool) {
    close(app, tx, KEY);
    let Some(pending) = app.get::<Git>().pending.clone() else { return };
    let expected_branch = Some(pending.branch);
    let agreed = Request { confirmed: true, new_branch, expected_branch, ..pending.request };
    request(app, tx, pending.target, pending.step, agreed);
}

pub(crate) fn draw(app: &App) {
    let Some(pending) = &app.get::<Git>().pending else { return };
    let status = status_of(app, &pending.target.checkout);
    let term = words::term_of(status.as_deref());
    let asked = words::question(app, pending.action, pending.commits, &pending.branch, term);
    let block = new_branch_block(status.as_deref(), pending.action);
    Dialog::new(KEY, asked.title).description(asked.body).width(600.0).build(app, |mut dialog| {
        if let Some(block) = block {
            let why = words::no_new_branch(app, block, &pending.branch);
            let why = text(why).font(font::SMALL).color(app.colors.text_faint).wrap();
            dialog = dialog.child(why);
        }
        let new_branch = Button::new(t!(app, "Check out feature branch & continue"))
            .key("git-default-branch-new")
            .primary()
            .disabled(block.is_some())
            .on_press(|app, tx| go(app, tx, true));
        dialog
            .cancel(t!(app, "Abort"))
            .action(
                Button::new(asked.go)
                    .key("git-default-branch-go")
                    .on_press(|app, tx| go(app, tx, false)),
            )
            .action(new_branch)
    });
}
