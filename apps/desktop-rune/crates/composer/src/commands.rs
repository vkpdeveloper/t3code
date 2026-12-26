//! Commands and the conditions of their shortcuts, and the stash's way in and out.

use rune::Tx;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{keys, t};
use t3_store::Store;

use crate::draft::Draft;
use crate::send::{self, How};
use crate::{Composer, current, dictation, focused, home, input, queued, stop, view};

pub(crate) fn register(app: &mut App) {
    keys::when(app, "composerFocus", |_, tx| tx.focus_within(view::BOX));
    keys::when(app, "composerEmpty", |app, tx| {
        focused(app, tx).is_none_or(|it| {
            crate::is_empty(app, &it)
                && t3_attachments::count(app, &it) == 0
                && !t3_queue::is_editing(app, &it)
                && !t3_requests::waiting(app, &it)
                && !dictation::is_busy(app, &it)
        })
    });
    keys::when(app, "composerRequiresModifier", |app, tx| {
        focused(app, tx).is_some_and(|thread| input::needs_modifier(app, &thread))
    });
    keys::when(app, "turnRunning", |app, tx| {
        focused(app, tx).is_some_and(|thread| stop::can_stop(app, &thread))
    });
    keys::when(app, "draftThreadRoute", |app, tx| {
        focused(app, tx).is_some_and(|thread| send::launches(app, &thread))
    });

    app.command("composer.focus", |app, tx| {
        if let Some(thread) = focused(app, tx) {
            crate::focus(app, tx, &thread);
        }
    });
    app.command("composer.sendAlternate", |app, tx| send_now(app, tx, How::Alternate));
    app.command("composer.sendBackground", |app, tx| send_now(app, tx, How::Background));
    app.command("composer.sendAndNewThread", |app, tx| send_now(app, tx, How::AndNew));
    app.command("composer.sendAndNextThread", |app, tx| send_now(app, tx, How::AndNext));
    app.command("composer.attach", |app, tx| {
        if let Some(thread) = focused(app, tx) {
            t3_attachments::choose(app, tx, &thread);
        }
    });
    app.command("thread.stop", |app, tx| {
        if let Some(thread) = focused(app, tx) {
            stop::stop(app, tx, &thread);
        }
    });
    // Someone's own key for it leaves find, the list, a waiting send and a recording alone.
    keys::only_when(app, "thread.stop", |app, tx| {
        focused(app, tx).is_some_and(|thread| {
            stop::can_stop(app, &thread)
                && !t3_thread_find::is_open(app, &thread)
                && !t3_composer_menus::is_open(app, &thread)
                && !app.get::<Composer>().held.contains_key(&thread)
                && !app.get::<Composer>().finding.contains_key(&thread)
                && !dictation::is_busy(app, &thread)
        })
    });
    app.command("chat.new", new_thread);
    app.command("chat.newLocal", new_thread);

    let composer = t3_queue::Composer {
        current,
        draft,
        clear,
        restore,
        open_edit: queued::open,
        close_edit: queued::close,
        leave_edit: queued::leave,
        at_start,
    };
    t3_queue::connect_composer(app, composer);
}

fn send_now(app: &mut App, tx: &mut Tx, how: How) {
    if tx.key_repeat() {
        return;
    }
    if let Some(thread) = focused(app, tx) {
        send::send(app, tx, &thread, how);
    }
}

/// In the open thread's project, else the one last written in.
fn new_thread(app: &mut App, tx: &mut Tx) {
    let open = match &app.route {
        Route::Thread(thread) => {
            let project = app.get::<Store>().thread(thread).map(|it| it.project_id.clone());
            project.map(|project| (thread.environment.clone(), project))
        }
        _ => None,
    };
    if open.is_none() {
        home::ensure(app, tx);
    }
    let last = || home::current(app).map(|home| (home.environment.clone(), home.project.clone()));
    if let Some((environment, project)) = open.or_else(last) {
        crate::new_thread(app, tx, &environment, &project);
    }
}

fn draft(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Result<t3_queue::Draft, String> {
    let prompt = crate::text(app, thread);
    if app.get::<Composer>().drafts.get(thread).is_some_and(|draft| !draft.keys.can_stash(&prompt))
    {
        return Err(t(app, "Secure or remove keys before stashing.", &[]));
    }
    let attachments = t3_attachments::ready(app, tx, thread)
        .map_err(|_| t(app, "Wait for file uploads before stashing this prompt", &[]))?;
    let context = app.get::<Composer>().drafts.get(thread).and_then(Draft::context);
    Ok(t3_queue::Draft { prompt, attachments, context })
}

fn at_start(app: &App, thread: &ThreadRef) -> bool {
    let draft = app.get::<Composer>().drafts.get(thread);
    draft.is_none_or(|draft| draft.edit.range() == (0, 0))
}

fn clear(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    crate::set_text(app, tx, thread, "");
    // The stash has the files now, so they stay on the server.
    _ = t3_attachments::take(app, tx, thread);
}

fn restore(app: &mut App, tx: &mut Tx, thread: &ThreadRef, draft: t3_queue::Draft) {
    input::append(app, tx, thread, &draft.prompt, draft.context.as_ref());
    if !draft.attachments.is_empty() {
        t3_attachments::put_back(app, tx, thread, draft.attachments);
    }
    crate::focus(app, tx, thread);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stashing_cannot_drop_pending_keys() {
        let mut app = App::default();
        app.insert(Composer::default());
        t3_attachments::register(&mut app);
        let thread = ThreadRef { environment: "a".into(), thread: "t".into() };
        let entry = app.get_mut::<Composer>().draft_mut(&thread);
        entry.edit.insert("queued edit");
        entry.keys.intercept(&format!("ghp_{}", "aB3dEF".repeat(6)));
        assert!(draft(&mut app, &mut Tx::default(), &thread).is_err());
    }
}
