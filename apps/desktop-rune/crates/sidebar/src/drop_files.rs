use std::path::PathBuf;

use rune::{El, Tx, col, el, text};
use t3_core::intent::{AttachFiles, Navigate};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Id, Store};
use t3_ui::{Icon, Toast, font, icon, toast};

use crate::state::Sidebar;

#[derive(PartialEq)]
pub enum Target {
    Sidebar,
    Thread(ThreadRef),
}

pub fn sidebar(app: &App, content: El) -> El {
    let active = app.get::<Sidebar>().drop_target == Some(Target::Sidebar);
    content
        .on_drop_hover(|app: &mut App, over, tx: &mut Tx| {
            app.get_mut::<Sidebar>().drop_target = over.then_some(Target::Sidebar);
            tx.instant();
        })
        .on_drop_files(|app: &mut App, paths: &[PathBuf], tx: &mut Tx| {
            receive(app, tx, paths, None);
        })
        .children(active.then(|| {
            let c = &app.colors;
            col()
                .key("sidebar-folder-drop")
                .pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0))
                .inert()
                .radius(12.0)
                .fill(c.canvas.alpha(0.94))
                .border(1.0, c.accent.alpha(0.7))
                .center()
                .items_center()
                .gap(8.0)
                .child(icon(Icon::FolderPlus, 20.0).color(c.text_muted))
                .child(
                    text(t(app, "Drop folders to add projects", &[]))
                        .font(font::ROW_MEDIUM)
                        .color(c.text),
                )
        }))
}

pub fn row(app: &App, row: El, thread: &ThreadRef, draft: Option<Id>) -> El {
    let active =
        matches!(&app.get::<Sidebar>().drop_target, Some(Target::Thread(at)) if at == thread);
    let (hover, drop) = (thread.clone(), thread.clone());
    row.on_drop_hover(move |app: &mut App, over, tx: &mut Tx| {
        app.get_mut::<Sidebar>().drop_target = over.then(|| {
            if tx
                .drag_paths()
                .is_some_and(|paths| !paths.is_empty() && paths.iter().all(|p| p.is_dir()))
            {
                Target::Sidebar
            } else {
                Target::Thread(hover.clone())
            }
        });
        tx.instant();
    })
    .on_drop_files(move |app: &mut App, paths: &[PathBuf], tx: &mut Tx| {
        receive(app, tx, paths, Some((&drop, draft.as_ref())));
    })
    .children(active.then(|| {
        el().key("file-drop")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .inert()
            .radius(8.0)
            .fill(app.colors.accent_faint())
            .border(1.0, app.colors.accent)
    }))
}

fn receive(
    app: &mut App,
    tx: &mut Tx,
    paths: &[PathBuf],
    target: Option<(&ThreadRef, Option<&Id>)>,
) {
    app.get_mut::<Sidebar>().drop_target = None;
    let (folders, files): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|path| path.is_dir());
    if !files.is_empty() {
        if let Some((thread, draft)) = target {
            let thread = if let Some(project) = draft {
                t3_composer::new_thread(app, tx, &thread.environment, project)
            } else {
                app.emit(tx, Navigate(Route::Thread(thread.clone())));
                crate::navigate::open_thread_of(app).unwrap_or(thread).clone()
            };
            app.emit(tx, AttachFiles { thread, paths: files });
        } else {
            let title = t(app, "Only folders can be added as projects", &[]);
            let hint = t(app, "Drop files on a thread to attach them.", &[]);
            toast(app, tx, Toast::info(title).description(hint));
        }
    }
    if folders.is_empty() {
        return;
    }
    let local = app
        .get::<Store>()
        .shells()
        .find(|(id, shell)| {
            shell.is_loaded() && app.environments.contains_key(*id) && server::is_local(id)
        })
        .map(|(id, _)| id.clone());
    let Some(environment) = local else {
        let title = t(app, "This computer's server is not connected yet", &[]);
        let hint = t(app, "Try again when it connects.", &[]);
        return toast(app, tx, Toast::error(title).description(hint));
    };
    for path in folders {
        let folder = path.components().collect::<PathBuf>().to_string_lossy().into_owned();
        app.emit(tx, t3_native::OpenFolder { environment: environment.clone(), folder });
    }
}
