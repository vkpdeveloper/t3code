//! Conversations and unsent comments, as cards under the lines they are about.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{Cx, El, Key as Press, KeyEvent, TextEdit, Tx, col, el, row, text};
use rune_kit::diff::{DiffRowKind, DiffRowMeta, FileDiff, FileStatus, LineRef, Side};
use t3_core::{App, motion};
use t3_diff::{InlineDiff, spring_under};
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, text_area};

use crate::act;
use crate::handoff;
use crate::load;
use crate::model::{Comment, Pending, Thread};
use crate::reactions::{picker, reactions};
use crate::state::{Key, Review, find, find_mut};

/// Comments drawn ahead of time, by id: markdown needs the view's context, and the diff draws its
/// rows without one.
#[derive(Clone, Default)]
pub struct Bodies(Rc<HashMap<String, El>>);

impl Bodies {
    pub fn draw(app: &App, cx: &mut Cx<App>, review: &Review, threads: &[&Thread]) -> Self {
        let mut drawn = HashMap::new();
        for thread in threads {
            for comment in review.comments(thread).0 {
                drawn.insert(comment.id.clone(), body(app, cx, thread, comment));
            }
        }
        Self(Rc::new(drawn))
    }
}

/// A piece of a comment: prose, or lines it proposes instead of the ones it is about.
#[derive(Debug, PartialEq)]
enum Part<'a> {
    Prose(&'a str),
    Suggestion(&'a str),
}

fn parts(body: &str) -> Vec<Part<'_>> {
    const OPEN: &str = "```suggestion";
    let mut parts = Vec::new();
    let mut rest = body;
    while let Some(at) = rest
        .match_indices(OPEN)
        .map(|(at, _)| at)
        .find(|at| *at == 0 || rest.as_bytes()[at - 1] == b'\n')
    {
        let (before, block) = rest.split_at(at);
        let Some((_, lines)) = block.split_once('\n') else { break };
        // An empty suggestion deletes the lines: its fence closes at once.
        let end = if lines.starts_with("```") { Some(0) } else { lines.find("\n```") };
        let Some(end) = end else { break };
        if !before.trim().is_empty() {
            parts.push(Part::Prose(before.trim_end()));
        }
        parts.push(Part::Suggestion(&lines[..end]));
        let after = lines[end..].trim_start_matches('\n').trim_start_matches('`');
        rest = after.strip_prefix('\n').unwrap_or(after);
    }
    if !rest.trim().is_empty() {
        parts.push(Part::Prose(rest));
    }
    parts
}

fn body(app: &App, cx: &mut Cx<App>, thread: &Thread, comment: &Comment) -> El {
    let mut drawn = col().w_full().gap(8.0);
    for (index, part) in parts(&comment.body).iter().enumerate() {
        let key = format!("pr-comment-{}-{index}", comment.id);
        drawn = drawn.child(match part {
            Part::Prose(words) => t3_markdown::markdown(app, cx, &key, words, false, None),
            Part::Suggestion(lines) => suggestion(app, &key, thread, lines),
        });
    }
    drawn
}

fn suggestion(app: &App, key: &str, thread: &Thread, lines: &str) -> El {
    let c = &app.colors;
    let mut file = FileDiff::from_texts(&*thread.path, "", &format!("{lines}\n"));
    file.status = FileStatus::Modified;
    for line in file.hunks.iter_mut().flat_map(|hunk| &mut hunk.lines) {
        // Hosts do not say which lines it replaces, so it is not numbered.
        line.new = None;
    }
    let content = if lines.is_empty() {
        text(t(app, "Delete these lines", &[]))
            .font(font::SMALL)
            .color(c.text_muted)
            .px(10.0)
            .py(6.0)
    } else {
        t3_diff::inline(app, key, &InlineDiff::new(vec![file]), 200)
    };
    let title = text(t(app, "Suggested change", &[])).font(font::SMALL).color(c.text_muted);
    let lines = col().w_full().radius(8.0).fill(c.canvas).clip_rounded(8.0).child(content);
    col().w_full().gap(4.0).child(title).child(lines)
}

fn quiet(key: String, label: String) -> Button {
    Button::new(label).key(key).kind(ButtonKind::GhostMuted).size(ButtonSize::Xs)
}

fn card_key(id: &str) -> String {
    format!("pr-thread-{id}")
}

/// A conversation. `loose` ones have no line to sit on, and start folded once resolved.
pub fn card(app: &App, key: &Key, id: &str, bodies: &Bodies, loose: bool) -> El {
    let Some(review) = find(app, key) else { return el() };
    let Some(thread) = review.thread(id) else { return el() };
    let folded = review.notes.turned.contains(id) != (loose && thread.is_resolved);
    let (comments, more) = review.comments(thread);
    let content = (!folded).then(|| {
        let list = comments.iter().map(|comment| self::comment(app, key, review, comment, bodies));
        let mut buttons: Vec<El> =
            more.then(|| load_more(app, key, review, id)).into_iter().collect();
        let mut writing = None;
        if review.can_reply() {
            match review.notes.replies.get(id).filter(|_| review.notes.replying.contains(id)) {
                Some(edit) => writing = Some(reply_writer(app, key, review, id, edit)),
                None => buttons.push(reply(app, key, id)),
            }
        }
        // A button's words line up with the comment's, so its own padding hangs outside.
        let buttons = (!buttons.is_empty()).then(|| row().px(5.0).gap(2.0).children(buttons));
        let bottom = if writing.is_none() && buttons.is_some() { 6.0 } else { 12.0 };
        col()
            .w_full()
            .pb(bottom)
            .gap(8.0)
            .child(col().w_full().px(12.0).gap(12.0).children(list))
            .children(buttons)
            .children(writing.map(|writer| el().w_full().px(12.0).child(writer)))
    });
    let card = t3_diff::card(app)
        .key(card_key(id))
        .child(head(app, key, review, thread, folded))
        .children(content);
    t3_diff::under_line(card)
}

fn head(app: &App, key: &Key, review: &Review, thread: &Thread, folded: bool) -> El {
    let c = &app.colors;
    let id = thread.id.clone();
    let busy = review.notes.busy.is_some();
    let on = |run: fn(&mut App, &mut Tx, &Key, &str)| {
        let (key, id) = (key.clone(), id.clone());
        move |app: &mut App, tx: &mut Tx| run(app, tx, &key, &id)
    };
    let (mark, hue, state) = if thread.is_resolved {
        (Icon::CircleCheck, c.success, "Resolved")
    } else {
        (Icon::Circle, c.text_muted, "Open")
    };
    let state = t_in(app, "review thread state", state, &[]);
    let count = crate::counted(app, "{count} comment", "{count} comments", thread.count());
    let title = row()
        .key(format!("pr-thread-fold-{id}"))
        .h(24.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .role("button")
        .expanded(!folded)
        .label(format!("{state}, {count}"))
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(on(|app, tx, key, id| {
            let Some(review) = find_mut(app, key) else { return };
            if !review.notes.turned.remove(id) {
                review.notes.turned.insert(id.to_owned());
            }
            spring_under(tx, card_key(id));
        }))
        .child(icon(mark, 14.0).color(hue))
        .child(
            text(format!("{state} \u{b7} {count}"))
                .font(font::SMALL)
                .color(c.text_muted)
                .hover(c.text)
                .nowrap(),
        );
    let outdated = thread.is_outdated.then(|| {
        text(t_in(app, "review thread state", "Outdated", &[]))
            .font(font::SMALL)
            .color(c.text_faint)
            .nowrap()
    });
    let agent = handoff::is_available(app, key);
    let fix = agent.then(|| {
        let label = if handoff::has_thread(app, key) { "Fix" } else { "Fix in a thread" };
        quiet(format!("pr-thread-fix-{id}"), t(app, label, &[]))
            .lead(Icon::Hammer)
            .on_press(on(handoff::fix))
            .build(app)
    });
    let says_something = thread.comments.iter().any(|comment| !comment.body.trim().is_empty());
    let chat = (handoff::has_thread(app, key) && says_something).then(|| {
        quiet(format!("pr-thread-chat-{id}"), t(app, "Add to chat", &[]))
            .lead(Icon::MessageSquarePlus)
            .on_press(on(handoff::add_to_chat))
            .build(app)
    });
    let resolve = review.can_resolve(thread).then(|| {
        let label = if thread.is_resolved { "Unresolve" } else { "Resolve" };
        quiet(format!("pr-thread-resolve-{id}"), t(app, label, &[]))
            .disabled(busy)
            .on_press(on(|app, _, key, id| {
                let resolved = find(app, key).and_then(|it| it.thread(id)).map(|it| it.is_resolved);
                if let Some(resolved) = resolved {
                    act::set_resolved(app, key, id, !resolved);
                }
            }))
            .build(app)
    });
    row()
        .w_full()
        .min_h(36.0)
        .px(12.0)
        .py(6.0)
        .flex_wrap()
        .gaps(2.0, 8.0)
        .items_center()
        .child(title)
        .children(outdated)
        .child(el().grow(1.0))
        .child(row().gap(2.0).items_center().children(fix).children(chat).children(resolve))
}

fn comment(app: &App, key: &Key, review: &Review, comment: &Comment, bodies: &Bodies) -> El {
    let c = &app.colors;
    let id = &comment.id;
    let group = format!("pr-comment-{id}");
    let name = comment.author.as_ref().and_then(|author| author.name.as_deref());
    let time = parse_time(&comment.created_at).map(|at| {
        text(tr(app).ago(at, now_ms()))
            .font(font::SMALL)
            .color(c.text_faint)
            .nowrap()
            .help(tr(app).full_time(at))
    });
    let editing = review.notes.editing.as_ref().filter(|(edited, _)| edited == id);
    let edit = (editing.is_none() && review.can_edit(comment)).then(|| {
        let (key, id) = (key.clone(), id.clone());
        let button = Button::icon(Icon::Pencil, t(app, "Edit comment", &[]))
            .key(format!("pr-comment-edit-{id}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Micro)
            .on_press(move |app, tx| edit_comment(app, tx, &key, &id));
        t3_ui::motion::reveal_on_hover(button.build(app), group.clone())
    });
    let head = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(comment.face(app, 16.0))
        .child(
            text(comment.login().to_owned())
                .font(font::SMALL_MEDIUM)
                .color(c.text)
                .truncate()
                .help(name.unwrap_or(comment.login())),
        )
        .children(time)
        .child(el().grow(1.0))
        .children(edit)
        .child(reactions(app, key, review, comment));
    let picking = review.notes.picking.as_ref() == Some(id);
    let body = match editing {
        Some((_, text)) => editor(app, key, review, id, text),
        None => bodies.0.get(id).cloned().unwrap_or_else(|| {
            text(comment.body.clone()).font(font::BODY).color(c.text_prose).wrap()
        }),
    };
    col()
        .key(group)
        .w_full()
        .gap(4.0)
        .hover_group()
        .child(head)
        .children(picking.then(|| picker(app, key, comment)))
        .child(body)
}

fn edit_comment(app: &mut App, tx: &mut Tx, key: &Key, id: &str) {
    let Some(review) = find_mut(app, key) else { return };
    let threads = &review.activity.review_threads;
    let more = review.notes.more.values().flat_map(|more| &more.comments);
    let mut all = threads.iter().flat_map(|thread| &thread.comments).chain(more);
    let Some(comment) = all.find(|comment| comment.id == id) else { return };
    review.notes.editing = Some((id.to_owned(), TextEdit::new(comment.body.clone())));
    tx.motion(motion::LAYOUT);
    tx.focus("pr-comment-field", false);
    tx.scroll_into_view("pr-comment-writer");
}

fn editor(app: &App, key: &Key, review: &Review, id: &str, edit: &TextEdit) -> El {
    let saving = review.notes.busy.as_deref() == Some(id);
    let empty = edit.text.trim().is_empty();
    writer(
        app,
        Writer {
            name: "pr-comment",
            label: t(app, "Edit comment", &[]),
            placeholder: String::new(),
            send: t(app, "Save", &[]),
            edit,
            rows: 3,
            waiting: saving,
            ready: !empty && review.notes.busy.is_none(),
            key,
            get: |review, _| review.notes.editing.as_mut().map(|(_, text)| text),
            id,
            cancel: |app, key, _| {
                if let Some(review) = find_mut(app, key) {
                    review.notes.editing = None;
                }
            },
            submit: |app, key, _| act::save_edit(app, key),
        },
    )
}

fn load_more(app: &App, key: &Key, review: &Review, id: &str) -> El {
    let loading = review.notes.more.get(id).is_some_and(|more| more.loading);
    let label = if loading { "Loading..." } else { "Load more comments" };
    let (key, thread) = (key.clone(), id.to_owned());
    quiet(format!("pr-thread-more-{id}"), t(app, label, &[]))
        .disabled(loading)
        .on_press(move |app, _| load::more_comments(app, &key, &thread))
        .build(app)
}

fn reply(app: &App, key: &Key, id: &str) -> El {
    let (key, id) = (key.clone(), id.to_owned());
    quiet(format!("pr-thread-reply-{id}"), t_in(app, "verb, button", "Reply", &[]))
        .on_press(move |app, tx| {
            let Some(review) = find_mut(app, &key) else { return };
            review.notes.replying.insert(id.clone());
            review.notes.replies.entry(id.clone()).or_default();
            tx.motion(motion::LAYOUT);
            tx.focus(format!("pr-reply-{id}-field"), false);
            tx.scroll_into_view(format!("pr-reply-{id}-writer"));
        })
        .build(app)
}

fn reply_writer(app: &App, key: &Key, review: &Review, id: &str, edit: &TextEdit) -> El {
    writer(
        app,
        Writer {
            name: &format!("pr-reply-{id}"),
            label: t(app, "Reply to this conversation", &[]),
            placeholder: t_in(app, "noun, placeholder", "Reply", &[]),
            send: t_in(app, "verb, button", "Reply", &[]),
            edit,
            rows: 2,
            waiting: review.notes.busy.as_deref() == Some(id),
            ready: !edit.text.trim().is_empty() && review.notes.busy.is_none(),
            key,
            get: |review, id| review.notes.replies.get_mut(id),
            id,
            cancel: |app, key, id| {
                if let Some(review) = find_mut(app, key) {
                    review.notes.replying.remove(id);
                }
            },
            submit: act::reply,
        },
    )
}

/// A field with Cancel and a button that sends it, about the comment or conversation `id`.
struct Writer<'a> {
    name: &'a str,
    label: String,
    placeholder: String,
    send: String,
    edit: &'a TextEdit,
    rows: usize,
    waiting: bool,
    ready: bool,
    key: &'a Key,
    id: &'a str,
    get: for<'r> fn(&'r mut Review, &str) -> Option<&'r mut TextEdit>,
    cancel: fn(&mut App, &Key, &str),
    submit: fn(&mut App, &Key, &str),
}

fn writer(app: &App, w: Writer) -> El {
    let Writer { get, cancel, submit, ready, .. } = w;
    let of = || (w.key.clone(), w.id.to_owned());
    let (edited, pressed, left, sent) = (of(), of(), of(), of());
    let field = text_area(w.edit, w.label, w.rows, 12)
        .placeholder(w.placeholder)
        .on_edit_opt(move |app: &mut App| get(find_mut(app, &edited.0)?, &edited.1))
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| match event.key {
            Press::Escape => {
                cancel(app, &pressed.0, &pressed.1);
                tx.motion(motion::LAYOUT);
                true
            }
            Press::Enter if event.mods.cmd || event.mods.ctrl => {
                submit(app, &pressed.0, &pressed.1);
                true
            }
            _ => false,
        })
        .build(&app.kit)
        .key(format!("{}-field", w.name));
    let buttons = row()
        .w_full()
        .gap(6.0)
        .justify_end()
        .child(
            Button::new(t(app, "Cancel", &[]))
                .key(format!("{}-cancel", w.name))
                .ghost()
                .size(ButtonSize::Xs)
                .on_press(move |app, tx| {
                    cancel(app, &left.0, &left.1);
                    tx.motion(motion::LAYOUT);
                })
                .build(app),
        )
        .child(
            Button::new(w.send)
                .key(format!("{}-send", w.name))
                .primary()
                .size(ButtonSize::Xs)
                .busy(w.waiting)
                .disabled(!ready)
                .on_press(move |app, _| submit(app, &sent.0, &sent.1))
                .build(app),
        );
    col().key(format!("{}-writer", w.name)).w_full().gap(8.0).child(field).child(buttons)
}

/// A comment that goes out with the review.
pub fn pending(app: &App, key: &Key, comment: &Pending) -> El {
    let c = &app.colors;
    let (key, id) = (key.clone(), comment.id.clone());
    let discard = Button::icon(Icon::Trash2, t(app, "Discard this comment", &[]))
        .key(format!("pr-pending-discard-{id}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| {
            act::remove_pending(app, &key, &id);
            tx.motion(motion::LAYOUT);
        });
    let words = t(app, "Pending. Sent when you submit the review", &[]);
    let head = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(icon(Icon::MessageSquare, 14.0).color(c.text_muted))
        .child(text(words).font(font::SMALL).color(c.text_muted).truncate())
        .child(el().grow(1.0))
        .child(discard.build(app));
    let card = t3_diff::card(app)
        .key(format!("pr-pending-{}", comment.id))
        .px(12.0)
        .pt(6.0)
        .pb(12.0)
        .gap(4.0)
        .child(head)
        .child(text(comment.body.clone()).font(font::BODY).color(c.text_prose).wrap());
    t3_diff::under_line(card)
}

/// Adds the people behind a line's resolved conversations to its end, to open them again.
pub fn mark_resolved(app: &App, key: &Key, row_meta: DiffRowMeta, line: El) -> El {
    let Some(review) = find(app, key).filter(|review| !review.code.resolved.is_empty()) else {
        return line;
    };
    if row_meta.kind != DiffRowKind::Line {
        return line;
    }
    let at = |side, number: Option<u32>| {
        let line = LineRef::new(side, number?);
        review.code.resolved.get(&(row_meta.file, line))
    };
    let found = at(Side::New, row_meta.new_line).or_else(|| at(Side::Old, row_meta.old_line));
    let Some(found) = found else { return line };
    let c = &app.colors;
    let threads: Vec<&Thread> =
        found.iter().filter_map(|index| review.activity.review_threads.get(*index)).collect();
    let mut people: Vec<&Comment> = Vec::new();
    for comment in threads.iter().flat_map(|thread| &thread.comments) {
        if people.iter().all(|other| other.login() != comment.login()) {
            people.push(comment);
        }
    }
    let mut faces: Vec<El> = people.iter().take(3).map(|said| said.face(app, 15.0)).collect();
    if faces.is_empty() {
        faces.push(t3_ui::avatar(app, "ghost", None, 15.0));
    }
    let width = faces.len() as f32 * 11.0 + 5.0;
    let ids: Vec<String> = threads.iter().map(|thread| thread.id.clone()).collect();
    let open =
        ids.iter().all(|id| review.notes.kept.contains(id) || review.notes.opened.contains(id));
    let label = crate::counted(
        app,
        "Resolved conversation",
        "{count} resolved conversations",
        threads.len(),
    );
    let faces = faces.into_iter().enumerate().map(|(index, face)| {
        el().pin(Some(index as f32 * 11.0), Some(0.0), None, None)
            .radius(8.0)
            .border(1.0, c.canvas)
            .child(face)
    });
    let key = key.clone();
    let held = format!("pr-resolved-{}", ids[0]);
    let marks = el()
        .key(held.clone())
        .pin(None, Some(2.0), Some(12.0), None)
        .size(width, 16.0)
        .radius(8.0)
        .role("button")
        .expanded(open)
        .label(label.clone())
        .help(label)
        .cursor(rune::Cursor::Pointer)
        .opacity(if open { 1.0 } else { 0.75 })
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Some(review) = find_mut(app, &key) {
                review.show_resolved(&ids, !open);
            }
            spring_under(tx, held.clone());
        })
        .children(faces);
    line.child(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_told_from_prose() {
        let body = "Try this\n```suggestion\nlet a = 1;\nlet b = 2;\n```\nor not";
        assert_eq!(
            parts(body),
            [
                Part::Prose("Try this"),
                Part::Suggestion("let a = 1;\nlet b = 2;"),
                Part::Prose("or not")
            ]
        );
        assert_eq!(parts("```suggestion:-0+0\r\n```"), [Part::Suggestion("")]);
        let open = "```suggestion\nnever closed";
        assert_eq!(parts(open), [Part::Prose(open)]);
        assert_eq!(parts("use ```suggestion\nx\n```").len(), 1);
    }
}
