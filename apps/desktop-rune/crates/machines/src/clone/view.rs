//! The dialog that says what is cloned, to where, and which files come along.

use std::collections::BTreeMap;

use rune::{El, ScrollSpec, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, Segmented, Toggle, font, icon, input,
    labelled, machine_icon,
};

use super::{
    Clones, Cloning, DIALOG, FILES_LIMIT, File, clones, dismissed, fits, form, searched, submit,
};
use crate::handoff::kind;
use crate::words::bytes;

pub fn dialog(app: &App) {
    let state = app.get::<Clones>();
    let Some(it) = state.shown.and_then(|id| state.all.get(&id)) else { return };
    let identity = it.project.repository_identity.as_ref();
    let name = identity.and_then(|it| it.display_name.as_ref()).unwrap_or(&it.project.title);
    let words = "Clone {name} and bring the local files git does not track.";
    Dialog::new(DIALOG, t!(app, "Add to another machine"))
        .description(t(app, words, &[("name", name.as_str().into())]))
        .width(576.0)
        .on_close(dismissed)
        .build(app, |dialog| {
            let label = t!(app, "Folder on {machine}", machine = it.machine.as_str());
            let folder = input(&state.folder, label.clone(), FieldSize::Md)
                .on_edit(|app: &mut App| &mut clones(app).folder)
                .on_submit(submit)
                .disabled(it.busy)
                .build(&app.kit);
            let go = if it.busy {
                t!(app, "Starting…")
            } else {
                t!(app, "Clone to {machine}", machine = it.machine.as_str())
            };
            let error = it.error.clone().map(|why| {
                text(why).font(font::BODY).color(app.colors.error).wrap_anywhere().role("alert")
            });
            let body = col()
                .w_full()
                .gap(16.0)
                .child(route(app, it))
                .child(protocol(app, it))
                .child(labelled(app, label, folder, None))
                .children(it.lists_files.then(|| files(app, it)))
                .children(error);
            dialog.child(body).cancel(t!(app, "Cancel")).action(
                Button::new(go)
                    .key("clone-start")
                    .primary()
                    .disabled(it.busy || it.waits())
                    .on_press(submit),
            )
        });
}

/// From here, over git, to there.
fn route(app: &App, it: &Cloning) -> El {
    let c = &app.colors;
    let side = |environment: &str, name: String, folder: String| {
        let name = row()
            .gap(6.0)
            .items_center()
            .child(machine_icon(app, kind(app, environment), 14.0))
            .child(text(name).font(font::BODY_MEDIUM).color(c.text).truncate());
        let folder = text(folder).font(font::MONO).color(c.text_muted).truncate().elide_middle();
        col().grow(1.0).w(0.0).gap(4.0).child(name).child(folder)
    };
    let from = &it.thread.environment;
    let label = app.environments.get(from).map(|it| it.label.clone());
    let label = label.unwrap_or_else(|| t!(app, "This machine"));
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);
    let count = it.picked.as_ref().map_or(0, BTreeMap::len);
    let brings = match count {
        0 => t!(app, "no files"),
        _ => {
            let words = "{count, plural, one {+ {count} file} other {+ {count} files}}";
            t(app, words, &[("count", count.into())])
        }
    };
    let middle = col()
        .w(96.0)
        .items_center()
        .child(small("git clone".into()))
        .child(icon(Icon::ArrowRight, 14.0).color(c.text_muted))
        .child(small(brings));
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(side(from, label, it.project.workspace_root.clone()))
        .child(middle)
        .child(side(&it.to, it.machine.clone(), app.get::<Clones>().folder.text.clone()))
}

fn protocol(app: &App, it: &Cloning) -> El {
    let c = &app.colors;
    let pick = (it.addresses.len() > 1).then(|| {
        Segmented::new("clone-protocol", &["SSH", "HTTPS"], it.address)
            .disabled(it.busy)
            .on_change(|app, address, tx| {
                if let Some(it) = form(app) {
                    (it.address, it.error) = (address, None);
                }
                tx.animated();
            })
            .build(app)
    });
    col()
        .w_full()
        .gap(6.0)
        .items_start()
        .child(text(t!(app, "Clone over")).font(font::BODY_MEDIUM).color(c.text))
        .children(pick)
        .child(
            text(it.addresses[it.address].clone())
                .font(font::MONO)
                .color(c.text_muted)
                .truncate()
                .w_full(),
        )
}

fn files(app: &App, it: &Cloning) -> El {
    let c = &app.colors;
    let quiet = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap().w_full();
    let empty = BTreeMap::new();
    let picked = it.picked.as_ref().unwrap_or(&empty);
    let listing = it.files.as_ref().and_then(|it| it.as_ref().ok());
    let shown = listing.map_or(&[][..], |it| &it.files);
    let all = shown.iter().filter(|it| fits(it)).all(|it| picked.contains_key(&it.path));
    let title = text(t!(app, "Copy ignored files")).font(font::BODY_MEDIUM).color(c.text).grow(1.0);
    let mut head = row().w_full().h(28.0).gap(8.0).items_center().child(title);
    if shown.iter().any(fits) {
        let size: u64 = picked.values().sum();
        let mut count = t!(app, "{count} picked", count = picked.len());
        if size > 0 {
            count = format!("{count} \u{b7} {}", bytes(app, size));
        }
        let every = if all { t!(app, "None") } else { t!(app, "All") };
        let every = Button::new(every)
            .key("clone-all")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .disabled(it.busy)
            .on_press(move |app, tx| {
                pick_shown(app, !all);
                tx.animated();
            });
        head =
            head.child(text(count).font(font::SMALL).color(c.text_muted)).child(every.build(app));
    }
    let cut = listing.is_some_and(|it| it.truncated);
    let state = app.get::<Clones>();
    let typed = !state.query.text.is_empty();
    let search = (it.searches_files && (cut || typed)).then(|| {
        let label = t!(app, "Search ignored files");
        t3_ui::search_input(&state.query, label, FieldSize::Sm)
            .on_edit(|app: &mut App| &mut clones(app).query)
            .on_change(searched)
            .build(&app.kit)
    });
    let body = match &it.files {
        None => quiet(t!(app, "Finding ignored files…")),
        Some(Err(why)) => quiet(why.clone()).color(c.error),
        Some(Ok(list)) if list.files.is_empty() && typed => {
            quiet(t!(app, "No ignored files match."))
        }
        Some(Ok(list)) if list.files.is_empty() => quiet(t!(app, "No ignored files to copy.")),
        Some(Ok(list)) => {
            let full = picked.len() >= FILES_LIMIT;
            let rows = list.files.iter().map(|file| {
                let on = picked.contains_key(&file.path);
                line(app, file, on, it.busy || (full && !on))
            });
            t3_ui::settings_card(app)
                .key("clone-files")
                .w_full()
                .max_h(208.0)
                .scroll(ScrollSpec::default())
                .child(col().w_full().py(4.0).children(rows))
        }
    };
    let first = cut.then(|| {
        let words = if it.searches_files {
            "Showing the first {count} files. Search to find the rest."
        } else {
            "Showing the first {count} files."
        };
        quiet(t(app, words, &[("count", shown.len().into())]))
    });
    let note = "Files are copied after the clone finishes. Folders git ignores whole, like node_modules, are left out.";
    col()
        .w_full()
        .gap(6.0)
        .child(head)
        .children(search)
        .child(body)
        .children(first)
        .child(quiet(t(app, note, &[])))
}

fn line(app: &App, file: &File, on: bool, disabled: bool) -> El {
    let c = &app.colors;
    let size = if fits(file) { bytes(app, file.byte_length) } else { t!(app, "Over 1 MB") };
    let picked = file.clone();
    let tick = Toggle::new(format!("clone-file-{}", file.path), file.path.clone(), on)
        .hide_label()
        .disabled(disabled || !fits(file))
        .on_change(move |app, on, tx| {
            if let Some(files) = form(app).and_then(|it| it.picked.as_mut()) {
                if on {
                    files.insert(picked.path.clone(), picked.byte_length);
                } else {
                    files.remove(&picked.path);
                }
            }
            tx.animated();
        })
        .checkbox(app);
    row()
        .w_full()
        .px(10.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .child(tick)
        .child(text(file.path.clone()).font(font::MONO).color(c.text).truncate().grow(1.0).w(0.0))
        .child(text(size).font(font::SMALL).color(c.text_muted))
}

/// Takes or drops every file in the list, up to as many as may be copied.
fn pick_shown(app: &mut App, on: bool) {
    let Some(it) = form(app) else { return };
    let Some(Ok(listing)) = &it.files else { return };
    let picked = it.picked.get_or_insert_default();
    for file in listing.files.iter().filter(|it| fits(it)) {
        if !on {
            picked.remove(&file.path);
        } else if picked.len() < FILES_LIMIT {
            picked.insert(file.path.clone(), file.byte_length);
        }
    }
}
