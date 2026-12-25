//! The summary: people, labels, description, checks and the conversation.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, Tone, disclosure_chevron,
    error_state, font, menu, motion,
};

use super::comments::{self, Editor, card, pencil, reactions};
use super::{PAD, Scene, checks, faint, muted, people, prose, remark};
use crate::actions::{self, BODY};
use crate::logic::{self, visible_body};
use crate::state;
use crate::talk::{Filter, Item, conversation};
use crate::wire::Activity;

/// Conversations shown at first, and added by each press of the button under them.
const PAGE: usize = 10;

pub fn tab(scene: &Scene, cx: &mut Cx<App>) -> El {
    let description = description(scene, cx);
    let talk = scene.pr.is_open(COMMENTS, true).then(|| talk(scene, cx));
    let detail = scene.detail;
    let count = match scene.pr.activity.get() {
        Some(activity) => logic::comment_count(activity).to_string(),
        None => "\u{2026}".to_owned(),
    };
    let comments = t(scene.app, "Comments ({count})", &[("count", count.into())]);
    let about = |gap: f32| {
        col().w_full().gap(gap).child(people::reviewers(scene)).children(people::labels(scene))
    };
    let main = col()
        .child(section(scene, "description", &scene.t("Description"), true, None, description))
        .child(section(
            scene,
            "checks",
            &scene.t("Checks"),
            false,
            checks::count(scene).filter(|_| !detail.checks.is_empty()),
            checks::section(scene),
        ))
        .child(section(
            scene,
            COMMENTS,
            &comments,
            true,
            Some(controls(scene)),
            talk.unwrap_or_else(el),
        ));
    if scene.wide() {
        return row()
            .w_full()
            .px(PAD)
            .pt(8.0)
            .pb(72.0)
            .gap(48.0)
            .items_start()
            .justify_between()
            .child(main.grow(1.0).w(0.0).max_w(READABLE))
            .child(about(20.0).w(SIDE).pt(6.0));
    }
    col().w_full().px(PAD).pt(8.0).pb(72.0).gap(6.0).child(about(4.0)).child(main.w_full())
}

/// The widest the words and the conversation get.
const READABLE: f32 = 760.0;
/// The column of people and labels beside them.
const SIDE: f32 = 248.0;

const COMMENTS: &str = "comments";

/// A titled part that opens and closes in place, with its own controls on the right.
fn section(
    scene: &Scene,
    key: &'static str,
    title: &str,
    starts_open: bool,
    beside: Option<El>,
    content: El,
) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let open = scene.pr.is_open(key, starts_open);
    let heading = row()
        .key(format!("pr-{key}-toggle"))
        .h(28.0)
        .grow(1.0)
        .gap(5.0)
        .items_center()
        .radius(6.0)
        .hover_group()
        .role("button")
        .label(title)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(comments::flip(scene, key))
        .child(
            text(title.to_owned())
                .font(font::ROW_MEDIUM)
                .color(c.text_muted)
                .group_color(c.text)
                .nowrap(),
        )
        .child(disclosure_chevron(app, open, 12.0));
    let header = row().w_full().py(6.0).gap(8.0).items_center().child(heading).children(beside);
    col().key(format!("pr-{key}")).w_full().child(header).child(motion::expand(
        format!("pr-{key}-body"),
        open,
        el().w_full().pt(2.0).pb(14.0).child(content),
    ))
}

fn description(scene: &Scene, cx: &mut Cx<App>) -> El {
    let detail = scene.detail;
    if let Some(edit) = &scene.pr.body {
        return Editor {
            id: "pr-body".to_owned(),
            label: "Description",
            placeholder: match scene.forge.term() {
                "merge request" => "Describe this merge request",
                _ => "Describe this pull request",
            },
            saving: scene.pr.is_busy(BODY),
            blocked: false,
            field: |pr| pr.body.as_mut(),
            save: actions::save_body,
            stop: |app: &mut App, tx: &mut Tx, key: &state::Key| {
                if let Some(pr) = state::pr_mut(app, key) {
                    pr.body = None;
                    tx.animated();
                }
            },
        }
        .build(scene, edit);
    }
    let words = match visible_body(&detail.body) {
        Some(body) => prose(scene, cx, "pr-description-md", &body),
        None => faint(scene.app, scene.t("No description provided.")),
    };
    let edit = logic::can_edit(detail).then(|| {
        pencil(scene, "Edit description", "pr-description-words", scene.on(actions::edit_body))
    });
    let can = scene.forge.reacts_to_description() && detail.capabilities.reactions;
    let given = scene.pr.activity.get();
    let reactions = given.and_then(|activity| reactions(scene, None, &activity.reactions, can));
    col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .key("pr-description-words")
                .w_full()
                .gap(4.0)
                .items_start()
                .hover_group()
                .child(el().grow(1.0).shrink().min_w(0.0).child(words))
                .children(edit),
        )
        .children(reactions)
}

fn size(item: &Item) -> usize {
    comments::thread_of(item).map_or(1, |thread| thread.comments.len())
}

/// Conversations the filter lets through, oldest first, and how many comments it holds back.
fn filtered(scene: &Scene, activity: &Activity) -> (Vec<Item>, usize) {
    let filter = state::filter(scene.app);
    let all = conversation(activity);
    let total: usize = all.iter().map(size).sum();
    let keeps = scene.forge.keeps_dismissed();
    let shown: Vec<Item> = all.into_iter().filter(|item| filter.shows(item, keeps)).collect();
    let hidden = total - shown.iter().map(size).sum::<usize>();
    (shown, hidden)
}

fn controls(scene: &Scene) -> El {
    let app = scene.app;
    let filter = state::filter(app);
    let hidden = scene.pr.activity.get().map_or(0, |activity| filtered(scene, activity).1);
    let label = if hidden > 0 { scene.count("{count} hidden", hidden) } else { scene.t("Filter") };
    let trigger = Button::new(label)
        .key("pr-filter-trigger")
        .lead(Icon::ListFilter)
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .build(app);
    let choice = |label: &str, on: bool, next: Filter| {
        MenuItem::new(scene.t(label))
            .checked(on)
            .keep_open()
            .on_select(move |app, tx| state::set_filter(app, tx, next))
    };
    let filters = menu(app, "pr-filter", trigger, |menu| {
        let bots = Filter { bots: !filter.bots, ..filter };
        let resolved = Filter { resolved: !filter.resolved, ..filter };
        menu.placement(Placement::BottomEnd)
            .label(scene.t("Show"))
            .item(choice("Bot comments", filter.bots, bots))
            .item(choice("Resolved or dismissed", filter.resolved, resolved))
    });
    row().gap(2.0).items_center().child(filters).child(order_button(scene).mr(-8.0))
}

/// Shared by the comments and the timeline.
pub fn order_button(scene: &Scene) -> El {
    let oldest = state::oldest_first(scene.app);
    let label = scene.t(if oldest { "Oldest first" } else { "Newest first" });
    let button = if scene.tight() {
        Button::icon(Icon::ArrowUpDown, label)
    } else {
        Button::new(label).lead(Icon::ArrowUpDown)
    };
    button
        .key("pr-order")
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .on_press(move |app, tx| state::set_oldest_first(app, tx, !oldest))
        .build(scene.app)
}

/// What stands in for the conversation while it loads or when it could not be read.
pub fn waiting(scene: &Scene) -> El {
    let app = scene.app;
    let Some(failure) = &scene.pr.activity.error else {
        let ghost = |width: f32| {
            el().h(12.0).w(width).max_w(320.0).radius(4.0).fill(app.colors.row_highlight)
        };
        return col()
            .key("pr-activity-ghost")
            .role("status")
            .label(scene.t("Loading activity"))
            .w_full()
            .gap(10.0)
            .py(8.0)
            .child(ghost(160.0))
            .child(ghost(300.0))
            .child(ghost(240.0));
    };
    let retry = scene.on(state::load_activity);
    error_state(app, scene.t("Could not load activity"), failure.text.clone(), retry)
}

fn talk(scene: &Scene, cx: &mut Cx<App>) -> El {
    let app = scene.app;
    let Some(activity) = scene.pr.activity.get() else { return waiting(scene) };
    let (mut items, held) = filtered(scene, activity);
    let partial = activity.comments_truncated.then(|| {
        let words = "This conversation is only partially loaded. {count, plural, one {{count} comment is} other {{count} comments are}} loaded; open it on the host to read the rest.";
        let loaded = held + items.iter().map(size).sum::<usize>();
        el().pb(10.0).child(remark(app, Tone::Warning, scene.count(words, loaded)))
    });
    if items.is_empty() {
        let words = match held {
            0 => scene.t("No comments yet."),
            1 => scene.t("The only comment is hidden by the filter."),
            _ => scene.count("All {count} comments are hidden by the filter.", held),
        };
        return col().w_full().children(partial).child(muted(app, words).wrap());
    }
    let shown = PAGE * (1 + scene.pr.pages);
    let hidden = items.len().saturating_sub(shown);
    items.drain(..hidden);
    let oldest_first = state::oldest_first(app);
    if !oldest_first {
        items.reverse();
    }
    let older = (hidden > 0).then(|| {
        let words = "{shown, plural, one {Show {shown} older conversation} other {Show {shown} older conversations}} ({hidden} hidden)";
        let args =
            [("shown", (hidden.min(PAGE) as i64).into()), ("hidden", (hidden as i64).into())];
        page_button(scene, "pr-older", t(app, words, &args), ButtonKind::Outline, |pages| pages + 1)
    });
    let recent = (scene.pr.pages > 0).then(|| {
        let words = scene.count("Show only {count} recent conversations", PAGE);
        page_button(scene, "pr-recent", words, ButtonKind::Ghost, |_| 0)
    });
    let cards: Vec<El> = items
        .iter()
        .enumerate()
        .map(|(at, item)| motion::list_item(card(scene, cx, item), at))
        .collect();
    let (above, below) = if oldest_first { (older, None) } else { (None, older) };
    col()
        .w_full()
        .gap(10.0)
        .children(partial)
        .children(above)
        .children(cards)
        .children(below)
        .children(recent)
}

fn page_button(
    scene: &Scene,
    key: &'static str,
    label: String,
    kind: ButtonKind,
    next: fn(usize) -> usize,
) -> El {
    let turn = scene.on(move |app, tx, key| {
        if let Some(pr) = state::pr_mut(app, key) {
            pr.pages = next(pr.pages);
            tx.animated();
        }
    });
    row().w_full().justify_center().child(
        Button::new(label).key(key).kind(kind).size(ButtonSize::Sm).on_press(turn).build(scene.app),
    )
}
