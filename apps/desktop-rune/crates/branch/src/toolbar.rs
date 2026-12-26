use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::{Icon, MenuItem, context_menu, font, icon};

use crate::draft::{Balancing, Machine};
use crate::place::{Place, can_balance, machine_kind, machine_label, shows_machine};
use crate::{Branches, actions, checkout, picker, pull_request, repositories};

/// The key of what the pickers open beside.
const ANCHOR: &str = "branch-place-trigger";

/// Where the thread runs, for under the composer: a button while that can change, plain words once
/// the thread has started.
pub fn toolbar(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let Some(place) = Place::of(app, thread) else { return el() };
    picker::show(app, cx, &place, ANCHOR);
    pull_request::dialog(app, &place);
    let shown = if place.is_editable() { button(app, &place) } else { words(app, &place) };
    let (on, off) = (thread.clone(), thread.clone());
    row()
        .key(format!("branch:{}/{}", thread.environment, thread.thread))
        // `live_only` here and below: Rune drops the closing of a box when another commit follows in
        // the same frame, and the toolbar arrives just as the questions above it close.
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Branches>().shown = Some(on.clone());
            tx.live_only();
        })
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            let shown = &mut app.get_mut::<Branches>().shown;
            shown.take_if(|shown| *shown == off);
            tx.live_only();
        })
        .min_w(0.0)
        .shrink()
        .gap(4.0)
        .items_center()
        .child(watchers(app, &place))
        .child(shown)
        .children(repositories::control(app, &place))
}

/// Keeps what the toolbar says current while it is on screen.
fn watchers(app: &App, place: &Place) -> El {
    let environment = place.environment();
    let online = app.environments.contains_key(environment);
    let mut watchers = col().absolute(0.0, 0.0).child(watch(environment, place.root()));
    if place.cwd() != place.root() {
        watchers = watchers.child(watch(environment, place.cwd()));
    }
    if online && place.starts_worktree() && place.branch.is_none() && place.is_repo(app) {
        let (environment, root) = (environment.clone(), place.root().to_owned());
        let key = format!("base:{environment}:{root}");
        watchers = watchers.child(el().key(key).on_mount(move |app: &mut App, _: &mut Tx| {
            checkout::ensure(app, &environment, &root, "");
            checkout::apply_default_base(app, &environment, &root);
        }));
    }
    if online && !place.started && !place.project.tracked_folders.is_empty() {
        let (environment, project) = (environment.clone(), place.project.id.clone());
        let key = format!("repositories:{environment}:{project}");
        watchers = watchers.child(el().key(key).on_mount(move |app: &mut App, tx: &mut Tx| {
            repositories::load(app, &environment, &project);
            tx.live_only();
        }));
    }
    watchers
}

fn watch(environment: &EnvironmentId, cwd: &str) -> El {
    let (on, off) = ((environment.clone(), cwd.to_owned()), (environment.clone(), cwd.to_owned()));
    el().key(format!("watch:{environment}:{cwd}"))
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            checkout::watch(app, &on.0, &on.1);
            tx.live_only();
        })
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            checkout::unwatch(app, &off.0, &off.1);
            tx.live_only();
        })
}

fn button(app: &App, place: &Place) -> El {
    let c = &app.colors;
    let open = picker::is_open_for(app, place.thread);
    let label = if place.starts_worktree() {
        let context = "where a new thread runs: a worktree created for it";
        t_in(app, context, "new worktree", &[])
    } else {
        actions::shown_branch(app, place).unwrap_or_else(|| place.checkout_label(app))
    };
    let branch = place.offers_modes(app).then(|| {
        row()
            .gap(6.0)
            .shrink()
            .items_center()
            .child(ink(app, icon(Icon::GitBranch, 14.0), open).opacity(0.7))
            .child(
                ink(app, text(label).font(font::SMALL_MEDIUM), open)
                    .truncate()
                    .shrink()
                    .max_w(160.0),
            )
    });
    let thread = place.thread.clone();
    summary(app, place, branch, open)
        .key(ANCHOR)
        .h(28.0)
        .px(8.0)
        .radius(8.0)
        .fill(if open { c.hover() } else { rune::Color::TRANSPARENT })
        .hover_fill(c.hover())
        .hover_group()
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .role("button")
        .label(t(app, "Where the thread runs", &[]))
        .expanded(open)
        .child(ink(app, icon(Icon::ChevronDown, 12.0), open).opacity(0.6))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if picker::is_open_for(app, &thread) {
                picker::close(app, tx);
            } else {
                picker::open_for(app, tx, &thread, None);
            }
        })
}

/// Dim until the button is hovered or open.
fn ink(app: &App, part: El, open: bool) -> El {
    let c = &app.colors;
    part.color(if open { c.text } else { c.text_muted }).group_color(c.text)
}

/// `project / branch on Machine`
fn summary(app: &App, place: &Place, branch: Option<El>, open: bool) -> El {
    let c = &app.colors;
    let say = |words: String| ink(app, text(words).font(font::SMALL_MEDIUM), open);
    let title = place.project.title.to_string();
    // The names give way first, never the pictures.
    let mut whole = row()
        .min_w(14.0)
        .shrink()
        .gap(6.0)
        .items_center()
        .child(t3_images::project(app, place.environment(), place.project, 14.0))
        .child(say(title).truncate().shrink());
    if let Some(branch) = branch {
        let slash = text("/").font(font::SMALL).color(c.text_muted.alpha(0.45)).a11y_hidden();
        whole = whole.child(slash).child(branch);
    }
    if !shows_machine(app, place) {
        return whole;
    }
    let environment = place.environment();
    let named = |glyph: El, words: String| {
        row()
            .min_w(14.0)
            .shrink()
            .gap(6.0)
            .items_center()
            .child(ink(app, glyph, open).opacity(0.7))
            .child(say(words).truncate().shrink().max_w(180.0))
    };
    let balance = |words: String| named(icon(Icon::Scale, 14.0), words);
    let balancing = can_balance(app, place)
        .then(|| app.get::<Branches>().balancing.get(place.thread).copied())
        .flatten();
    match balancing {
        Some(Balancing::Checking) => {
            return whole.gap(8.0).child(balance(t(app, "Checking machines…", &[])));
        }
        Some(Balancing::Failed) => {
            return whole.gap(8.0).child(balance(t(app, "Auto balance unavailable", &[])));
        }
        None => {}
    }
    let label = machine_label(app, environment);
    let machine =
        if !place.started && place.draft.is_some_and(|draft| draft.machine == Machine::Balanced) {
            balance(label)
        } else {
            named(t3_ui::machine_icon(app, &machine_kind(app, environment), 14.0), label)
        };
    // Other languages may put the machine first.
    let context = "where a thread runs: its project and branch, then the machine";
    let slots = [("where", "\u{1}".into()), ("machine", "\u{2}".into())];
    let sentence = t_in(app, context, "{where} on {machine}", &slots);
    let (mut whole, mut machine) = (Some(whole), Some(machine));
    let mut parts = row().min_w(0.0).shrink().gap(6.0).items_center();
    for piece in sentence.split_inclusive(['\u{1}', '\u{2}']) {
        let word = piece.trim_matches(['\u{1}', '\u{2}', ' ']);
        if !word.is_empty() {
            parts = parts.child(say(word.to_owned()));
        }
        parts = parts.children(match piece.chars().last() {
            Some('\u{1}') => whole.take(),
            Some('\u{2}') => machine.take(),
            _ => None,
        });
    }
    parts
}

/// A started thread's place. Its branch can still be switched, from the keys and the menu.
fn words(app: &App, place: &Place) -> El {
    let has_refs = place.is_repo(app) && !place.is_scratch(app);
    let branch = has_refs.then(|| {
        let shown = actions::shown_branch(app, place);
        let label = trigger_label(app, place, shown.as_deref());
        let trigger = row()
            .key(ANCHOR)
            .gap(6.0)
            .shrink()
            .items_center()
            .child(icon(Icon::GitBranch, 14.0).color(app.colors.text_muted).opacity(0.7))
            .child(
                text(label)
                    .font(font::SMALL_MEDIUM)
                    .color(app.colors.text_muted)
                    .truncate_middle()
                    .shrink()
                    .max_w(192.0),
            );
        let thread = place.thread.clone();
        context_menu(app, "branch-menu", trigger, |menu| {
            let switch = MenuItem::new(t(app, "Switch branch", &[])).on_select(move |app, tx| {
                picker::open_for(app, tx, &thread, Some(picker::Column::Branch));
            });
            menu.item(switch).maybe(shown.map(|name| picker::copy_name(app, name)))
        })
    });
    let path = place.cwd().to_owned();
    let strip = summary(app, place, branch, false).key("branch-place-text").h(28.0).px(8.0);
    context_menu(app, "branch-path-menu", strip, |menu| {
        menu.item(
            MenuItem::new(t(app, "Copy full path", &[]))
                .icon(Icon::Copy)
                .on_select(move |_, tx| t3_ui::copy(tx, path.clone())),
        )
    })
}

fn trigger_label(app: &App, place: &Place, branch: Option<&str>) -> String {
    let Some(branch) = branch else { return t(app, "Select ref", &[]) };
    if !place.starts_worktree() {
        return branch.to_owned();
    }
    let checkout = checkout::get(app, place.environment(), place.root());
    let is_remote = checkout.and_then(|it| it.find(branch)).is_some_and(|item| item.is_remote);
    if place.start_from_origin() && !is_remote {
        return t!(app, "From {branch} (remote)", branch = branch);
    }
    t!(app, "From {branch}", branch = branch)
}
