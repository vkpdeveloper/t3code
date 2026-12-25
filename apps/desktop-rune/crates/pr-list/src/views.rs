//! Saved views: a search, filters and a sort order under a name.

use rune::{El, TextEdit, Tx};
use t3_core::App;
use t3_prefs::{now_ms, t};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, MenuItem, Placement, close, input,
    labelled, menu, open,
};

use crate::load;
use crate::model::Involvement;
use crate::prefs::store_views;
use crate::state::{Naming, set_prefs, state, state_mut};

const DIALOG: &str = "pull-request-view-name";

pub fn button(app: &App, words: bool) -> El {
    let list = state(app);
    let current = list.views.current(&list.prefs);
    let name = match current {
        Some((view, modified)) => format!("{}{}", view.name, if modified { "*" } else { "" }),
        None => t(app, "Views", &[]),
    };
    let trigger = if words {
        Button::new(name).lead(Icon::Bookmark).kind(ButtonKind::GhostMuted).chevron()
    } else {
        Button::icon(Icon::Bookmark, name)
    };
    let trigger = trigger.size(ButtonSize::Sm).build(app).max_w(200.0);
    menu(app, "pull-request-views", trigger, |menu| {
        let views = list.views.all.iter().map(|view| {
            let id = view.id.clone();
            let on = current.is_some_and(|(held, modified)| held.id == view.id && !modified);
            MenuItem::new(view.name.clone())
                .key(view.id.clone())
                .radio(on)
                .on_select(move |app, tx| show(app, tx, &id))
        });
        let mut menu = menu.placement(Placement::BottomEnd).items(views);
        if !list.views.all.is_empty() {
            menu = menu.separator();
        }
        menu = menu.item(
            MenuItem::new(t(app, "Save current view…", &[]))
                .icon(Icon::Plus)
                .on_select(|app, tx| ask_name(app, tx, None)),
        );
        let Some((view, modified)) = current else { return menu };
        let (update, rename, delete) = (view.id.clone(), view.id.clone(), view.id.clone());
        menu.maybe(modified.then(|| {
            MenuItem::new(t(app, "Update saved view", &[])).icon(Icon::RotateCcw).on_select(
                move |app, _| {
                    let prefs = state(app).prefs.clone();
                    state_mut(app).views.edit(&update, |view| view.preferences = prefs);
                    keep(app);
                },
            )
        }))
        .item(
            MenuItem::new(t(app, "Rename view…", &[]))
                .icon(Icon::PenLine)
                .on_select(move |app, tx| ask_name(app, tx, Some(rename.clone()))),
        )
        .item(
            MenuItem::new(t(app, "Delete view", &[])).icon(Icon::Trash2).danger().on_select(
                move |app, _| {
                    state_mut(app).views.delete(&delete);
                    keep(app);
                },
            ),
        )
    })
}

fn keep(app: &mut App) {
    let views = state(app).views.all.clone();
    store_views(app, &views);
}

fn show(app: &mut App, tx: &mut Tx, id: &str) {
    let Some(prefs) = state_mut(app).views.pick(id) else { return };
    let list = state_mut(app);
    list.search = TextEdit::new(&prefs.q);
    list.sent = prefs.q.clone();
    list.turn += 1;
    set_prefs(app, tx, |held| *held = prefs);
}

fn ask_name(app: &mut App, tx: &mut Tx, renames: Option<String>) {
    let list = state_mut(app);
    let old = renames.as_ref().and_then(|id| list.views.all.iter().find(|view| view.id == *id));
    let name = TextEdit::new(old.map_or("", |view| &view.name));
    list.naming = Naming { name, renames, tried: false };
    open(app, tx, DIALOG);
}

fn save(app: &mut App, tx: &mut Tx) {
    // What is typed counts, even if the list has not caught up with it.
    load::submit(app, tx);
    let list = state_mut(app);
    let (name, renames) = (list.naming.name.text.clone(), list.naming.renames.clone());
    if list.views.refuse(&name, renames.as_deref()).is_some() {
        list.naming.tried = true;
        tx.animated();
        return;
    }
    match renames {
        Some(id) => list.views.edit(&id, |view| view.name = name.trim().to_owned()),
        None => list.views.save(&name, list.prefs.clone(), now_ms()),
    }
    keep(app);
    close(app, tx, DIALOG);
}

pub fn dialog(app: &App) {
    let list = state(app);
    let naming = &list.naming;
    let renaming = naming.renames.is_some();
    let title = if renaming { "Rename PR view" } else { "Save PR view" };
    let mut dialog = Dialog::new(DIALOG, t(app, title, &[]));
    if !renaming {
        let words = "Save your search, filters, and sort order on this device.";
        dialog = dialog.description(t(app, words, &[]));
    }
    dialog.width(420.0).build(app, |dialog| {
        let label = t(app, "View name", &[]);
        let refused = naming.tried.then(|| {
            list.views
                .refuse(&naming.name.text, naming.renames.as_deref())
                .map(|why| t(app, why, &[]))
        });
        let refused = refused.flatten();
        let hint = if list.prefs.involvement == Involvement::Reviewing {
            t(app, "PRs Requesting My Review", &[])
        } else {
            String::new()
        };
        let field = input(&naming.name, label.clone(), FieldSize::Md)
            .placeholder(hint)
            .on_edit(|app: &mut App| &mut state_mut(app).naming.name)
            .on_submit(save)
            .invalid(refused.is_some())
            .autofocus()
            .build(&app.kit)
            .key("pull-request-view-field")
            .w_full();
        dialog
            .child(labelled(app, &label, field, refused.as_deref()))
            .cancel(t(app, "Cancel", &[]))
            .action(Button::new(t(app, "Save", &[])).primary().on_press(save))
    });
}
