//! Project, where the thread came from, and its name, which is also the button for its menu.

use std::time::Duration;

use rune::{El, Key, KeyEvent, TextEdit, Tx, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_store::{Id, Project, Relationship, Store, Thread};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, Toast, font, icon, input, toast};

use crate::{Header, Width, current, thread_menu};

const TITLE: &str = "thread-title";
const FIELD: &str = "thread-title-field";
const DOUBLE: Duration = Duration::from_millis(500);

pub fn is_renaming(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Header>().rename.as_ref().is_some_and(|(renaming, _)| renaming == thread)
}

pub fn start_rename(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(found) = app.get::<Store>().thread(thread) else { return };
    let mut edit = TextEdit::new(found.title.clone());
    (edit.anchor, edit.focus) = (0, edit.text.len());
    t3_ui::close(app, tx, thread_menu::MENU);
    app.get_mut::<Header>().rename = Some((thread.clone(), edit));
    // The menu gives focus back as it closes; this comes after.
    tx.focus_when_shown(FIELD, false);
}

fn commit(app: &mut App, tx: &mut Tx) {
    let Some((thread, edit)) = app.get_mut::<Header>().rename.take() else { return };
    let title = edit.text.trim();
    let unchanged = app.get::<Store>().thread(&thread).is_none_or(|found| found.title == title);
    if title.is_empty() || unchanged {
        return;
    }
    t3_store::rename(app, tx, &thread, title, |app, tx, result| {
        if result.is_err() {
            let title = t(app, "Failed to rename thread", &[]);
            let why = t(app, "An error occurred.", &[]);
            toast(app, tx, Toast::error(title).description(why));
        }
    });
}

pub fn crumbs(
    app: &App,
    reference: &ThreadRef,
    thread: &Thread,
    project: &Project,
    width: Width,
) -> El {
    let slash =
        |key: &str| text("/").key(key).font(font::BODY).color(app.colors.text_faint).a11y_hidden();
    let mut crumbs = row()
        .key("crumbs")
        .min_w(0.0)
        .shrink()
        .gap(if width == Width::Wide { 8.0 } else { 6.0 })
        .items_center();
    if width > Width::Narrow {
        crumbs = crumbs
            .child(project_crumb(app, reference, project, width))
            .child(slash("project-slash"));
        if let Some(origin) = origin(app, reference, thread) {
            crumbs = crumbs.child(origin.crumb(app)).child(slash("origin-slash"));
        }
    }
    let rename = app.get::<Header>().rename.as_ref();
    let name = match rename.filter(|(renaming, _)| renaming == reference) {
        Some((_, edit)) => rename_field(app, edit),
        None => title(app, thread),
    };
    crumbs.child(name).children(origin_badge(app, thread).filter(|_| width == Width::Wide))
}

fn project_crumb(app: &App, reference: &ThreadRef, project: &Project, width: Width) -> El {
    let label = t3_prefs::t!(app, "New thread in {project}", project = project.title.clone());
    let icon = t3_images::project(app, &reference.environment, project, 14.0);
    let button = if width == Width::Wide {
        Button::new(project.title.clone())
    } else {
        Button::icon(Icon::Folder, project.title.clone())
    };
    button
        .key("project-crumb")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .lead_el(icon)
        .tooltip(label.clone())
        .on_press(|app, tx| {
            app.run_command("chat.new", tx);
        })
        .build(app)
        .label(label)
        .min_w(28.0)
        .max_w(180.0)
        .shrink()
}

fn title(app: &App, thread: &Thread) -> El {
    let c = &app.colors;
    let label = t3_prefs::t!(app, "Thread actions for {title}", title = thread.title.clone());
    let chevron = icon(Icon::ChevronDown, 14.0).color(c.text_muted);
    let shown = t3_ui::is_open(app, thread_menu::MENU);
    row()
        .key(TITLE)
        .hover_group()
        .min_w(48.0)
        .shrink()
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.row_highlight)
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .expanded(shown)
        .child(
            text(thread.title.clone())
                .key("name")
                .font(font::BODY_MEDIUM)
                .color(c.text)
                .truncate()
                .help_when_truncated(thread.title.clone())
                .shrink(),
        )
        .child(chevron.key("chevron").group_opacity(if shown { 1.0 } else { 0.0 }, 1.0))
        .on_press(|_: &mut App, tx: &mut Tx| {
            tx.read_layout::<App>(TITLE, |app, rect, tx| {
                if let Some(rect @ [x, y, _, height]) = rect {
                    app.get_mut::<Header>().pressed = Some(rect);
                    t3_ui::after(app, DOUBLE, |app, tx| {
                        app.get_mut::<Header>().pressed = None;
                        tx.animated();
                    });
                    t3_ui::open_menu_at(app, tx, thread_menu::MENU, [x, y + height + 4.0]);
                }
            });
        })
}

/// The first press of a double click opens the menu, which then covers the title, so this lies over
/// both to catch the second. Build it after the menu.
pub fn second_press(app: &App, reference: &ThreadRef) {
    let Some([x, y, width, height]) = app.get::<Header>().pressed else { return };
    if !t3_ui::is_open(app, thread_menu::MENU) {
        return;
    }
    let thread = reference.clone();
    let cover = el()
        .key("thread-title-cover")
        .modal_exempt(true)
        .absolute(x, y)
        .size(width, height)
        .a11y_hidden()
        .on_press(move |app: &mut App, tx: &mut Tx| {
            t3_ui::close(app, tx, thread_menu::MENU);
            start_rename(app, tx, &thread);
        });
    app.popups(|layer| layer.push(cover));
}

fn rename_field(app: &App, edit: &TextEdit) -> El {
    let field = input(edit, t(app, "Thread title", &[]), FieldSize::Compact)
        .on_edit_opt(|app: &mut App| app.get_mut::<Header>().rename.as_mut().map(|(_, it)| it))
        .on_submit(commit)
        .on_blur(commit)
        .on_key_preview(|app: &mut App, event: &KeyEvent, _: &mut Tx| {
            let cancel = event.key == Key::Escape;
            if cancel {
                app.get_mut::<Header>().rename = None;
            }
            cancel
        })
        .text_style(font::BODY_MEDIUM)
        .build(&app.kit);
    row().key(FIELD).w(320.0).min_w(80.0).shrink().no_window_drag().child(field)
}

/// The thread this one was started from.
struct Origin {
    thread: ThreadRef,
    title: String,
    forked: bool,
}

impl Origin {
    fn crumb(self, app: &App) -> El {
        let tip = if self.forked {
            t3_prefs::t!(app, "Forked from {title}", title = self.title.clone())
        } else {
            t3_prefs::t!(app, "Open parent thread: {title}", title = self.title.clone())
        };
        Button::new(self.title)
            .key("origin-crumb")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Compact)
            .tooltip(tip.clone())
            .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(self.thread.clone()))))
            .build(app)
            .label(tip)
            .min_w(28.0)
            .max_w(180.0)
            .shrink()
    }
}

fn origin(app: &App, reference: &ThreadRef, thread: &Thread) -> Option<Origin> {
    let lineage = &thread.lineage;
    let parent = || lineage.parent_thread_id.clone();
    let here = |id: Id| ThreadRef { environment: reference.environment.clone(), thread: id };
    let (target, given, forked) = if lineage.side_chat {
        (here(lineage.side_chat_context_thread_id.clone().or_else(parent)?), None, false)
    } else if lineage.relationship_to_parent == Some(Relationship::Subagent) {
        (here(parent()?), None, false)
    } else if let Some(from) = &thread.delegated_from {
        let environment = from.environment_id.clone();
        let environment = environment.unwrap_or_else(|| reference.environment.clone());
        (ThreadRef { environment, thread: from.thread_id.clone() }, from.title.clone(), false)
    } else {
        let fork = thread.forked_from.as_ref();
        let run = fork.filter(|fork| &*fork.kind == "run").and_then(|fork| fork.thread_id.clone());
        let is_fork = fork.is_some() || lineage.relationship_to_parent == Some(Relationship::Fork);
        (here(run.or_else(|| parent().filter(|_| is_fork))?), None, true)
    };
    let known = app.get::<Store>().thread(&target).map(|thread| thread.title.clone());
    let fallback = if forked { "Source thread" } else { "Parent thread" };
    let title = known.or(given).unwrap_or_else(|| t(app, fallback, &[]));
    (current(app) != Some(&target)).then_some(Origin { thread: target, title, forked })
}

fn origin_badge(app: &App, thread: &Thread) -> Option<El> {
    let origin = &thread.link_origin.as_ref()?.label;
    let tip = t3_prefs::t!(
        app,
        "Started by an agent on {origin} through a linked environment.",
        origin = origin.clone()
    );
    let label = t3_prefs::t!(app, "From {origin}", origin = origin.clone());
    let words = text(label).font(font::TINY_MEDIUM).color(app.colors.text_muted).truncate();
    let badge = row().key("origin-badge").px(6.0).py(2.0).radius(4.0).max_w(160.0).shrink();
    Some(badge.fill(app.colors.row_highlight).help(tip).child(words.shrink()))
}
