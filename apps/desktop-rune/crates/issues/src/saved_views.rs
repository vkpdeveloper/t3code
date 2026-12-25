//! Filters saved under a name.

use rune::{El, TextEdit, Tx};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_store::new_id;
use t3_ui::{
    Button, ButtonKind, Dialog, FieldSize, Icon, MenuItem, close, input, is_open, labelled, menu,
    open,
};

use crate::filters::{
    Involvement, NameError, SavedView, VIEW_NAME_MAX, chosen_view, view_name_error,
};
use crate::state::{apply_view, issues, issues_mut, save_views};

const DIALOG: &str = "issue-view-name";

/// A view being named: a new one, or `editing`.
#[derive(Default)]
pub struct Naming {
    name: TextEdit,
    editing: Option<String>,
    /// Save was pressed with a name that will not do.
    tried: bool,
}

pub fn button(app: &App) -> El {
    let state = issues(app);
    let chosen = chosen_view(&state.views, state.picked_view.as_deref(), &state.filters);
    let label = match chosen {
        None => t(app, "Views", &[]),
        Some((view, false)) => view.name.clone(),
        Some((view, true)) => format!("{}*", view.name),
    };
    let trigger = Button::new(label)
        .key("issue-views")
        .kind(ButtonKind::Outline)
        .lead(Icon::Bookmark)
        .tooltip(t(app, "Saved issue views", &[]))
        .build(app);
    menu(app, "issue-views", trigger, |menu| {
        let views = state.views.iter().map(|view| {
            let id = view.id.clone();
            let on = chosen.is_some_and(|(it, modified)| it.id == view.id && !modified);
            MenuItem::new(view.name.clone())
                .key(view.id.clone())
                .checked(on)
                .on_select(move |app, tx| apply_view(app, tx, &id))
        });
        let menu = menu.items(views);
        let menu = if state.views.is_empty() { menu } else { menu.separator() };
        let menu = menu.item(
            MenuItem::new(t(app, "Save current view…", &[]))
                .key("save")
                .icon(Icon::Plus)
                .on_select(|app, tx| name(app, tx, None)),
        );
        let Some((view, modified)) = chosen else { return menu };
        let [update, rename, delete] = [(); 3].map(|()| view.id.clone());
        let update = modified.then(|| {
            MenuItem::new(t(app, "Update saved view", &[]))
                .key("update")
                .icon(Icon::Check)
                .on_select(move |app, tx| {
                    let filters = issues(app).filters.clone();
                    save_views(app, tx, |views| {
                        let view = views.iter_mut().find(|view| view.id == update);
                        view.into_iter().for_each(|view| view.preferences = filters.clone());
                    });
                })
        });
        menu.maybe(update)
            .item(
                MenuItem::new(t(app, "Rename view…", &[]))
                    .key("rename")
                    .icon(Icon::Pencil)
                    .on_select(move |app, tx| name(app, tx, Some(rename.clone()))),
            )
            .item(
                MenuItem::new(t(app, "Delete view", &[]))
                    .key("delete")
                    .icon(Icon::Trash2)
                    .danger()
                    .on_select(move |app, tx| {
                        save_views(app, tx, |views| views.retain(|view| view.id != delete));
                    }),
            )
    })
}

fn name(app: &mut App, tx: &mut Tx, editing: Option<String>) {
    let state = issues(app);
    let held = editing.as_ref().and_then(|id| state.views.iter().find(|view| view.id == *id));
    let suggested = match held {
        Some(view) => view.name.clone(),
        None if state.filters.who == Involvement::Assigned => t(app, "Issues Assigned to Me", &[]),
        None => String::new(),
    };
    let naming = Naming { name: TextEdit::new(suggested), editing, tried: false };
    issues_mut(app).naming = Some(naming);
    open(app, tx, DIALOG);
}

fn save(app: &mut App, tx: &mut Tx) {
    let state = issues_mut(app);
    let Some(naming) = &mut state.naming else { return };
    if view_name_error(&naming.name.text, &state.views, naming.editing.as_deref()).is_some() {
        naming.tried = true;
        tx.animated();
        return;
    }
    let name = naming.name.text.trim().to_owned();
    if let Some(id) = naming.editing.clone() {
        save_views(app, tx, |views| {
            let view = views.iter_mut().find(|view| view.id == id);
            view.into_iter().for_each(|view| view.name = name.clone());
        });
    } else {
        let view = SavedView { id: new_id().to_string(), name, preferences: state.filters.clone() };
        state.picked_view = Some(view.id.clone());
        save_views(app, tx, |views| views.push(view));
    }
    close(app, tx, DIALOG);
}

pub fn dialog(app: &App) {
    let state = issues(app);
    let Some(naming) = state.naming.as_ref().filter(|_| is_open(app, DIALOG)) else { return };
    let new = naming.editing.is_none();
    let title = if new { "Save issue view" } else { "Rename issue view" };
    let words = "Save your search, filters, and sort order on this device.";
    let error = view_name_error(&naming.name.text, &state.views, naming.editing.as_deref());
    // An empty field is not wrong until Save is pressed.
    let error = error.filter(|error| naming.tried || *error != NameError::Empty);
    let error = error.map(|error| match error {
        NameError::Empty => t(app, "Enter a name for this view.", &[]),
        NameError::TooLong => {
            let max = tr(app).count(VIEW_NAME_MAX as i64);
            t(app, "Use {max} characters or fewer.", &[("max", max.into())])
        }
        NameError::Taken => t(app, "A view with this name already exists.", &[]),
    });
    Dialog::new(DIALOG, t(app, title, &[])).description(t(app, words, &[])).width(420.0).build(
        app,
        |dialog| {
            let label = t(app, "View name", &[]);
            let field = input(&naming.name, label.clone(), FieldSize::Md)
                .placeholder(t(app, "Issues Assigned to Me", &[]))
                .on_edit(|app: &mut App| &mut issues_mut(app).naming.get_or_insert_default().name)
                .on_submit(save)
                .invalid(error.is_some())
                .autofocus()
                .build(&app.kit);
            let action = Button::new(t(app, "Save", &[])).key("save-view").primary().on_press(save);
            dialog
                .child(labelled(app, label, field, error.as_deref()))
                .cancel(t(app, "Cancel", &[]))
                .action(action)
        },
    );
}
