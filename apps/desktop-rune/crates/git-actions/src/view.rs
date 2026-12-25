//! The header button and its menu.

use rune::{Cx, El, Tx, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Menu, MenuItem, Placement, font, host_icon, icon, menu,
    vertical_separator,
};

use crate::logic::{Offer, Step, is_quiet, main_offer, menu_notice, menu_offers};
use crate::repos::{Repo, Target, refresh, repo, status_of, unwatch, watch};
use crate::run::{Request, init, pull, request, view_pr};
use crate::status::Status;
use crate::{commit, publish, words};

pub(crate) fn control(app: &App, cx: &mut Cx<App>, target: Target) -> El {
    let at = &target.checkout;
    let (mounted, unmounted, returned) = (at.clone(), at.clone(), at.clone());
    let focused = cx.window_focused();
    // Remounts when the window comes back, which is when a terminal may have changed things.
    let returns = el().key(if focused { "here" } else { "away" }).on_mount(
        move |app: &mut App, _: &mut Tx| {
            if focused && status_of(app, &returned).is_some() {
                refresh(app, &returned);
            }
        },
    );
    row()
        .key(format!("git-actions-{}-{}", at.environment, at.cwd))
        .items_center()
        .on_mount(move |app: &mut App, _: &mut Tx| watch(app, &mounted))
        .on_unmount(move |app: &mut App, _: &mut Tx| unwatch(app, &unmounted))
        .child(returns)
        .children(buttons(app, &target))
}

fn buttons(app: &App, target: &Target) -> Option<El> {
    let nothing = Repo::default();
    let repo = repo(app, &target.checkout).unwrap_or(&nothing);
    let status = repo.status.as_deref();
    let busy = repo.run.as_ref().map(|run| run.step);
    if status.is_some_and(|status| !status.local.is_repo) && busy != Some(Step::Publish) {
        return Some(init_button(app, target, busy.is_some()));
    }
    let worked = app
        .get::<Store>()
        .thread(&target.thread)
        .is_some_and(|thread| thread.latest_run_id.is_some());
    if repo.error.is_none() && is_quiet(status, busy.is_some(), worked) {
        return None;
    }
    let main = main_button(app, target, status, busy);
    let menu = options(app, target, repo, busy.is_some());
    let ready = busy.is_some() || main_offer(status, false).block.is_none();
    let group = row().key("git").items_center().radius(8.0).role("group");
    let group = group.label(t!(app, "Git actions")).animate_layout();
    let group = if ready { group.fill(app.colors.row_highlight) } else { group };
    let split = vertical_separator(app, 14.0).fill(app.colors.border);
    Some(group.child(main).children(ready.then_some(split)).child(menu))
}

fn init_button(app: &App, target: &Target, busy: bool) -> El {
    let target = target.clone();
    let label = if busy { t!(app, "Initializing...") } else { t!(app, "Initialize Git") };
    Button::new(label)
        .key("git-init")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::GitBranchPlus)
        .busy(busy)
        .on_press(move |app, _| init(app, target.clone()))
        .build(app)
}

fn main_button(app: &App, target: &Target, status: Option<&Status>, busy: Option<Step>) -> El {
    let offer = main_offer(status, false);
    let step = busy.unwrap_or(offer.step);
    let term = words::term_of(status);
    let button = Button::new(words::step(app, step, term))
        .key("git-main")
        .kind(if offer.block.is_none() { ButtonKind::Ghost } else { ButtonKind::GhostMuted })
        .size(ButtonSize::Sm)
        .lead_el(mark(app, step, status, 14.0))
        .busy(busy.is_some());
    let button = match offer.block.filter(|_| busy.is_none()) {
        Some(block) => button.disabled(true).tooltip(words::main_block(app, block, term)),
        None => button,
    };
    let target = target.clone();
    button.on_press(move |app, tx| act(app, tx, &target, offer.step, false)).build(app)
}

fn mark(app: &App, step: Step, status: Option<&Status>, size: f32) -> El {
    let glyph = match step {
        Step::Commit => Icon::GitCommitHorizontal,
        Step::Push | Step::CommitPush | Step::Publish => Icon::CloudUpload,
        Step::Pull => Icon::CloudDownload,
        Step::Sync => Icon::Info,
        Step::CommitPushPr | Step::PushPr | Step::CreatePr | Step::ViewPr => {
            return host_icon(app, status.and_then(Status::provider).unwrap_or("github"), size);
        }
    };
    icon(glyph, size).color(app.colors.text_muted)
}

/// Runs a step. From the menu, committing goes through the dialog.
fn act(app: &mut App, tx: &mut Tx, target: &Target, step: Step, from_menu: bool) {
    match step {
        Step::Pull => pull(app, tx, target.clone()),
        Step::Publish => publish::show(app, tx, target.clone()),
        Step::Commit if from_menu => commit::show(app, tx, target.clone()),
        Step::ViewPr => {
            let status = status_of(app, &target.checkout);
            if let Some(pr) = status.as_ref().and_then(|status| status.open_pr()) {
                view_pr(app, tx, target, &pr.url);
            }
        }
        step => request(app, tx, target.clone(), step, Request::default()),
    }
}

fn options(app: &App, target: &Target, repo: &Repo, busy: bool) -> El {
    let status = repo.status.as_deref();
    let offers = menu_offers(status, busy);
    let notice = menu_notice(status);
    let usable = repo.error.is_some()
        || notice.is_some()
        || offers.iter().any(|offer| offer.block.is_none() || offer.step == Step::Publish);
    let (key, at) = ("git-menu", target.checkout.clone());
    let trigger = Button::icon(Icon::ChevronDown, t!(app, "Git action options"))
        .size(ButtonSize::Sm)
        .lead_el(icon(Icon::ChevronDown, 12.0).color(app.colors.text_muted))
        .disabled(busy || !usable)
        .build(app)
        .w(24.0);
    let fill = |menu: Menu| {
        let look = at.clone();
        let opened = el().key("opened").on_mount(move |app: &mut App, _: &mut Tx| {
            refresh(app, &look);
        });
        let menu = menu.placement(Placement::BottomEnd).min_width(220.0).max_width(280.0);
        let menu = menu.items(offers.iter().map(|offer| item(app, target, status, *offer)));
        let mut notes = Vec::new();
        if let Some(block) = notice {
            let words = words::notice(app, block, words::term_of(status));
            notes.push(note(words, app.colors.attention));
        }
        if let Some(error) = &repo.error {
            notes.push(note(error.clone(), app.colors.error));
        }
        notes.into_iter().fold(menu, Menu::custom).custom(opened)
    };
    let menu = menu(app, key, trigger, fill);
    // Nothing would refresh a menu that cannot open, so pointing at it does.
    let look = target.checkout.clone();
    row().key("git-options").child(menu).on_hover_change(
        move |app: &mut App, over: bool, _: &mut Tx| {
            if over && !usable && !busy {
                refresh(app, &look);
            }
        },
    )
}

fn note(words: String, ink: rune::Color) -> El {
    row()
        .w_full()
        .px(8.0)
        .py(6.0)
        .child(text(words).font(font::SMALL).color(ink).wrap().grow(1.0).w(0.0))
}

fn item(app: &App, target: &Target, status: Option<&Status>, offer: Offer) -> MenuItem {
    let term = words::term_of(status);
    let label = match offer.step {
        Step::Publish => t!(app, "Publish repository..."),
        step => words::step(app, step, term),
    };
    let target = target.clone();
    let item = MenuItem::new(label).lead(mark(app, offer.step, status, 16.0));
    match offer.block {
        Some(block) => item.disabled_because(words::menu_block(app, offer.step, block, term)),
        None => item.on_select(move |app, tx| act(app, tx, &target, offer.step, true)),
    }
}
