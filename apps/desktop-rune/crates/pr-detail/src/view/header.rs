//! Repository and number, title, branches, and what to do next.

use rune::{Cursor, El, KeyEvent, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Placement, Tone, brand, copy_marked, font,
    hover_card, icon, input, is_copied, notice, open_link,
};

use super::{Scene, face, faint, menu, merge, muted, stack, stat, state_mark};
use crate::actions::{self, TITLE};
use crate::logic;
use crate::state;
use crate::wire::*;

pub fn header(scene: &Scene) -> El {
    let folded = scene.pr.condensed && scene.pr.title.is_none();
    let details = col()
        .w_full()
        .px(16.0)
        .pt(2.0)
        .pb(10.0)
        .gap(8.0)
        .child(title(scene))
        .child(byline(scene))
        .child(branches(scene));
    col().w_full().child(crumbs(scene, folded)).child(t3_ui::motion::expand(
        "pr-title-block",
        !folded,
        details,
    ))
}

fn crumbs(scene: &Scene, folded: bool) -> El {
    let (app, detail, c) = (scene.app, scene.detail, &scene.app.colors);
    let (_, tone, state) = state_mark(app, detail.state, detail.is_draft);
    let host = t(app, "Open on {host}", &[("host", scene.forge.label().into())]);
    let open = |url: String| move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url);
    let number = text(format!("#{}", detail.number))
        .key("pr-number")
        .font(font::ROW_MEDIUM)
        .color(tone)
        .role("link")
        .label(format!("#{}, {state}", detail.number))
        .help(host)
        .cursor(Cursor::Pointer)
        .on_press(open(detail.url.clone()));
    let place = if folded {
        text(detail.title.clone())
            .key("pr-crumb-title")
            .font(font::ROW_MEDIUM)
            .color(c.text)
            .truncate()
            .shrink()
            .min_w(0.0)
            .transition(motion::rise())
    } else {
        text(detail.repository.clone())
            .key("pr-crumb-repository")
            .font(font::ROW)
            .color(c.text_muted)
            .truncate()
            .shrink()
            .min_w(0.0)
            .hover_group()
            .group_color(c.text)
            .role("link")
            .label(detail.repository.clone())
            .cursor(Cursor::Pointer)
            .on_press(open(scene.pr.link.repository_url.clone()))
            .transition(motion::rise())
    };
    let private = (detail.visibility == Visibility::Private).then(|| {
        icon(Icon::Lock, 12.0)
            .color(c.text_faint)
            .role("img")
            .label("Private")
            .help(scene.t("Private repository"))
    });
    let names = row().grow(1.0).shrink().min_w(0.0).gap(6.0).items_center().child(brand(
        app,
        scene.forge.brand(),
        14.0,
    ));
    let names = if folded {
        names.child(number).child(place)
    } else {
        names.child(place).children(private).child(number)
    };
    row()
        .w_full()
        .h(44.0)
        .pl(16.0)
        .pr(12.0)
        .gap(8.0)
        .items_center()
        .child(names)
        .children(stack::button(scene))
        .children(merge::approve(scene))
        .children(merge::primary(scene))
        .child(menu::button(scene))
}

fn title(scene: &Scene) -> El {
    let (app, detail) = (scene.app, scene.detail);
    let Some(edit) = &scene.pr.title else {
        let pencil = logic::can_edit(detail).then(|| {
            let button = Button::icon(Icon::Pencil, scene.t("Edit title"))
                .key("pr-edit-title")
                .size(ButtonSize::Xs)
                .kind(ButtonKind::GhostMuted)
                .on_press(scene.on(actions::edit_title))
                .build(app);
            t3_ui::motion::reveal_on_hover(button, "pr-title-row")
        });
        return row()
            .key("pr-title-row")
            .w_full()
            .gap(6.0)
            .items_start()
            .hover_group()
            .child(
                text(detail.title.clone())
                    .font(if scene.narrow { font::HEADING } else { font::TITLE })
                    .color(app.colors.text)
                    .wrap()
                    .shrink()
                    .selectable(true),
            )
            .children(pencil);
    };
    let saving = scene.pr.is_busy(TITLE);
    let (typed, saved, stopped) = (scene.key.clone(), scene.key.clone(), scene.key.clone());
    let field = input(edit, "Pull request title", FieldSize::Md)
        .autofocus()
        .disabled(saving)
        .on_edit(move |app: &mut App| title_edit(app, &typed))
        .on_submit(move |app: &mut App, tx: &mut Tx| actions::save_title(app, tx, &saved))
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let leaves = event.key == rune::Key::Escape;
            if leaves {
                stop_title(app, tx, &stopped);
            }
            leaves
        })
        .build(&app.kit);
    row()
        .key("pr-title-edit")
        .w_full()
        .gap(6.0)
        .items_center()
        .child(el().grow(1.0).min_w(0.0).child(field))
        .child(
            Button::new(scene.t("Cancel"))
                .key("pr-title-cancel")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Sm)
                .disabled(saving)
                .on_press(scene.on(stop_title))
                .build(app),
        )
        .child(
            Button::new(scene.t(if saving { "Saving..." } else { "Save" }))
                .key("pr-title-save")
                .primary()
                .size(ButtonSize::Sm)
                .disabled(edit.text.trim().is_empty())
                .busy(saving)
                .on_press(scene.on(actions::save_title))
                .build(app),
        )
}

fn title_edit<'a>(app: &'a mut App, key: &state::Key) -> &'a mut rune::TextEdit {
    let pr = state::pr_mut(app, key).expect("the field is on screen");
    pr.title.get_or_insert_default()
}

fn stop_title(app: &mut App, tx: &mut Tx, key: &state::Key) {
    if let Some(pr) = state::pr_mut(app, key) {
        pr.title = None;
        tx.animated();
    }
}

fn byline(scene: &Scene) -> El {
    let (app, detail) = (scene.app, scene.detail);
    let author = scene.pr.activity.get().and_then(|activity| activity.author.as_ref());
    let author = author.or(detail.author.as_ref());
    let updated = t(app, "updated {time}", &[("time", scene.ago(&detail.updated_at).into())]);
    // Once it is merged or closed, the badge above says so.
    let state = (detail.state == State::Open).then(|| {
        let (mark, tone, state) = state_mark(app, detail.state, detail.is_draft);
        row()
            .gap(4.0)
            .items_center()
            .child(icon(mark, 13.0).color(tone))
            .child(text(scene.t(state)).font(font::SMALL_MEDIUM).color(tone))
    });
    let command = scene.forge.checkout_command(detail, &scene.pr.link.repository_url);
    let command = command.filter(|_| !scene.narrow).map(|command| {
        copyable(scene, "pr-command", &command, "Copy checkout command", true).shrink().min_w(0.0)
    });
    row()
        .w_full()
        .h(20.0)
        .gap(8.0)
        .items_center()
        .children(state)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .child(face(app, author, 16.0))
                .child(scene.person(author)),
        )
        .child(faint(app, updated))
        .child(el().grow(1.0))
        .children(command)
}

/// Code that copies itself when pressed and shows a check for a moment.
fn copyable(scene: &Scene, key: &'static str, value: &str, label: &str, mark_first: bool) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let copied = is_copied(app, key);
    let words = text(value.to_owned())
        .font(font::MONO)
        .color(c.text_faint)
        .group_color(c.text)
        .truncate()
        .help_when_truncated(value)
        .shrink()
        .min_w(0.0);
    let owned = value.to_owned();
    let mark = icon(if copied { Icon::Check } else { Icon::Copy }, 11.0)
        .key(if copied { "copied" } else { "copy" })
        .color(if copied { c.success } else { c.text_faint })
        .group_opacity(if copied { 1.0 } else { 0.0 }, 1.0)
        .transition(motion::swap());
    row()
        .key(key)
        .gap(5.0)
        .items_center()
        .radius(4.0)
        .hover_group()
        .role("button")
        .label(scene.t(label))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| copy_marked(app, tx, key, owned.clone()))
        .children(if mark_first { [mark, words] } else { [words, mark] })
}

fn branches(scene: &Scene) -> El {
    let (app, detail, c) = (scene.app, scene.detail, &scene.app.colors);
    let files = scene.count(
        "{count, plural, one {{count} file} other {{count} files}}",
        detail.changed_files as usize,
    );
    row()
        .w_full()
        .h(20.0)
        .gap(6.0)
        .items_center()
        .child(base(scene))
        .child(icon(Icon::ArrowLeft, 12.0).color(c.text_faint))
        .child(
            copyable(scene, "pr-branch", &detail.head_branch, "Copy branch name", false)
                .shrink()
                .min_w(0.0),
        )
        .child(el().grow(1.0))
        .child(row().gap(8.0).items_center().child(faint(app, files)).child(stat(
            app,
            detail.additions,
            detail.deletions,
        )))
}

/// The branch this goes into, with a warning when it has moved on.
fn base(scene: &Scene) -> El {
    let (app, detail, c) = (scene.app, scene.detail, &scene.app.colors);
    let name = text(detail.base_branch.clone()).font(font::MONO).color(c.text_faint);
    let long = detail.base_branch.chars().count() > 24;
    let name = if long { name.truncate().w(180.0) } else { name.nowrap() };
    let behind = detail.state == State::Open
        && detail.base_comparison == BaseComparison::Behind
        && detail.mergeability == Mergeability::Mergeable;
    if !behind {
        return name;
    }
    let trigger = row()
        .gap(4.0)
        .items_center()
        .child(name)
        .child(icon(Icon::TriangleAlert, 12.0).color(c.attention));
    hover_card(app, "pr-behind", trigger, Placement::BottomStart, || behind_card(scene))
}

fn behind_card(scene: &Scene) -> El {
    let (app, detail) = (scene.app, scene.detail);
    let base = detail.base_branch.as_str();
    let words = match detail.behind_by {
        Some(count) => t(
            app,
            "This branch is out-of-date with {base} by {count, plural, one {{count} commit} other {{count} commits}}.",
            &[("base", base.into()), ("count", i64::from(count).into())],
        ),
        None => t(app, "This branch is out-of-date with {base}.", &[("base", base.into())]),
    };
    let may = logic::can(detail, Action::UpdateBranch);
    let busy = scene.pr.is_busy(Action::UpdateBranch.as_str());
    let methods = logic::update_methods(detail).into_iter().filter(|_| may).map(|method| {
        let (key, label) = match method {
            UpdateMethod::Rebase => ("pr-update-rebase", "Update with rebase"),
            _ => ("pr-update-merge", "Update branch"),
        };
        Button::new(scene.t(label))
            .key(key)
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .busy(busy)
            .on_press(scene.on(move |app, tx, key| actions::update_branch(app, tx, key, method)))
            .build(app)
    });
    col()
        .w(260.0)
        .gap(8.0)
        .child(text(words).font(font::SMALL_MEDIUM).color(app.colors.text).wrap())
        .child(muted(app, scene.t("Changes can be cleanly merged.")).wrap())
        .child(row().flex_wrap().gap(6.0).children(methods))
}

/// Shown when commits arrive while someone reads, so nothing they decide applies to code unseen.
pub fn new_commits(scene: &Scene) -> Option<El> {
    let (app, pr) = (scene.app, scene.pr);
    let head = pr.head.as_ref().filter(|_| pr.is_stale())?;
    let words = t(
        app,
        "New commits were pushed. A merge or review still applies to {commit}.",
        &[("commit", head.chars().take(7).collect::<String>().into())],
    );
    let load = Button::new(scene.t("Load new commits")).key("pr-load-commits").on_press(scene.on(
        |app, tx, key| {
            if let Some(pr) = state::pr_mut(app, key) {
                pr.head = None;
            }
            tx.animated();
            state::refresh(app, tx, key);
        },
    ));
    Some(
        el().key("pr-new-commits")
            .w_full()
            .px(16.0)
            .pb(8.0)
            .transition(motion::rise())
            .child(notice(app, Tone::Info, words, Some(load))),
    )
}

/// When something happened, in full on hover.
pub fn when(scene: &Scene, at: &str) -> El {
    let full = t3_prefs::parse_time(at).map(|at| tr(scene.app).full_time(at)).unwrap_or_default();
    faint(scene.app, scene.ago(at)).nowrap().help(full)
}
