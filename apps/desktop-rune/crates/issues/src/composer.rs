//! Writing a comment, or a reply to one.

use rune::{Cursor, El, Key, KeyEvent, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, busy_mark, font, icon, menu, text_area,
};

use crate::detail::blocked;
use crate::detail_state::{DetailKey, Issue, held_mut, post_comment};
use crate::model::Detail;
use crate::words::actor_name;

pub const FIELD: &str = "issue-comment-field";

pub fn view(app: &App, key: &DetailKey, issue: &Issue, detail: &Detail, can_comment: bool) -> El {
    let c = &app.colors;
    let locked = !can_comment || issue.posting;
    let reply = issue.reply_to.as_deref().and_then(|id| issue.find_comment(id));
    let internal = detail.comment_audiences && !issue.public;

    let answering = reply.map(|comment| {
        let name = match &comment.author {
            Some(author) => actor_name(Some(author)).to_owned(),
            None => t(app, "a comment", &[]),
        };
        let at = key.clone();
        let cancel = Button::icon(Icon::X, t(app, "Cancel reply", &[]))
            .key("cancel-reply")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Micro)
            .on_press(move |app, tx| {
                held_mut(app, &at).reply_to = None;
                tx.animated();
                tx.focus(FIELD, true);
            })
            .build(app);
        let words = t(app, "Replying to {name}", &[("name", name.into())]);
        row()
            .w_full()
            .gap(4.0)
            .items_center()
            .child(text(words).font(font::SMALL).color(c.text_muted).truncate().shrink())
            .child(cancel)
    });

    let hint = if can_comment {
        t(app, if reply.is_some() { "Write a reply" } else { "Leave a comment" }, &[])
    } else {
        blocked(app, detail).unwrap_or_else(|| t(app, "You cannot comment here.", &[]))
    };
    let label = if reply.is_some() { "Write a reply" } else { "Add a comment" };
    let (at, typed) = (key.clone(), key.clone());
    let replying = reply.is_some();
    let field = text_area(&issue.draft, t(app, label, &[]), 2, 10)
        .placeholder(hint)
        .plain()
        .disabled(locked)
        .on_edit(move |app: &mut App| &mut held_mut(app, &at).draft)
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let mods = event.mods;
            match event.key {
                Key::Escape if replying && held_mut(app, &typed).draft.text.is_empty() => {
                    held_mut(app, &typed).reply_to = None;
                    tx.animated();
                }
                Key::Enter if (mods.cmd || mods.ctrl) && !mods.shift && !mods.alt => {
                    post_comment(app, tx, &typed);
                }
                _ => return false,
            }
            true
        })
        .build(&app.kit)
        .key(FIELD);

    let audience = detail.comment_audiences.then(|| {
        let name = |public| t(app, if public { "Reply to customer" } else { "Internal note" }, &[]);
        let trigger = Button::new(name(issue.public))
            .key("comment-audience")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .chevron()
            .disabled(locked)
            .build(app);
        menu(app, "comment-audience", trigger, |menu| {
            menu.items([false, true].map(|public| {
                let at = key.clone();
                MenuItem::new(name(public)).radio(issue.public == public).on_select(
                    move |app, tx| {
                        held_mut(app, &at).public = public;
                        tx.animated();
                    },
                )
            }))
        })
    });
    let ready = !locked && !issue.draft.text.trim().is_empty();
    let at = key.clone();
    let label = if issue.posting {
        t(app, "Posting comment", &[])
    } else {
        t_in(app, "verb, posts the comment", "Comment", &[])
    };
    let ink = if ready { c.canvas } else { c.text_faint };
    let mark =
        if issue.posting { busy_mark(app, 16.0) } else { icon(Icon::ArrowUp, 16.0).color(ink) };
    let send = row()
        .key("post-comment")
        .size(28.0, 28.0)
        .center()
        .radius(14.0)
        .fill(if ready { c.text_strong } else { c.raised })
        .role("button")
        .label(label.clone())
        .help(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 2.0, c.focus)
        .disabled(!ready)
        .cursor(if ready { Cursor::Pointer } else { Cursor::Default })
        .on_press(move |app: &mut App, tx: &mut Tx| post_comment(app, tx, &at))
        .child(mark);
    let card = col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(12.0)
        .fill(if internal { c.surface.mix(c.attention, 0.08) } else { c.surface })
        .border(1.0, if internal { c.attention.alpha(0.32) } else { c.border })
        .children(answering)
        .child(field)
        .child(row().w_full().items_center().children(audience).child(el().grow(1.0)).child(send));
    col().w_full().px(12.0).pt(8.0).pb(16.0).child(card)
}
