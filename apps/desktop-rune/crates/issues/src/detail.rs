//! One issue: its title, description and properties, above its activity.

use rune::{Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, Route, ThreadRef};
use t3_markdown::markdown;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Empty, FieldSize, Icon, MenuItem, Tone, busy, collapsible,
    copy_button, font, icon, input, menu, motion, notice, open_link, pull_request_mark, text_area,
};

use crate::activity::{activity, reactions};
use crate::candidates::PickButton;
use crate::detail_state::{
    DetailKey, Editing, Issue, PickKind, commit_picks, edit_body, edit_title, held, held_mut,
    move_to, pick, picked, read, save_body, save_title, shown,
};
use crate::model::{Detail, LinkedPullRequest, Summary};
use crate::parts::{chip, faint, note, open_beside, person, property, state_glyph, text_link};
use crate::state::{issues, issues_mut, listed, scope_of};
use crate::threads;
use crate::words::{
    Access, access, day_range, key_names_scope, priority_mark, state_mark, tracker_name,
};

/// Left and right of everything in the detail.
pub const PAD: f32 = 20.0;
/// From here on the properties have a column of their own.
const WIDE: f32 = 860.0;
/// The widest the words and the conversation get.
pub const READABLE: f32 = 760.0;
const SIDE: f32 = 248.0;

/// Why this issue cannot be written to at all.
pub fn blocked(app: &App, detail: &Detail) -> Option<String> {
    let words = "This issue is outside every project's own scope, so it is read-only here.";
    (!detail.writable).then(|| t(app, words, &[]))
}

/// The issue at `key`, beside `thread` when it is open in a thread's panel.
pub fn view(app: &App, cx: &mut Cx<App>, key: &DetailKey, thread: Option<&ThreadRef>) -> El {
    let at = key.clone();
    let id = format!("issue {} {}", key.0, key.1);
    let wide = cx.layout_with(&id, |[_, _, width, _]| width >= WIDE);
    let wide = wide.unwrap_or_else(|| cx.window_width() >= WIDE);
    let frame = col()
        .key(id)
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| shown(app, tx, &at));
    let Some(issue) = held(app, key) else { return frame };
    let Some(detail) = &issue.detail else {
        return frame.child(unread(app, key, issue));
    };
    threads::dialog(app, key);
    let access = access(detail);
    let thread = thread.filter(|thread| thread.environment == key.0);

    let failure = issue.failure.as_ref().filter(|_| !issue.loading).map(|reason| {
        let title = t(app, "Could not refresh this issue", &[]);
        notice(app, Tone::Error, format!("{title}: {reason}"), None)
    });
    let head = col()
        .w_full()
        .pt(12.0)
        .gap(6.0)
        .child(top_row(app, key, issue, detail, thread))
        .children(failure)
        .child(title(app, key, issue, detail, access.edit))
        .child(meta(app, detail));
    let description = description(app, cx, key, issue, detail, &access, thread);
    let linked = (!detail.linked_pull_requests.is_empty()).then(|| {
        let rows = detail.linked_pull_requests.iter();
        let rows = rows.map(|link| pull_request(app, key, link, &detail.issue.scope, thread));
        let title = t(app, "Linked pull requests", &[]);
        section(app, "linked", &title, None, el().w_full().child(col().mx(-8.0).children(rows)))
    });
    let about = properties(app, key, issue, detail, &access, wide);
    let (above, beside) = if wide { (None, Some(about)) } else { (Some(about), None) };
    let main = col()
        .gap(16.0)
        .children(above)
        .child(description)
        .children(attachments(app, detail))
        .children(linked)
        .child(activity(app, cx, key, issue, detail, &access, thread));
    let body = row()
        .w_full()
        .gap(48.0)
        .items_start()
        .justify_between()
        .child(main.grow(1.0).w(0.0).max_w(if wide { READABLE } else { f32::INFINITY }))
        .children(beside.map(|about| about.w(SIDE).pt(6.0)));
    let content = col().w_full().px(PAD).pb(24.0).gap(16.0).child(head).child(body);
    let scroller = col()
        .key("issue-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(content);
    let composer = detail
        .capabilities
        .comment
        .then(|| crate::composer::view(app, key, issue, detail, access.comment));
    frame.child(scroller).children(composer)
}

/// Loading, or why it did not load.
fn unread(app: &App, key: &DetailKey, issue: &Issue) -> El {
    let listed = listed(app, key);
    let Some(reason) = issue.failure.as_ref().filter(|_| !issue.loading) else {
        // What the list knows stands in, so opening an issue does not blink.
        let known = listed.map(|row| {
            let issue = &row.entry.issue;
            col()
                .w_full()
                .px(PAD)
                .pt(46.0)
                .gap(8.0)
                .child(text(issue.title.clone()).font(font::HEADING).wrap())
                .child(faint(app, issue.scope.clone()))
        });
        let wait = row().px(PAD).child(busy(app, t(app, "Loading…", &[])));
        return col().w_full().gap(16.0).children(known).child(wait);
    };
    let tracker = issue.reference.as_ref().map_or("", |reference| &reference.tracker);
    let (again, url) = (key.clone(), key.1.clone());
    let retry = Button::new(t(app, "Try again", &[]))
        .key("retry-issue")
        .lead(Icon::RefreshCw)
        .kind(ButtonKind::Outline)
        .on_press(move |app, tx| read(app, tx, &again, true));
    let empty = Empty::new(t(app, "Could not load this issue", &[]))
        .description(reason.clone())
        .icon(Icon::CircleDot)
        .tone(Tone::Error)
        .compact()
        .action(retry);
    if tracker.is_empty() {
        return empty.build(app);
    }
    let label = t(app, "Open on {provider}", &[("provider", tracker_name(tracker).into())]);
    let open = Button::new(label)
        .key("open-issue-host")
        .lead(Icon::ExternalLink)
        .kind(ButtonKind::Ghost)
        .on_press(move |app, tx| open_link(app, tx, &url));
    empty.action(open).build(app)
}

fn top_row(
    app: &App,
    key: &DetailKey,
    held: &Issue,
    detail: &Detail,
    thread: Option<&ThreadRef>,
) -> El {
    let issue = &detail.issue;
    let (_, color) = state_mark(app, &issue.state);
    let url = issue.url.clone();
    let words =
        [("issue", (&issue.display_key).into()), ("provider", tracker_name(&issue.tracker).into())];
    let link = text_link(
        app,
        "issue-link-out".into(),
        issue.display_key.clone(),
        font::SMALL_MEDIUM,
        color,
        move |app, tx| open_link(app, tx, &url),
    )
    .help(t(app, "Open {issue} on {provider}", &words));
    let at = key.clone();
    let refresh = Button::icon(Icon::RefreshCw, t(app, "Refresh issue", &[]))
        .key("refresh-issue")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .disabled(held.loading)
        .on_press(move |app, tx| read(app, tx, &at, true))
        .build(app);
    row()
        .w_full()
        .h(28.0)
        .gap(6.0)
        .items_center()
        .children((!key_names_scope(issue)).then(|| faint(app, issue.scope.clone())))
        .child(link)
        .child(icon(Icon::ExternalLink, 10.0).color(color))
        .child(el().grow(1.0))
        .children(threads::buttons(app, key, thread))
        .child(refresh)
}

fn title(app: &App, key: &DetailKey, held: &Issue, detail: &Detail, can_edit: bool) -> El {
    let c = &app.colors;
    let Some(Editing { text: edit, saving }) = &held.title else {
        let at = key.clone();
        let pencil = can_edit.then(|| {
            let edit = Button::icon(Icon::Pencil, t(app, "Edit title", &[]))
                .key("edit-title")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .on_press(move |app, tx| edit_title(app, tx, &at))
                .build(app);
            motion::reveal_on_hover(edit, "issue-title")
        });
        return row()
            .key("issue-title")
            .w_full()
            .gap(4.0)
            .items_start()
            .hover_group()
            .child(
                text(detail.issue.title.clone())
                    .font(font::TITLE)
                    .color(c.text)
                    .role("heading")
                    .selectable(true)
                    .wrap()
                    .shrink()
                    .grow(1.0),
            )
            .children(pencil);
    };
    let [at, submit, escape, cancel, save] = [(); 5].map(|()| key.clone());
    let field = input(edit, t(app, "Issue title", &[]), FieldSize::Md)
        .on_edit_opt(move |app: &mut App| held_mut(app, &at).title.as_mut().map(|it| &mut it.text))
        .on_submit(move |app: &mut App, tx: &mut Tx| save_title(app, tx, &submit))
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let escapes = event.key == Key::Escape;
            if escapes {
                held_mut(app, &escape).title = None;
                tx.instant();
            }
            escapes
        })
        .disabled(*saving)
        .autofocus()
        .build(&app.kit);
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(
            Button::new(t(app, "Cancel", &[]))
                .key("cancel-title")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Sm)
                .disabled(*saving)
                .on_press(move |app, tx| {
                    held_mut(app, &cancel).title = None;
                    tx.instant();
                })
                .build(app),
        )
        .child(
            Button::new(t(app, "Save", &[]))
                .key("save-title")
                .primary()
                .size(ButtonSize::Sm)
                .busy(*saving)
                .on_press(move |app, tx| save_title(app, tx, &save))
                .build(app),
        )
}

fn meta(app: &App, detail: &Detail) -> El {
    let issue = &detail.issue;
    let ago = |source: &str, iso: &str| {
        let ago = crate::words::ago(app, iso);
        faint(app, t(app, source, &[("0", ago.into())])).help(crate::words::full_time(app, iso))
    };
    row()
        .w_full()
        .min_h(20.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(person(app, issue.author.as_ref(), font::SMALL, app.colors.text))
        .child(ago("opened {0}", &issue.created_at))
        .children(issue.closed_at.as_ref().map(|at| ago("closed {0}", at)))
        .children((!detail.writable).then(|| faint(app, t(app, "Read-only", &[]))))
}

/// A part of the issue that folds away under its name.
pub fn section(
    app: &App,
    key: &'static str,
    title: &str,
    accessory: Option<El>,
    content: El,
) -> El {
    let open = !issues(app).folded.contains(key);
    let content = col().w_full().px(8.0).pt(6.0).child(content);
    let name = format!("issue-{key}");
    // The heading's own padding, so its words line up with the title above.
    col().w_full().mx(-8.0).child(collapsible(
        app,
        &name,
        title,
        open,
        accessory,
        content,
        move |app, tx| {
            let folded = &mut issues_mut(app).folded;
            if !folded.remove(key) {
                folded.insert(key);
            }
            tx.animated();
        },
    ))
}

fn description(
    app: &App,
    cx: &mut Cx<App>,
    key: &DetailKey,
    held: &Issue,
    detail: &Detail,
    access: &Access,
    thread: Option<&ThreadRef>,
) -> El {
    let title = t(app, "Description", &[]);
    let empty = detail.body.trim().is_empty();
    let actions = held.body.is_none().then(|| {
        let (at, from) = (key.clone(), key.clone());
        let copy = (!empty).then(|| {
            let label = t(app, "Copy description", &[]);
            copy_button(app, "copy-description", &label, ButtonSize::Xs, move |app: &App| {
                let detail =
                    crate::detail_state::held(app, &from).and_then(|it| it.detail.as_ref());
                detail.map_or_else(String::new, |detail| detail.body.clone())
            })
        });
        let edit = access.edit.then(|| {
            Button::icon(Icon::Pencil, t(app, "Edit description", &[]))
                .key("edit-description")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .on_press(move |app, tx| edit_body(app, tx, &at))
                .build(app)
        });
        row().gap(2.0).children(copy).children(edit)
    });
    let content = if let Some(editing) = &held.body {
        let [at, save, cancel] = [(); 3].map(|()| key.clone());
        editor(
            app,
            "issue-body",
            &title,
            editing,
            move |app| held_mut(app, &at).body.as_mut(),
            move |app, tx| save_body(app, tx, &save),
            move |app, tx| {
                held_mut(app, &cancel).body = None;
                tx.instant();
            },
        )
    } else if empty {
        note(app, t(app, "No description provided.", &[]))
    } else {
        markdown(app, cx, "issue-body", &detail.body, false, thread)
    };
    let below = detail.reactions.as_ref().map(|all| reactions(app, key, None, all, access.react));
    let content = col().w_full().gap(8.0).child(content).children(below);
    section(app, "description", &title, actions, content)
}

/// A many-line editor with Save and Cancel. Ctrl+Enter saves and Escape gives up.
pub fn editor(
    app: &App,
    key: &str,
    label: &str,
    editing: &Editing,
    edit: impl Fn(&mut App) -> Option<&mut Editing> + 'static,
    save: impl Fn(&mut App, &mut Tx) + Clone + 'static,
    cancel: impl Fn(&mut App, &mut Tx) + Clone + 'static,
) -> El {
    let (saves, gives_up) = (save.clone(), cancel.clone());
    let field = text_area(&editing.text, label, 5, 18)
        .on_edit_opt(move |app: &mut App| edit(app).map(|editing| &mut editing.text))
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            match event.key {
                Key::Escape => gives_up(app, tx),
                Key::Enter if event.mods.cmd || event.mods.ctrl => saves(app, tx),
                _ => return false,
            }
            true
        })
        .disabled(editing.saving)
        .autofocus()
        .build(&app.kit);
    let buttons = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new(t(app, "Cancel", &[]))
                .key(format!("{key}-cancel"))
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Sm)
                .disabled(editing.saving)
                .on_press(cancel)
                .build(app),
        )
        .child(
            Button::new(t(app, "Save", &[]))
                .key(format!("{key}-save"))
                .primary()
                .size(ButtonSize::Sm)
                .busy(editing.saving)
                .on_press(save)
                .build(app),
        );
    col().w_full().gap(8.0).child(field).child(buttons)
}

fn properties(
    app: &App,
    key: &DetailKey,
    held: &Issue,
    detail: &Detail,
    access: &Access,
    wide: bool,
) -> El {
    let c = &app.colors;
    let issue = &detail.issue;
    let wrap = || row().min_w(0.0).shrink().gap(6.0).items_center().flex_wrap();
    let none = |context: &str| {
        let words = t3_prefs::t_in(app, context, "None", &[]);
        text(words).font(font::ROW).color(c.text_faint)
    };
    let picker = |kind: PickKind, name: &'static str, can: bool, denied: &str| {
        let scope = scope_of(held.reference.as_ref()?);
        let (picks, closes) = (key.clone(), key.clone());
        let blocked = (!can).then(|| blocked(app, detail).unwrap_or_else(|| t(app, denied, &[])));
        let button = PickButton {
            key: name,
            kind,
            scope: (key.0.clone(), scope),
            picked: picked(held, kind),
            blocked,
        };
        Some(button.build(
            app,
            move |app, tx, id| pick(app, tx, &picks, kind, id),
            move |app, tx| commit_picks(app, tx, &closes),
        ))
    };

    let labels = wrap()
        .children(issue.labels.is_empty().then(|| none("no labels")))
        .children(issue.labels.iter().map(|label| chip(app, label)))
        .children(
            detail
                .capabilities
                .labels
                .then(|| {
                    let denied = "Changing labels needs triage access on this tracker.";
                    picker(PickKind::Labels, "issue-labels", access.labels, denied)
                })
                .flatten(),
        );
    let assignees = wrap()
        .children(issue.assignees.is_empty().then(|| none("no assignees")))
        .children(
            issue.assignees.iter().map(|it| person(app, Some(it), font::ROW, app.colors.text)),
        )
        .children(
            detail
                .capabilities
                .assignees
                .then(|| {
                    let denied = "Changing assignees needs triage access on this tracker.";
                    picker(PickKind::Assignees, "issue-assignees", access.assignees, denied)
                })
                .flatten(),
        );
    let priority = issue.priority.map(|priority| {
        let (mark, color, name) = priority_mark(app, priority);
        let value = row()
            .gap(6.0)
            .items_center()
            .child(icon(mark, 14.0).color(color))
            .child(text(name).font(font::ROW).color(c.text));
        property(app, Icon::Flag, t(app, "Priority", &[]), value, wide)
    });
    let dates = day_range(app, issue).map(|days| {
        let value = text(days).font(font::ROW).color(c.text);
        property(app, Icon::Calendar, t(app, "Dates", &[]), value, wide)
    });
    col()
        .w_full()
        .gap(if wide { 16.0 } else { 4.0 })
        .child(property(
            app,
            Icon::CircleDot,
            t3_prefs::t_in(app, "issue status, such as Backlog or Done", "State", &[]),
            state_control(app, key, issue, access),
            wide,
        ))
        .child(property(app, Icon::Tag, t(app, "Labels", &[]), labels, wide))
        .child(property(app, Icon::Users, t(app, "Assignees", &[]), assignees, wide))
        .children(priority)
        .children(dates)
}

fn state_control(app: &App, key: &DetailKey, issue: &Summary, access: &Access) -> El {
    let name = issue.state.name.clone();
    let glyph = state_glyph(app, &issue.state, 14.0);
    if access.states.is_empty() {
        let name = text(name).font(font::ROW).color(app.colors.text);
        return row().gap(6.0).items_center().child(glyph).child(name);
    }
    let trigger = Button::new(name.clone())
        .key("issue-state")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .lead_el(glyph)
        .chevron()
        .tooltip(t(app, "Issue state, {state}", &[("state", name.into())]))
        .build(app);
    // Its label lines up with the values below, not its own padding.
    row().ml(-6.0).child(menu(app, "issue-state", trigger, |menu| {
        menu.items(access.states.iter().map(|state| {
            let (to, at) = (state.clone(), key.clone());
            MenuItem::new(state.name.clone())
                .key(state.name.clone())
                .lead(state_glyph(app, state, 14.0))
                .on_select(move |app, tx| move_to(app, tx, &at, to.clone()))
        }))
    }))
}

fn attachments(app: &App, detail: &Detail) -> Option<El> {
    if detail.attachments.is_empty() {
        return None;
    }
    let rows = detail.attachments.iter().map(|file| {
        let url = file.url.clone();
        let name = text_link(
            app,
            format!("attachment {}", file.url),
            file.name.clone(),
            font::ROW,
            app.colors.text,
            move |app, tx| open_link(app, tx, &url),
        );
        row()
            .w_full()
            .h(28.0)
            .gap(8.0)
            .items_center()
            .child(icon(Icon::Paperclip, 14.0).color(app.colors.text_muted))
            .child(name)
    });
    let count = [("count", detail.attachments.len().into())];
    let title = t(app, "Attachments ({count})", &count);
    Some(section(app, "attachments", &title, None, col().w_full().children(rows)))
}

fn pull_request(
    app: &App,
    key: &DetailKey,
    link: &LinkedPullRequest,
    scope: &str,
    thread: Option<&ThreadRef>,
) -> El {
    let c = &app.colors;
    let state = if link.is_draft && link.state == "open" { "draft" } else { &link.state };
    let (mark, color) = pull_request_mark(app, state);
    let repository =
        if link.repository.eq_ignore_ascii_case(scope) { "" } else { &link.repository };
    let (from, url, thread) = (key.clone(), link.url.clone(), thread.cloned());
    row()
        .key(format!("linked {}", link.url))
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .role("button")
        .label(link.title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            open_beside(app, tx, &from, thread.as_ref(), true, &url);
        })
        .child(icon(mark, 14.0).color(color))
        .child(text(link.title.clone()).font(font::ROW).color(c.text).truncate().shrink().grow(1.0))
        .children(link.closes_issue.then(|| faint(app, t(app, "Closes this issue", &[]))))
        .child(faint(app, format!("{repository}#{}", link.number)))
}

/// The thread whose panel is showing, when it is on this server.
pub fn thread_beside(app: &App) -> Option<&ThreadRef> {
    match &app.route {
        Route::Thread(thread) => Some(thread),
        _ => None,
    }
}
