//! What people wrote: comment cards, replies, reactions, and the fields that edit text.

use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, Popover, Tone, disclosure_chevron, font, icon,
    motion, open_link, text_area, text_button,
};

use super::checks::fix_button;
use super::header::when;
use super::{Scene, face, faint, muted, people, prose};
use crate::actions;
use crate::handoff;
use crate::logic::{self, Freshness, Outcome, freshness, visible_body};
use crate::prompt::{self, Finding};
use crate::state;
use crate::talk::{Item, more_replies};
use crate::wire::*;

/// A longer body is cut here until someone asks for the rest.
const CLIP: f32 = 240.0;
/// How much must be hidden for cutting to be worth a button.
const SLACK: f32 = 48.0;

/// One conversation in the summary.
pub fn card(scene: &Scene, cx: &mut Cx<App>, item: &Item) -> El {
    let c = &scene.app.colors;
    let root = item.root();
    let settled = item.is_settled() && !(item.is_dismissed() && scene.forge.keeps_dismissed());
    let slot = format!("card-{}", item.id());
    let open = !settled || scene.pr.is_open(&slot, false);
    let thread = thread_of(item);
    let replies = thread.map_or(&[][..], |thread| &thread.comments[1..]);

    let mut strip = row()
        .w_full()
        .flex_wrap()
        .gaps(4.0, 6.0)
        .px(12.0)
        .py(8.0)
        .min_h(40.0)
        .items_center()
        .child(identity(scene, root));
    if settled {
        let count = replies.len() + thread.map_or(0, |thread| more_replies(thread).0);
        let label = if item.is_dismissed() { "Review dismissed" } else { "Resolved" };
        let label = scene.t(label);
        let toggle = row()
            .key(format!("{slot}-toggle"))
            .h(24.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .hover_fill(c.hover())
            .role("button")
            .label(label.clone())
            .expanded(open)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(flip(scene, &slot))
            .child(muted(scene.app, label).nowrap())
            .child(disclosure_chevron(scene.app, open, 12.0));
        strip = strip
            .children((count > 0).then(|| reply_count(scene, count)))
            .children(thread.filter(|_| open).and_then(|thread| resolve_button(scene, thread)))
            .child(toggle);
    } else {
        strip = strip
            .children(fix(scene, item))
            .children(thread.and_then(|thread| resolve_button(scene, thread)));
    }
    strip = strip
        .children(to_chat(scene, item))
        .child(el().grow(1.0))
        .children(reactions_of(scene, root));

    let inside = open.then(|| {
        let said = body(scene, cx, root);
        let below = (!replies.is_empty()).then(|| answers(scene, cx, replies));
        let empty = said.is_none() && below.is_none();
        (!empty).then(|| col().w_full().px(12.0).pb(12.0).gap(10.0).children(said).children(below))
    });
    let preview = visible_body(&root.body).filter(|_| !open).map(|words| {
        faint(scene.app, preview(&words))
            .key(format!("{slot}-preview"))
            .w_full()
            .px(12.0)
            .pb(10.0)
            .truncate()
            .on_press(flip(scene, &slot))
            .transition(motion::swap())
    });
    let inside = inside.flatten().unwrap_or_else(el);
    col()
        .key(slot.clone())
        .w_full()
        .radius(12.0)
        .fill(c.surface)
        .child(strip)
        .children(
            location(scene, thread, root).map(|place| el().w_full().px(12.0).pb(8.0).child(place)),
        )
        .children(preview)
        .child(if settled { motion::expand(format!("{slot}-body"), open, inside) } else { inside })
        .children(
            thread
                .and_then(|thread| rest_of_replies(scene, thread))
                .map(|rest| el().px(12.0).pb(10.0).child(rest)),
        )
}

pub fn thread_of(item: &Item) -> Option<&Thread> {
    match item {
        Item::Thread(thread) => Some(thread),
        Item::Comment(_) => None,
    }
}

pub fn flip(scene: &Scene, part: &str) -> impl Fn(&mut App, &mut Tx) + 'static {
    let part = part.to_owned();
    scene.on(move |app, tx, key| state::flip(app, tx, key, &part))
}

pub fn reply_count(scene: &Scene, count: usize) -> El {
    let words = "{count, plural, one {{count} reply} other {{count} replies}}";
    faint(scene.app, scene.count(words, count)).nowrap()
}

/// The first line worth reading, without the marks that shape it.
fn preview(body: &str) -> String {
    let line = body.lines().map(str::trim).find(|line| {
        !line.is_empty() && !line.starts_with("```") && line.chars().any(char::is_alphanumeric)
    });
    let line = line.unwrap_or_default().trim_start_matches(['#', '>', '-', '*', ' ']);
    line.replace(['`', '*'], "")
}

fn identity(scene: &Scene, comment: &Comment) -> El {
    let badge = match comment.outcome() {
        Some(outcome) => Some(verdict(scene, comment, outcome)),
        None => comment.review_state.as_deref().filter(|state| !state.is_empty()).map(|state| {
            let words = state.to_lowercase().replace(['_', '-'], " ");
            let mut letters = words.chars();
            let first = letters.next().map(|letter| letter.to_uppercase().to_string());
            faint(scene.app, first.unwrap_or_default() + letters.as_str()).nowrap()
        }),
    };
    row()
        .gap(6.0)
        .items_center()
        .child(face(scene.app, comment.author.as_ref(), 18.0))
        .child(scene.person(comment.author.as_ref()))
        .child(posted(scene, comment))
        .children(badge)
}

/// When it was written, leading to it on the host.
pub fn posted(scene: &Scene, comment: &Comment) -> El {
    let time = when(scene, &comment.created_at);
    match comment.url.clone() {
        Some(url) => time
            .hover_group()
            .group_color(scene.app.colors.text)
            .role("link")
            .cursor(rune::Cursor::Pointer)
            .on_press(move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url)),
        None => time,
    }
}

/// "Approved", in its colour while it still speaks for the newest commits.
pub fn verdict(scene: &Scene, comment: &Comment, outcome: Outcome) -> El {
    let commits = scene.pr.activity.get().map_or(&[][..], |activity| &activity.commits);
    let fresh = freshness(comment, commits);
    let (mark, tone) = people::outcome_tone(outcome);
    let ink = if fresh == Freshness::Current {
        tone.color(scene.app)
    } else {
        scene.app.colors.text_faint
    };
    row().gap(3.0).items_center().child(icon(mark, 12.0).color(ink)).child(
        text(scene.t(people::outcome_label(outcome, fresh)))
            .font(font::SMALL_MEDIUM)
            .color(ink)
            .nowrap(),
    )
}

/// Only what asks for a change can be fixed, and only while the pull request is open.
fn fix(scene: &Scene, item: &Item) -> Option<El> {
    let root = item.root();
    let remark = root.kind != CommentKind::Issue && root.outcome() != Some(Outcome::Approved);
    let words = visible_body(&root.body).is_some();
    if scene.detail.state != State::Open || !remark || !words {
        return None;
    }
    let item = item.clone();
    let hand = scene.on(move |app, tx, key| {
        handoff::hand_off(app, tx, key, |detail, beside| {
            let finding = match thread_of(&item) {
                Some(thread) if thread.path.is_some() => Finding::Thread(thread),
                _ => Finding::Comment(item.root()),
            };
            prompt::fix(detail, finding, beside)
        });
    });
    Some(fix_button(scene, format!("fix-{}", root.id), hand))
}

/// Quotes it in the composer. Only where one is on screen beside the panel.
pub fn to_chat(scene: &Scene, item: &Item) -> Option<El> {
    visible_body(&item.root().body).filter(|_| scene.in_thread())?;
    let quoted = item.clone();
    let hand = scene.on(move |app, tx, key| {
        handoff::hand_off(app, tx, key, |detail, _| {
            let thread = thread_of(&quoted).filter(|thread| thread.path.is_some());
            prompt::quote(detail, thread, quoted.root())
        });
    });
    Some(
        Button::icon(Icon::MessageSquarePlus, scene.t("Add to chat"))
            .key(format!("chat-{}", item.id()))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .tooltip(scene.t("Add to chat"))
            .on_press(hand)
            .build(scene.app),
    )
}

pub fn resolve_button(scene: &Scene, thread: &Thread) -> Option<El> {
    logic::can_resolve(scene.detail, thread).then_some(())?;
    let (id, next) = (thread.id.clone(), !thread.is_resolved);
    Some(
        Button::new(scene.t(if next { "Resolve" } else { "Unresolve" }))
            .key(format!("resolve-{id}"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .busy(scene.pr.is_busy(&format!("resolve-{id}")))
            .on_press(scene.on(move |app, tx, key| actions::resolve(app, tx, key, &id, next)))
            .build(scene.app),
    )
}

/// The line it is about, leading to the file in the code tab.
pub fn location(scene: &Scene, thread: Option<&Thread>, comment: &Comment) -> Option<El> {
    let path = thread.and_then(|thread| thread.path.clone()).or_else(|| comment.path.clone())?;
    let c = &scene.app.colors;
    let words = match thread.and_then(|thread| thread.line) {
        Some(line) => format!("{path}:{line}"),
        None => path.clone(),
    };
    let stale = thread.is_some_and(|thread| thread.is_outdated);
    let name = text(words.clone())
        .font(font::MONO)
        .color(c.text_muted)
        .truncate()
        .help_when_truncated(words)
        .shrink()
        .min_w(0.0);
    let name = if scene.detail.capabilities.diff {
        let show = scene.on(move |app, tx, key| {
            t3_pr_code::reveal_file(app, tx, &key.environment, &key.url, &path);
            state::show_tab(app, tx, key, state::Tab::Code);
        });
        name.hover_group()
            .group_color(c.link)
            .role("link")
            .cursor(rune::Cursor::Pointer)
            .on_press(show)
    } else {
        name
    };
    Some(
        row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(icon(Icon::FileCode2, 12.0).color(c.text_faint))
            .child(name)
            .children(
                stale.then(|| {
                    text(scene.t("Outdated")).font(font::SMALL).color(c.attention).nowrap()
                }),
            ),
    )
}

fn answers(scene: &Scene, cx: &mut Cx<App>, replies: &[Comment]) -> El {
    let rows: Vec<El> = replies.iter().map(|reply| answer(scene, cx, reply)).collect();
    col()
        .w_full()
        .gap(12.0)
        .pl(14.0)
        .border_sides([0.0, 0.0, 0.0, 2.0], scene.app.colors.hairline)
        .children(rows)
}

/// A reply: who and when above what they wrote.
pub fn answer(scene: &Scene, cx: &mut Cx<App>, reply: &Comment) -> El {
    col()
        .key(format!("reply-{}", reply.id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .min_h(24.0)
                .gap(8.0)
                .items_center()
                .child(identity(scene, reply))
                .child(el().grow(1.0))
                .children(reactions_of(scene, reply)),
        )
        .children(body(scene, cx, reply))
}

/// Replies the server did not send. The host has them.
pub fn rest_of_replies(scene: &Scene, thread: &Thread) -> Option<El> {
    let (count, more) = more_replies(thread);
    let words = "{count, plural, one {{count} more reply} other {{count} more replies}}";
    let words = if count > 0 { scene.count(words, count) } else { scene.t("More replies") };
    let url = thread.comments.first().and_then(|comment| comment.url.clone());
    more.then(|| {
        row().gap(8.0).items_center().child(muted(scene.app, words)).children(url.map(|url| {
            let open = move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url);
            text_button(scene.app, format!("rest-{}", thread.id), scene.t("View on host"), open)
        }))
    })
}

/// The words themselves, or the field that edits them. None when there is nothing to show.
pub fn body(scene: &Scene, cx: &mut Cx<App>, comment: &Comment) -> Option<El> {
    let app = scene.app;
    if let Some((_, edit)) = scene.pr.comment.as_ref().filter(|(id, _)| *id == comment.id) {
        return Some(edit_comment(scene, comment, edit));
    }
    let editable = logic::can_edit_comment(scene.detail, comment);
    let words = visible_body(&comment.body);
    if words.is_none() && !editable {
        return None;
    }
    let group = format!("body-{}", comment.id);
    let pencil = editable.then(|| {
        let comment = comment.clone();
        let edit = scene.on(move |app, tx, key| actions::edit_comment_text(app, tx, key, &comment));
        pencil(scene, "Edit comment", &group, edit)
    });
    let inner = format!("prose-{}", comment.id);
    let natural = cx.layout_size(&inner).map_or(0.0, |[_, height]| height);
    let long = natural > CLIP + SLACK;
    let slot = format!("full-{}", comment.id);
    let full = scene.pr.is_open(&slot, false);
    let words = words.unwrap_or_default();
    let prose =
        el().key(inner).w_full().child(prose(scene, cx, &format!("md-{}", comment.id), &words));
    let mut frame = col().key(format!("clip-{}", comment.id)).w_full().child(prose);
    if long {
        let height = if full { natural } else { CLIP };
        let fade = if full { 0.0 } else { 40.0 };
        frame = frame.clip_fade(0.0, 0.0, 0.0, fade).animated_height(height, motion::LAYOUT);
    }
    let more = long.then(|| {
        let label = scene.t(if full { "Show less" } else { "Show full comment" });
        text_button(app, format!("more-{}", comment.id), label, flip(scene, &slot))
    });
    Some(
        row()
            .key(group)
            .w_full()
            .gap(4.0)
            .items_start()
            .hover_group()
            .child(col().grow(1.0).shrink().min_w(0.0).gap(6.0).child(frame).children(more))
            .children(pencil),
    )
}

/// An edit button that waits for the pointer.
pub fn pencil(
    scene: &Scene,
    label: &str,
    group: &str,
    edit: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let button = Button::icon(Icon::Pencil, scene.t(label))
        .key(format!("{group}-edit"))
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .tooltip(scene.t(label))
        .on_press(edit)
        .build(scene.app);
    motion::reveal_on_hover(button.my(-2.0), group.to_owned())
}

fn edit_comment(scene: &Scene, comment: &Comment, edit: &TextEdit) -> El {
    let kind = comment.kind;
    Editor {
        id: format!("comment-{}", comment.id),
        label: "Edit comment",
        placeholder: "",
        saving: scene.pr.is_busy(&format!("comment-{}", comment.id)),
        blocked: edit.text.trim().is_empty(),
        field: |pr| pr.comment.as_mut().map(|(_, edit)| edit),
        save: move |app: &mut App, tx: &mut Tx, key: &state::Key| {
            actions::save_comment(app, tx, key, kind);
        },
        stop: |app, tx, key| {
            if let Some(pr) = state::pr_mut(app, key) {
                pr.comment = None;
                tx.animated();
            }
        },
    }
    .build(scene, edit)
}

/// A field for Markdown with Cancel and Save under it.
pub struct Editor<Save> {
    pub id: String,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub saving: bool,
    pub blocked: bool,
    pub field: fn(&mut state::Pr) -> Option<&mut TextEdit>,
    pub save: Save,
    pub stop: fn(&mut App, &mut Tx, &state::Key),
}

impl<Save: Fn(&mut App, &mut Tx, &state::Key) + Clone + 'static> Editor<Save> {
    pub fn build(self, scene: &Scene, edit: &TextEdit) -> El {
        let app = scene.app;
        let Self { id, saving, blocked, field, save, stop, .. } = self;
        let (typed, keyed, save_now) = (scene.key.clone(), scene.key.clone(), save.clone());
        let area = text_area(edit, scene.t(self.label), 4, 24)
            .placeholder(scene.t(self.placeholder))
            .autofocus()
            .disabled(saving)
            .on_edit(move |app: &mut App| {
                let pr = state::pr_mut(app, &typed).expect("the field is on screen");
                field(pr).expect("the field is on screen")
            })
            .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| match event.key {
                Key::Escape => {
                    stop(app, tx, &keyed);
                    true
                }
                Key::Enter if event.mods.cmd => {
                    save_now(app, tx, &keyed);
                    true
                }
                _ => false,
            })
            .build(&app.kit);
        let cancel = Button::new(scene.t("Cancel"))
            .key(format!("{id}-cancel"))
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .disabled(saving)
            .on_press(scene.on(stop));
        let keep = Button::new(scene.t(if saving { "Saving..." } else { "Save" }))
            .key(format!("{id}-save"))
            .primary()
            .size(ButtonSize::Sm)
            .busy(saving)
            .disabled(blocked)
            .on_press(scene.on(save));
        col().key(id).w_full().gap(8.0).transition(motion::swap()).child(area).child(
            row().w_full().gap(6.0).justify_end().child(cancel.build(app)).child(keep.build(app)),
        )
    }
}

const EMOJI: [(Emoji, &str, &str); 8] = [
    (Emoji::ThumbsUp, "\u{1F44D}", "thumbs up"),
    (Emoji::ThumbsDown, "\u{1F44E}", "thumbs down"),
    (Emoji::Laugh, "\u{1F604}", "laugh"),
    (Emoji::Hooray, "\u{1F389}", "hooray"),
    (Emoji::Confused, "\u{1F615}", "confused"),
    (Emoji::Heart, "\u{2764}\u{FE0F}", "heart"),
    (Emoji::Rocket, "\u{1F680}", "rocket"),
    (Emoji::Eyes, "\u{1F440}", "eyes"),
];

pub fn reactions_of(scene: &Scene, comment: &Comment) -> Option<El> {
    let can = logic::can_react(scene.detail, comment);
    reactions(scene, Some(&comment.id), &comment.reactions, can)
}

/// `subject` is a comment, or None for the description.
pub fn reactions(
    scene: &Scene,
    subject: Option<&str>,
    given: &[Reaction],
    can: bool,
) -> Option<El> {
    let app = scene.app;
    let viewer = scene.detail.viewer.as_deref().unwrap_or_default();
    let mut shown = given.to_vec();
    for ((about, emoji), on) in &scene.pr.reacting {
        if about == subject.unwrap_or_default() {
            actions::set_reaction(&mut shown, *emoji, *on, viewer);
        }
    }
    if shown.is_empty() && !can {
        return None;
    }
    let place = format!("react-{}", subject.unwrap_or("description"));
    let pills = EMOJI.iter().filter_map(|(emoji, glyph, name)| {
        let reaction = shown.iter().find(|it| it.content == *emoji && it.count > 0)?;
        Some(pill(scene, &place, subject, reaction, glyph, name, can))
    });
    let adds = can.then(|| {
        let popover = Popover::new(place.clone())
            .label(scene.t("Add a reaction"))
            .placement(Placement::TopEnd)
            .padding(4.0);
        let trigger = Button::icon(Icon::SmilePlus, scene.t("Add a reaction"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .build(app);
        popover.build(app, trigger, || {
            row().gap(2.0).children(EMOJI.iter().map(|(emoji, glyph, name)| {
                let mine = shown.iter().any(|it| it.content == *emoji && it.viewer_has_reacted);
                let close = place.clone();
                let react = react(scene, subject, *emoji, !mine);
                row()
                    .key(format!("{place}-{name}"))
                    .size(30.0, 30.0)
                    .center()
                    .radius(8.0)
                    .fill(if mine { app.colors.accent_soft() } else { rune::Color::TRANSPARENT })
                    .hover_fill(if mine { app.colors.accent_soft() } else { app.colors.hover() })
                    .role("button")
                    .label(scene.t(name))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(1.5, -1.5, app.colors.focus)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        t3_ui::close(app, tx, &close);
                        react(app, tx);
                    })
                    .child(text(*glyph).font(rune::TextStyle::new(16.0, 400.0)))
            }))
        })
    });
    // Its own room around the mark would push it off the edge it lines up with.
    let adds = adds.map(|adds| if subject.is_some() { adds.mr(-6.0) } else { adds });
    Some(row().gap(4.0).items_center().children(pills).children(adds))
}

fn react(
    scene: &Scene,
    subject: Option<&str>,
    emoji: Emoji,
    on: bool,
) -> impl Fn(&mut App, &mut Tx) + 'static {
    let subject = subject.map(str::to_owned);
    scene.on(move |app, tx, key| actions::react(app, tx, key, subject.clone(), emoji, on))
}

fn pill(
    scene: &Scene,
    place: &str,
    subject: Option<&str>,
    reaction: &Reaction,
    glyph: &str,
    name: &str,
    can: bool,
) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let mine = reaction.viewer_has_reacted;
    let ink = if mine { c.text } else { c.text_muted };
    let pill = row()
        .key(format!("{place}-pill-{name}"))
        .h(24.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(12.0)
        .fill(if mine { c.accent_soft() } else { c.hover() })
        .role("button")
        .label(format!("{}, {}", scene.t(name), reaction.count))
        .help(who(scene, reaction, name))
        .transition(motion::pop())
        .child(text(glyph.to_owned()).font(font::SMALL))
        .child(motion::number(
            app,
            format!("{place}-count-{name}"),
            reaction.count,
            font::SMALL,
            ink,
        ));
    if !can {
        return pill;
    }
    pill.hover_fill(if mine { c.accent_soft() } else { c.row_highlight })
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(react(scene, subject, reaction.content, !mine))
}

/// "You, ada and 2 others reacted with heart emoji".
fn who(scene: &Scene, reaction: &Reaction, name: &str) -> String {
    let viewer = scene.detail.viewer.as_deref().unwrap_or_default();
    let is_viewer = |actor: &&Actor| actor.login.eq_ignore_ascii_case(viewer);
    let mut names: Vec<String> =
        reaction.viewer_has_reacted.then(|| scene.t("You")).into_iter().collect();
    names.extend(
        reaction.actors.iter().filter(|actor| !is_viewer(actor)).map(|actor| actor.login.clone()),
    );
    names.truncate(3.min(reaction.count as usize));
    let others = (reaction.count as usize).saturating_sub(names.len());
    if others > 0 {
        names.push(scene.count(
            if names.is_empty() {
                "{count, plural, one {{count} person} other {{count} people}}"
            } else {
                "{count, plural, one {{count} other} other {{count} others}}"
            },
            others,
        ));
    }
    let last = names.pop().unwrap_or_default();
    let names = if names.is_empty() {
        last
    } else {
        t(
            scene.app,
            "{list} and {last}",
            &[("list", names.join(", ").into()), ("last", last.into())],
        )
    };
    let args = [("names", names.into()), ("emoji", scene.t(name).into())];
    t(scene.app, "{names} reacted with {emoji} emoji", &args)
}

/// A small mark beside words, such as "Resolved".
pub fn tag(scene: &Scene, mark: Option<Icon>, tone: Tone, words: &str) -> El {
    let ink = tone.color(scene.app);
    row()
        .gap(3.0)
        .items_center()
        .children(mark.map(|mark| icon(mark, 12.0).color(ink)))
        .child(text(scene.t(words)).font(font::SMALL).color(ink).nowrap())
}
