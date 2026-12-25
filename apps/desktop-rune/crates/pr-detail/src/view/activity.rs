//! The timeline: every commit, review, comment and change of state in order.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{Cx, El, GrowthSpec, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Empty, Icon, Tone, disclosure_chevron, font, icon, motion};

use super::comments::{
    self, answer, body, posted, reactions_of, reply_count, resolve_button, tag, verdict,
};
use super::header::when;
use super::summary::{order_button, waiting};
use super::{PAD, Scene, face, faint, muted, people, stat, state_mark};
use crate::logic::{self, Outcome};
use crate::state;
use crate::talk::{Event, Item, Row, more_replies, timeline};
use crate::wire::*;

/// Where the words start, past the marks on the line.
const INDENT: f32 = 44.0;
const MARK: f32 = 28.0;
/// The narrowest panel with room for the counts beside the tabs.
const COUNTED: f32 = 640.0;

/// Beside the tabs: how much there is, and which end comes first.
pub fn controls(scene: &Scene) -> El {
    let app = scene.app;
    let counts = scene.pr.activity.get().filter(|_| scene.width >= COUNTED).map(|activity| {
        let comments = logic::comment_count(activity);
        let commits = activity.commits.len();
        let count = |mark: Icon, words: &str, count: usize| {
            row()
                .gap(4.0)
                .items_center()
                .help(scene.count(words, count))
                .child(icon(mark, 13.0).color(app.colors.text_faint))
                .child(muted(app, count.to_string()))
        };
        row()
            .gap(10.0)
            .items_center()
            .child(count(
                Icon::MessageSquare,
                "{count, plural, one {{count} comment} other {{count} comments}}",
                comments,
            ))
            .child(count(
                Icon::GitCommitHorizontal,
                "{count, plural, one {{count} commit} other {{count} commits}}",
                commits,
            ))
            .children(people::decision(scene))
    });
    row().gap(10.0).items_center().children(counts).child(order_button(scene).mr(-8.0))
}

pub fn tab(scene: &Scene, cx: &mut Cx<App>) -> El {
    let Some(activity) = scene.pr.activity.get() else {
        return el().w_full().px(PAD).py(20.0).child(waiting(scene));
    };
    let mut rows = timeline(scene.detail, activity);
    if rows.is_empty() {
        return Empty::new(scene.t("No activity yet.")).build(scene.app);
    }
    if state::oldest_first(scene.app) {
        rows.reverse();
    }
    let last = rows.len() - 1;
    let rows: Vec<El> = rows
        .iter()
        .enumerate()
        .map(|(at, row)| {
            let line = (at != last).then(|| {
                el().pin(Some(MARK / 2.0 - 0.5), Some(MARK + 4.0), None, Some(-4.0))
                    .w(1.0)
                    .fill(scene.app.colors.hairline)
            });
            el().key(row.key.clone())
                .w_full()
                .pb(18.0)
                .pl(INDENT)
                .children(line)
                .child(happened(scene, cx, row))
        })
        .collect();
    let list = col()
        .key("pr-timeline-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtualize(64.0)
        .children(rows);
    // As wide as is comfortable to read; the times stay near what they are about.
    col().w_full().max_w(880.0).px(PAD).pt(12.0).pb(64.0).child(list)
}

fn happened(scene: &Scene, cx: &mut Cx<App>, row: &Row) -> El {
    match &row.event {
        Event::Opened => {
            let (mark, tone) = (Icon::GitPullRequestArrow, scene.app.colors.success);
            let author = scene.pr.activity.get().and_then(|activity| activity.author.as_ref());
            let author = author.or(scene.detail.author.as_ref());
            turned(scene, (mark, tone), author, "opened", &scene.detail.created_at)
        }
        Event::Merged => {
            let (mark, tone, _) = state_mark(scene.app, State::Merged, false);
            let at = scene.detail.merged_at.as_deref().unwrap_or_default();
            turned(scene, (mark, tone), scene.detail.merged_by.as_ref(), "merged", at)
        }
        Event::Closed => {
            let (mark, tone, _) = state_mark(scene.app, State::Closed, false);
            let at = scene.detail.closed_at.as_deref().unwrap_or_default();
            turned(scene, (mark, tone), None, "closed", at)
        }
        Event::Commit(commit) => committed(scene, commit),
        Event::Comments(comments) => group(scene, cx, &row.key, comments),
        Event::Said(Item::Thread(thread)) => conversation(scene, cx, &row.key, thread),
        Event::Said(Item::Comment(comment)) => match comment.outcome() {
            Some(outcome) => reviewed(scene, cx, comment, outcome),
            None => col()
                .w_full()
                .child(mark(scene, Mark::Face(comment.author.as_ref())))
                .child(remark(scene, cx, comment, true, None)),
        },
    }
}

enum Mark<'a> {
    Icon(Icon, rune::Color),
    Face(Option<&'a Actor>),
}

/// What sits on the line beside a row.
fn mark(scene: &Scene, mark: Mark) -> El {
    let c = &scene.app.colors;
    let content = match mark {
        Mark::Icon(glyph, ink) => icon(glyph, 14.0).color(ink),
        Mark::Face(actor) => face(scene.app, actor, 22.0),
    };
    row().absolute(-INDENT, 0.0).size(MARK, MARK).center().fill(c.canvas).child(content)
}

fn turned(
    scene: &Scene,
    (glyph, ink): (Icon, rune::Color),
    by: Option<&Actor>,
    what: &str,
    at: &str,
) -> El {
    let merge = scene.forge.term() == "merge request";
    let words = scene.t(match (what, merge) {
        ("opened", false) => "Pull request opened",
        ("opened", true) => "Merge request opened",
        ("merged", false) => "Pull request merged",
        ("merged", true) => "Merge request merged",
        (_, false) => "Pull request closed",
        (_, true) => "Merge request closed",
    });
    row()
        .w_full()
        .min_h(MARK)
        .flex_wrap()
        .gaps(2.0, 6.0)
        .items_center()
        .child(mark(scene, Mark::Icon(glyph, ink)))
        .children(by.map(|by| scene.person(Some(by))))
        .child(text(words).font(font::SMALL_MEDIUM).color(scene.app.colors.text).nowrap())
        .child(when(scene, at))
}

fn committed(scene: &Scene, commit: &Commit) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let headline = Some(commit.message_headline.clone()).filter(|it| !it.trim().is_empty());
    let headline = headline.unwrap_or_else(|| scene.t("Untitled commit"));
    let short: String = commit.oid.chars().take(7).collect();
    let changed =
        commit.additions.zip(commit.deletions).map(|(plus, minus)| stat(app, plus, minus));
    let title = text(headline.clone())
        .font(font::ROW)
        .color(c.text)
        .group_color(c.link)
        .truncate()
        .help_when_truncated(headline)
        .shrink()
        .min_w(0.0);
    let sha = text(short.clone()).font(font::MONO).color(c.text_faint).nowrap();
    let time = when(scene, &commit.committed_date);
    let line = row()
        .key(format!("commit-{}", commit.oid))
        .w_full()
        .min_h(MARK)
        .gap(8.0)
        .items_center()
        .child(mark(scene, Mark::Icon(Icon::GitCommitHorizontal, c.text_faint)));
    let line = if scene.narrow {
        let about = row().gap(8.0).items_center().child(sha).child(time);
        let words = col().grow(1.0).shrink().min_w(0.0).pt(4.0).child(title.w_full()).child(about);
        line.child(words).children(changed)
    } else {
        line.child(title).child(sha).child(el().grow(1.0)).children(changed).child(time)
    };
    if !scene.detail.capabilities.diff {
        return line;
    }
    let oid = commit.oid.clone();
    let view = scene.on(move |app, tx, key| {
        t3_pr_code::select_commit(app, tx, &key.environment, &key.url, Some(&oid));
        state::show_tab(app, tx, key, state::Tab::Code);
    });
    line.hover_group()
        .role("button")
        .label(t(app, "View commit {sha}", &[("sha", short.into())]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(view)
}

fn reviewed(scene: &Scene, cx: &mut Cx<App>, comment: &Comment, outcome: Outcome) -> El {
    let item = Item::Comment(Rc::new(comment.clone()));
    col()
        .w_full()
        .gap(4.0)
        .child(mark(scene, Mark::Face(comment.author.as_ref())))
        .child(
            row()
                .w_full()
                .min_h(MARK)
                .gap(6.0)
                .items_center()
                .child(scene.person(comment.author.as_ref()))
                .child(verdict(scene, comment, outcome))
                .child(posted(scene, comment))
                .child(el().grow(1.0))
                .children(comments::to_chat(scene, &item))
                .children(reactions_of(scene, comment)),
        )
        .children(body(scene, cx, comment))
}

/// Who commented and what, without the mark on the line.
fn remark(
    scene: &Scene,
    cx: &mut Cx<App>,
    comment: &Comment,
    alone: bool,
    resolve: Option<El>,
) -> El {
    let what = if comment.kind == CommentKind::Review { "reviewed" } else { "commented" };
    let item = Item::Comment(Rc::new(comment.clone()));
    col()
        .key(format!("remark-{}", comment.id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .min_h(MARK)
                .gap(6.0)
                .items_center()
                .children((!alone).then(|| face(scene.app, comment.author.as_ref(), 18.0)))
                .child(scene.person(comment.author.as_ref()))
                .child(faint(scene.app, scene.t(what)).nowrap())
                .child(posted(scene, comment))
                .children(resolve)
                .child(el().grow(1.0))
                .children(comments::to_chat(scene, &item))
                .children(reactions_of(scene, comment)),
        )
        .children(body(scene, cx, comment))
}

/// A line that opens what is under it.
fn fold(scene: &Scene, key: &str, open: bool, label: String, words: El) -> El {
    let c = &scene.app.colors;
    row()
        .key(format!("{key}-toggle"))
        .w_full()
        .min_h(MARK)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(comments::flip(scene, key))
        .child(words.shrink().min_w(0.0))
        .child(el().grow(1.0))
        .child(disclosure_chevron(scene.app, open, 12.0))
}

/// Comments with nothing between them.
fn group(scene: &Scene, cx: &mut Cx<App>, key: &str, comments: &[Rc<Comment>]) -> El {
    let open = scene.pr.is_open(key, false);
    let authors: HashSet<&str> = comments.iter().map(|comment| comment.login()).collect();
    let words = "{count, plural, one {{count} comment} other {{count} comments}}";
    let count = scene.count(words, comments.len());
    let authors =
        scene.count("{count, plural, one {{count} author} other {{count} authors}}", authors.len());
    let line = row()
        .gap(6.0)
        .items_center()
        .child(text(count.clone()).font(font::SMALL_MEDIUM).color(scene.app.colors.text).nowrap())
        .child(faint(scene.app, authors).nowrap())
        .child(when(scene, &comments[0].created_at));
    let content = if open {
        let rows: Vec<El> =
            comments.iter().map(|comment| remark(scene, cx, comment, false, None)).collect();
        col().w_full().gap(14.0).pt(6.0).children(rows)
    } else {
        el()
    };
    col()
        .w_full()
        .child(mark(scene, Mark::Icon(Icon::MessageSquare, scene.app.colors.text_faint)))
        .child(fold(scene, key, open, count, line))
        .child(motion::expand(format!("{key}-body"), open, content))
}

/// A review thread, closed once it is settled.
fn conversation(scene: &Scene, cx: &mut Cx<App>, key: &str, thread: &Rc<Thread>) -> El {
    let app = scene.app;
    let item = Item::Thread(thread.clone());
    let root = item.root();
    let open = scene.pr.is_open(key, !item.is_settled());
    let place = match (&thread.path, thread.line) {
        (Some(path), Some(line)) => format!("{path}:{line}"),
        (Some(path), None) => path.clone(),
        (None, _) => scene.t("Overview"),
    };
    let replies = thread.comments.len() - 1 + more_replies(thread).0;
    let resolved =
        thread.is_resolved.then(|| tag(scene, Some(Icon::CircleCheck), Tone::Success, "Resolved"));
    let dismissed =
        item.is_dismissed().then(|| tag(scene, None, Tone::Neutral, "Review dismissed"));
    let outdated = thread.is_outdated.then(|| tag(scene, None, Tone::Warning, "Outdated"));
    let short = (!open).then(|| {
        row()
            .gap(6.0)
            .items_center()
            .child(faint(app, root.login().to_owned()).nowrap())
            .children((replies > 0).then(|| reply_count(scene, replies)))
    });
    // The end of a path says the most, so a narrow panel keeps that.
    let short_place = place.rsplit('/').next().filter(|_| scene.narrow).unwrap_or(&place);
    let name = text(short_place.to_owned())
        .font(font::MONO)
        .color(app.colors.text_muted)
        .truncate()
        .help(place.clone())
        .shrink()
        .min_w(0.0);
    let line = row()
        .gap(8.0)
        .items_center()
        .child(name)
        .children(resolved)
        .children(dismissed)
        .children(outdated)
        .children(short);
    let content = if open {
        let first = remark(scene, cx, root, true, resolve_button(scene, thread));
        let rows: Vec<El> =
            thread.comments[1..].iter().map(|reply| answer(scene, cx, reply)).collect();
        let below = (!rows.is_empty()).then(|| {
            col()
                .w_full()
                .gap(12.0)
                .pl(14.0)
                .border_sides([0.0, 0.0, 0.0, 2.0], app.colors.hairline)
                .children(rows)
        });
        col()
            .w_full()
            .gap(8.0)
            .pt(2.0)
            .child(first)
            .children(below)
            .children(comments::rest_of_replies(scene, thread))
    } else {
        el()
    };
    col()
        .w_full()
        .child(mark(scene, Mark::Face(root.author.as_ref())))
        .child(fold(scene, key, open, place, line))
        .child(motion::expand(format!("{key}-body"), open, content))
}
