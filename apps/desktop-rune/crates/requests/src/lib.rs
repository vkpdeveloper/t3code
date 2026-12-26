//! Approvals, questions, secret and link requests.

mod answer;
mod approval;
mod approval_text;
mod link;
mod machines;
pub mod pasted;
mod question;
mod secret;
mod send;
mod state;

use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, Transition, Tx, col};
use t3_core::{App, ThreadRef};
use t3_store::{DetailChanged, Item, ItemBody, ShellChanged, Store};
use t3_ui::{motion, separator};

use state::Requests;

pub use approval_text::spelled_out;

pub fn register(app: &mut App) {
    app.insert(Requests::default());
    app.on::<ShellChanged>(|app, _, changed| state::shell_changed(app, &changed.0));
    app.on::<DetailChanged>(|app, tx, changed| {
        state::animate_news(app, tx, &changed.0);
        state::tidy(app, tx, &changed.0);
    });
}

/// Whether the agent is stopped until the person approves or answers something in this thread, so
/// that the card stands where the composer was. Requests of subagents, secrets and links do not
/// count: the thread can be written to while they wait.
pub fn waiting(app: &App, thread: &ThreadRef) -> bool {
    let detail = app.get::<Store>().detail(thread);
    detail.is_some_and(|detail| {
        !detail.pending_requests().is_empty() || !detail.pending_questions().is_empty()
    })
}

/// Draws a secret or link request, and nothing for any other item.
pub fn item_card(app: &App, thread: &ThreadRef, item: &Arc<Item>) -> Option<El> {
    let content = match &item.body {
        ItemBody::SecretRequest(request) => secret::view(app, thread, item, request),
        ItemBody::LinkRequest(request) => link::view(app, thread, item, request),
        _ => return None,
    };
    Some(content.key(format!("item-{}", item.id)))
}

/// What waits for an answer, on a card of its own. Empty when nothing does.
pub fn card(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let room = room(cx);
    let content = content(app, thread, room).map(|content| {
        let c = &app.colors;
        let edge = if content.failed { c.error.alpha(0.5) } else { c.composer_border };
        content.list.radius(16.0).fill(c.composer).border(1.0, edge).transition(
            Transition::opacity().combined(Transition::offset(0.0, 12.0)).springs(motion::PANEL),
        )
    });
    holder(cx, thread).children(content)
}

/// [`card`] as the top of the composer's box, which it opens by its own height. A line parts it
/// from the editor while there is one. Where it replaces something, it starts `least` tall.
pub fn docked(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, least: f32) -> El {
    let content = content(app, thread, room(cx));
    let open = content.is_some();
    let content = content.map(|content| {
        let line = (!waiting(app, thread)).then(|| separator(app));
        col()
            .key("docked")
            .w_full()
            .child(content.list)
            .children(line)
            .transition(Transition::opacity())
    });
    let holder = holder(cx, thread);
    let key = format!("requests-room-{}-{}", thread.environment, thread.thread);
    let own = cx.layout_size(&format!("{key}-content")).map_or(0.0, |[_, height]| height);
    let least = if own > 0.0 { least.min(own) } else { least };
    let room = motion::opening(app, cx, key, open, content);
    holder.child(if open { room.min_h(least) } else { room })
}

/// How tall the list gets before it scrolls. In a low window the buttons under a question matter
/// more than the messages above it, so there it may take almost all of the height.
fn room(cx: &Cx<App>) -> f32 {
    let height = cx.window_height();
    (height * 0.75).max((height - 88.0).min(480.0)).max(220.0)
}

fn holder(cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    // Rune would hand the focus of a field that goes away to its neighbour, such as Approve, and the
    // next Return would press it.
    cx.no_focus_rescue();
    let (opened, closed) = (thread.clone(), thread.clone());
    col()
        .key(format!("requests-{}-{}", thread.environment, thread.thread))
        .w_full()
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            state::follow(app, &opened);
            question::take_focus(app, tx, &opened);
        })
        .on_unmount(move |app: &mut App, tx: &mut Tx| state::unfollow(app, tx, &closed))
}

struct Content {
    list: El,
    failed: bool,
}

fn content(app: &App, thread: &ThreadRef, room: f32) -> Option<Content> {
    let store = app.get::<Store>();
    let mut sections = Vec::new();
    let mut failed = false;
    if let Some(detail) = store.detail(thread) {
        let state = app.get::<Requests>();
        let approvals = detail.pending_requests();
        for (index, pending) in approvals.iter().enumerate() {
            failed |= state.errors.contains_key(&(thread.clone(), pending.id.clone()));
            sections.extend(approval::view(app, thread, pending, index == 0));
        }
        if let Some(pending) = detail.pending_questions().first() {
            failed |= state.errors.contains_key(&(thread.clone(), pending.id.clone()));
            sections.push(question::view(app, thread, pending, room));
        }
        for item in state::waiting_items(detail) {
            failed |= state.errors.contains_key(&(thread.clone(), item.id.clone()));
            sections.extend(item_card(app, thread, &item));
        }
    }
    for child in state::asking_children(app, thread) {
        sections.extend(approval::child(app, &child));
    }
    (!sections.is_empty()).then(|| Content { list: list(app, thread, sections, room), failed })
}

fn list(app: &App, thread: &ThreadRef, sections: Vec<El>, room: f32) -> El {
    let mut body = col().w_full();
    for (index, section) in sections.into_iter().enumerate() {
        if index > 0 {
            body = body.child(separator(app));
        }
        body = body.child(section);
    }
    let keys = thread.clone();
    let list = col().key("sections").w_full().max_h(room).scroll(ScrollSpec::default());
    col()
        .key("card")
        .w_full()
        .key_layer(move |app: &mut App, event, tx: &mut Tx| question::keys(app, tx, &keys, event))
        .child(list.child(body))
}
