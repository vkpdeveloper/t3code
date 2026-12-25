//! Comments and events of an issue, oldest first, with replies under what they answer.

use std::collections::HashMap;

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_markdown::markdown;
use t3_prefs::{parse_time, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, Placement, Popover, Tone, badge,
    close, confirm, font, menu, motion, open_link,
};

use crate::detail::{editor, section};
use crate::detail_state::{
    DetailKey, Issue, delete_comment, edit_comment, held_mut, load_older, react, save_comment,
};
use crate::model::{Comment, Detail, Event, Reaction};
use crate::parts::{faint, note, open_beside, person, text_link, when};
use crate::words::{Access, REACTIONS, ago, event_sentence, full_time};

/// Everything a comment needs to know about where it stands.
struct Place<'a> {
    key: &'a DetailKey,
    issue: &'a Issue,
    detail: &'a Detail,
    access: &'a Access,
    thread: Option<&'a ThreadRef>,
}

pub fn activity(
    app: &App,
    cx: &mut Cx<App>,
    key: &DetailKey,
    issue: &Issue,
    detail: &Detail,
    access: &Access,
    thread: Option<&ThreadRef>,
) -> El {
    let place = Place { key, issue, detail, access, thread };
    let comments = issue.comments();
    let loaded = |id: &String| comments.iter().any(|comment| comment.id == *id);
    let mut replies: HashMap<&str, Vec<&Comment>> = HashMap::new();
    let mut timeline: Vec<(Option<i64>, Item)> = Vec::new();
    for &comment in &comments {
        match comment.parent_id.as_ref().filter(|id| loaded(id)) {
            Some(parent) => replies.entry(parent).or_default().push(comment),
            None => timeline.push((parse_time(&comment.created_at), Item::Comment(comment))),
        }
    }
    let events = detail.events.iter();
    timeline.extend(events.map(|event| (parse_time(&event.created_at), Item::Event(event))));
    timeline.sort_by_key(|(at, _)| *at);
    for replies in replies.values_mut() {
        replies.sort_by_key(|reply| parse_time(&reply.created_at));
    }

    let older = issue.next_older().map(|_| {
        let label = if issue.loading_older { "Loading…" } else { "Load older comments" };
        let at = key.clone();
        row().child(
            Button::new(t(app, label, &[]))
                .key("load-older")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Sm)
                .disabled(issue.loading_older)
                .on_press(move |app, tx| load_older(app, tx, &at))
                .build(app),
        )
    });
    let message = if detail.comments_unavailable {
        Some("Comments could not be loaded.")
    } else if timeline.is_empty() {
        Some("Nothing has happened here yet.")
    } else {
        None
    };
    let items: Vec<El> = timeline
        .into_iter()
        .map(|(_, item)| match item {
            Item::Comment(comment) => {
                let replies = replies.get(comment.id.as_str()).map(Vec::as_slice);
                card(app, cx, &place, comment, replies.unwrap_or_default())
            }
            Item::Event(event) => event_line(app, &place, event),
        })
        .collect();
    let count = detail.issue.comment_count;
    let title = if count > 0 {
        t(app, "Activity ({count})", &[("count", tr(app).count(count).into())])
    } else {
        t(app, "Activity", &[])
    };
    let content = col()
        .w_full()
        .gap(12.0)
        .children(older)
        .children(message.map(|words| note(app, t(app, words, &[]))))
        .children(items);
    section(app, "activity", &title, None, content)
}

enum Item<'a> {
    Comment(&'a Comment),
    Event(&'a Event),
}

fn card(app: &App, cx: &mut Cx<App>, place: &Place, comment: &Comment, replies: &[&Comment]) -> El {
    let c = &app.colors;
    let own = content(app, cx, place, comment);
    let answers: Vec<El> = replies.iter().map(|reply| content(app, cx, place, reply)).collect();
    let answers = (!answers.is_empty()).then(|| {
        col()
            .w_full()
            .mt(4.0)
            .pl(12.0)
            .gap(12.0)
            .border_sides([0.0, 0.0, 0.0, 1.0], c.border)
            .children(answers)
    });
    let card = col()
        .key(format!("comment {}", comment.id))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(8.0)
        .border(1.0, c.hairline)
        .child(own)
        .children(answers);
    if comment.internal {
        card.fill(c.attention.alpha(0.06)).border(1.0, c.attention.alpha(0.32))
    } else {
        card
    }
}

fn content(app: &App, cx: &mut Cx<App>, place: &Place, comment: &Comment) -> El {
    let c = &app.colors;
    let key = place.key;
    let editing = place.issue.comment.as_ref().filter(|(id, _)| *id == comment.id);
    let time = match &comment.url {
        Some(url) => {
            let url = url.clone();
            let words = ago(app, &comment.created_at);
            let open = move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url);
            let id = format!("time {}", comment.id);
            text_link(app, id, words, font::SMALL, c.text_muted, open)
                .help(full_time(app, &comment.created_at))
        }
        None => when(app, &comment.created_at),
    };
    let edited = comment
        .edited_at
        .is_some()
        .then(|| faint(app, t_in(app, "a comment was rewritten", "edited", &[])));
    let internal =
        comment.internal.then(|| badge(app, t(app, "Internal note", &[]), Tone::Warning));
    let group = format!("comment-content {}", comment.id);
    let head = row()
        .w_full()
        .h(24.0)
        .gap(8.0)
        .items_center()
        .child(person(app, comment.author.as_ref(), font::SMALL_MEDIUM))
        .children(internal)
        .child(time)
        .children(edited)
        .child(el().grow(1.0))
        .children(
            editing
                .is_none()
                .then(|| motion::reveal_on_hover(actions(app, place, comment), group.clone())),
        );
    let body = match editing {
        Some((_, editing)) => {
            let [at, save, cancel] = [(); 3].map(|()| key.clone());
            editor(
                app,
                "issue-comment",
                &t(app, "Edit comment", &[]),
                editing,
                move |app| held_mut(app, &at).comment.as_mut().map(|(_, editing)| editing),
                move |app, tx| save_comment(app, tx, &save),
                move |app, tx| {
                    held_mut(app, &cancel).comment = None;
                    tx.instant();
                },
            )
        }
        None => {
            let id = format!("comment-body {}", comment.id);
            markdown(app, cx, &id, &comment.body, false, place.thread)
        }
    };
    let below = comment.reactions.as_ref();
    let below = below.map(|all| reactions(app, key, Some(&comment.id), all, place.access.react));
    col().key(group).w_full().gap(8.0).hover_group().child(head).child(body).children(below)
}

fn actions(app: &App, place: &Place, comment: &Comment) -> El {
    let can_write = place.access.comment;
    let answers = can_write && place.detail.capabilities.comment_replies;
    let reply = (answers && comment.parent_id.is_none()).then(|| {
        let (at, id) = (place.key.clone(), comment.id.clone());
        Button::icon(Icon::Reply, t(app, "Reply", &[]))
            .key(format!("reply {}", comment.id))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| {
                held_mut(app, &at).reply_to = Some(id.clone());
                tx.animated();
                tx.focus(crate::composer::FIELD, true);
            })
            .build(app)
    });
    let more = (can_write && comment.viewer_can_edit).then(|| {
        let name = format!("comment-actions {}", comment.id);
        let trigger = Button::icon(Icon::Ellipsis, t(app, "Comment actions", &[]))
            .key(name.clone())
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .build(app);
        menu(app, &name, trigger, |menu| {
            let (edit, id) = (place.key.clone(), comment.id.clone());
            let (delete, gone) = (edit.clone(), id.clone());
            menu.placement(Placement::BottomEnd)
                .item(
                    MenuItem::new(t(app, "Edit", &[]))
                        .icon(Icon::Pencil)
                        .on_select(move |app, tx| edit_comment(app, tx, &edit, &id)),
                )
                .item(MenuItem::new(t(app, "Delete", &[])).icon(Icon::Trash2).danger().on_select(
                    move |app, tx| {
                        let (at, id) = (delete.clone(), gone.clone());
                        let ask = Confirm::new(t(app, "Delete this comment?", &[]))
                            .action(t(app, "Delete", &[]))
                            .danger()
                            .on_confirm(move |app, tx| delete_comment(app, tx, &at, &id));
                        confirm(app, tx, ask);
                    },
                ))
        })
    });
    row().gap(2.0).children(reply).children(more)
}

/// The reactions something has, and the button that adds one. `comment` is None for the issue.
pub fn reactions(
    app: &App,
    key: &DetailKey,
    comment: Option<&str>,
    all: &[Reaction],
    can_react: bool,
) -> El {
    let c = &app.colors;
    let subject = comment.unwrap_or("issue");
    let known = |content: &str| REACTIONS.iter().find(|(id, ..)| *id == content);
    let pills = all.iter().filter(|it| it.count > 0).filter_map(|reaction| {
        let (id, emoji, name) = *known(&reaction.content)?;
        let (at, on) = (key.clone(), comment.map(str::to_owned));
        let mine = reaction.viewer_has_reacted;
        let who = reaction.actors.join(", ");
        let pill = row()
            .key(format!("reaction {subject} {id}"))
            .h(24.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(12.0)
            .border(1.0, if mine { c.accent } else { c.border })
            .role("button")
            .label(format!("{} {}", t(app, name, &[]), reaction.count))
            .child(text(emoji).font(font::SMALL))
            .child(text(tr(app).count(reaction.count)).font(font::TINY_MEDIUM).color(c.text));
        let pill = if mine { pill.fill(c.accent.alpha(0.14)) } else { pill };
        let pill = if who.is_empty() { pill } else { pill.help(who) };
        Some(if can_react {
            pill.focusable(true)
                .press_on_return()
                .focus_ring(1.5, 0.0, c.focus)
                .hover_fill(c.row_hover)
                .on_press(move |app: &mut App, tx: &mut Tx| react(app, tx, &at, on.as_deref(), id))
        } else {
            pill
        })
    });
    let add = can_react.then(|| {
        let popup = format!("add-reaction {subject}");
        let trigger = Button::icon(Icon::SmilePlus, t(app, "Add a reaction", &[]))
            .key(popup.clone())
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .build(app);
        let label = t(app, "Add a reaction", &[]);
        Popover::new(popup.clone()).label(label).padding(4.0).build(app, trigger, || {
            row().gap(2.0).children(REACTIONS.map(|(id, emoji, name)| {
                let (at, on) = (key.clone(), comment.map(str::to_owned));
                let popup = popup.clone();
                row()
                    .key(format!("react {id}"))
                    .size(32.0, 32.0)
                    .center()
                    .radius(6.0)
                    .hover_fill(c.row_hover)
                    .role("button")
                    .label(t(app, name, &[]))
                    .help(t(app, name, &[]))
                    .focusable(true)
                    .press_on_return()
                    .focus_ring(1.5, -1.5, c.focus)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        close(app, tx, &popup);
                        react(app, tx, &at, on.as_deref(), id);
                    })
                    .child(text(emoji).font(font::BODY))
            }))
        })
    });
    row().w_full().gap(4.0).items_center().flex_wrap().children(pills).children(add)
}

fn event_line(app: &App, place: &Place, event: &Event) -> El {
    let c = &app.colors;
    let sentence = event_sentence(app, event);
    let words = |part: &str| text(part.trim().to_owned()).font(font::SMALL).color(c.text_muted);
    let source = event.reference.as_ref().zip(event.detail.as_ref());
    let split =
        source.and_then(|(source, name)| Some((source, name, sentence.split_once(&**name)?)));
    let sentence = match split {
        Some((source, name, (before, after))) => {
            let (from, thread, source) = (place.key.clone(), place.thread.cloned(), source.clone());
            let link = text_link(
                app,
                format!("event-source {}", event.id),
                name.clone(),
                font::SMALL,
                c.text,
                move |app, tx| {
                    let pull_request = source.kind == "pull-request";
                    open_beside(app, tx, &from, thread.as_ref(), pull_request, &source.url);
                },
            );
            row()
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .children((!before.trim().is_empty()).then(|| words(before)))
                .child(link)
                .children((!after.trim().is_empty()).then(|| words(after)))
        }
        None => row().shrink().min_w(0.0).child(words(&sentence).truncate().shrink()),
    };
    row()
        .key(format!("event {}", event.id))
        .w_full()
        .px(4.0)
        .gap(6.0)
        .items_center()
        .child(person(app, event.actor.as_ref(), font::SMALL))
        .child(sentence)
        .child(when(app, &event.created_at))
}
