//! A project's name, icon and place in the pickers.

use rune::{El, el, row};
use t3_core::App;
use t3_prefs::{server, t, t_in};
use t3_sidebar_chrome::Member;
use t3_store::ProjectChange;
use t3_ui::{Button, ButtonSize, CONTROL_WIDTH, SettingsRow, Toast, Toggle, toast};

use super::{Chosen, file_picker, icon_picker, is_scratch, update};
use crate::pages::controls::text_field;
use crate::pages::untitled;

const SCRATCH_TITLE: &str = "No project";

pub fn section(app: &App, chosen: &Chosen) -> El {
    let mut rows = vec![name(app, chosen), icon(app, chosen)];
    let can_organise =
        |member: &Member| server::capability(app, &member.environment, "projectOrganization");
    if chosen.group.members.iter().all(can_organise) {
        rows.push(pin(app, chosen));
        rows.push(archive(app, chosen));
    }
    untitled(app, rows).key("project-overview")
}

fn name(app: &App, chosen: &Chosen) -> El {
    let title = chosen.title();
    let members = chosen.members.clone();
    let field = text_field(
        app,
        &format!("project-name:{}", chosen.group.key),
        t(app, "Project name", &[]),
        &title,
        String::new(),
        move |app, typed, tx| {
            let typed = typed.trim();
            if typed.is_empty() {
                let empty = t(app, "Project title cannot be empty", &[]);
                return toast(app, tx, Toast::info(empty));
            }
            let change = ProjectChange { title: Some(typed.to_owned()), ..Default::default() };
            update(app, tx, &members, &change, "Failed to rename project");
        },
    );
    let about = "The shared name for this project group in the sidebar and thread lists.";
    let mut row = SettingsRow::new("project-name", t(app, "Name", &[]))
        .description(t(app, about, &[]))
        .control(el().w(CONTROL_WIDTH).child(field));
    let scratch = chosen.members.iter().all(|member| is_scratch(app, member));
    if scratch && chosen.members.iter().any(|member| member.project.title != SCRATCH_TITLE) {
        let members = chosen.members.clone();
        row = row.on_reset(move |app, tx| {
            let change = ProjectChange { title: Some(SCRATCH_TITLE.into()), ..Default::default() };
            update(app, tx, &members, &change, "Failed to rename project");
        });
    }
    row.build(app)
}

fn icon(app: &App, chosen: &Chosen) -> El {
    let first = &chosen.members[0].project;
    let about = match &first.project_icon {
        Some(icon) => {
            let shown = icon.name.as_ref().or(icon.text.as_ref()).map(|it| it.to_string());
            match (shown, &icon.color) {
                (Some(shown), Some(color)) => format!("{shown} · {color}"),
                _ => icon.emoji.clone().unwrap_or_default(),
            }
        }
        None => first.favicon_path.clone().unwrap_or_else(|| t(app, "Automatic", &[])),
    };
    let (members, title) = (chosen.members.clone(), chosen.title());
    let choose = Button::new(t(app, "Choose icon", &[]))
        .key("project-choose-icon")
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| icon_picker::open(app, tx, &title, &members));
    let (members, title) = (chosen.members.clone(), chosen.title());
    let file = Button::new(t(app, "Choose file", &[]))
        .key("project-choose-file")
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| file_picker::open(app, tx, &title, &members));
    let checkout = (&chosen.members[0].environment, &**first);
    let control = row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(t3_images::group(app, &chosen.title(), [checkout], 20.0))
        .child(choose.build(app))
        .child(file.build(app));
    let mut row = SettingsRow::new("project-icon", t(app, "Project icon", &[]))
        .description(about)
        .control(control);
    let changed = chosen.members.iter().any(|member| {
        !is_scratch(app, member)
            && (member.project.project_icon.is_some() || member.project.favicon_path.is_some())
    });
    if changed {
        let members = chosen.members.clone();
        row = row.on_reset(move |app, tx| {
            let change = ProjectChange {
                project_icon: Some(None),
                favicon_path: Some(None),
                ..Default::default()
            };
            update(app, tx, &members, &change, "Failed to update project icon");
        });
    }
    row.build(app)
}

fn pin(app: &App, chosen: &Chosen) -> El {
    let members = chosen.group.members.clone();
    let toggle = Toggle::new("project-pin-switch", t(app, "Pin project", &[]), chosen.group.pinned)
        .hide_label()
        .on_change(move |app, on, tx| {
            let change = ProjectChange { pinned: Some(on), ..Default::default() };
            let failed = if on { "Failed to pin project" } else { "Failed to unpin project" };
            update(app, tx, &members, &change, failed);
        });
    SettingsRow::new("project-pin", t(app, "Pin", &[]))
        .description(t(app, "Pinned projects come first in project pickers.", &[]))
        .control(toggle.switch(app))
        .build(app)
}

fn archive(app: &App, chosen: &Chosen) -> El {
    let archived = chosen.group.archived;
    let (word, about) = if archived {
        (t(app, "Unarchive", &[]), "Hidden from project pickers. Threads and files are kept.")
    } else {
        (
            t_in(app, "verb, archives a project", "Archive", &[]),
            "Hides the project from project pickers. Threads and files are kept.",
        )
    };
    let members = chosen.group.members.clone();
    let button = Button::new(word).key("project-archive-button").size(ButtonSize::Sm).on_press(
        move |app, tx| {
            let change = ProjectChange { archived: Some(!archived), ..Default::default() };
            let failed =
                if archived { "Failed to unarchive project" } else { "Failed to archive project" };
            update(app, tx, &members, &change, failed);
        },
    );
    SettingsRow::new("project-archive", t(app, "Archive", &[]))
        .description(t(app, about, &[]))
        .control(button.build(app))
        .build(app)
}
