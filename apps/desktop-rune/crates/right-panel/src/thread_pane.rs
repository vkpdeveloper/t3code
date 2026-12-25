//! Another thread's conversation inside a tab: a subagent, or a side chat.

use rune::{Cx, El, GrowthSpec, ScrollPos, ScrollSpec, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef, motion};
use t3_prefs::t;
use t3_store::{DetailState, ItemBody, Status, Store, ThreadDetail};
use t3_ui::{Button, ButtonSize, Icon, agent_icon, font, icon};

use crate::state::Surface;
use crate::{show, storage_key, subagents, titles, update};

pub fn pane(app: &App, cx: &mut Cx<App>, owner: &ThreadRef, child: &ThreadRef) -> El {
    let store = app.get::<Store>();
    let content = match (store.thread(child), store.detail(child)) {
        (None, detail)
            if store.shell(&child.environment).is_some_and(|shell| shell.is_loaded())
                && detail.is_none_or(|detail| !detail.is_loaded()) =>
        {
            t3_ui::Empty::new(t(app, "This thread is no longer available.", &[]))
                .compact()
                .build(app)
        }
        (_, Some(detail)) if detail.is_loaded() => conversation(app, cx, child, detail),
        (_, Some(ThreadDetail { state: DetailState::Failed(reason), .. })) => {
            let child = child.clone();
            let title = t(app, "Could not load this thread", &[]);
            t3_ui::error_state(app, title, reason, move |app, _| {
                t3_store::close_thread(app, &child);
                t3_store::open_thread(app, &child);
            })
        }
        _ => col().w_full().h_full().center().child(t3_ui::busy(app, t(app, "Loading…", &[]))),
    };
    let (opened, closed) = (child.clone(), child.clone());
    col()
        .key(format!("panel-thread-{}", storage_key(child)))
        .w_full()
        .h_full()
        .on_mount(move |app: &mut App, _: &mut Tx| t3_store::open_thread(app, &opened))
        .on_unmount(move |app: &mut App, _: &mut Tx| t3_store::close_thread(app, &closed))
        .child(header(app, cx, owner, child))
        .child(el().w_full().h(1.0).fill(app.colors.hairline))
        .child(el().w_full().grow(1.0).min_h(0.0).child(content))
        .child(t3_requests::card(app, cx, child))
}

fn header(app: &App, cx: &mut Cx<App>, owner: &ThreadRef, child: &ThreadRef) -> El {
    let c = &app.colors;
    let store = app.get::<Store>();
    let thread = store.thread(child);
    let side_chat = thread.is_some_and(|thread| thread.lineage.side_chat);
    let fallback = if side_chat { "Side chat" } else { "Subagent" };
    let title = thread.map(|thread| titles::thread_title(thread)).filter(|title| !title.is_empty());
    let title = title.unwrap_or_else(|| t(app, fallback, &[]));
    let status = thread.map(|thread| subagents::status_of(thread));
    let active = status.is_some_and(Status::is_active);
    let button = |mark, label: &str, key: &str| {
        Button::icon(mark, t(app, label, &[]))
            .key(format!("panel-thread-{key}"))
            .size(ButtonSize::Xs)
    };
    let back = (!side_chat).then(|| {
        let owner = owner.clone();
        button(Icon::ArrowLeft, "Back to subagents", "back")
            .on_press(move |app, tx| show(app, tx, &owner, Surface::Subagents))
            .build(app)
    });
    let mark = match thread {
        Some(thread) if !side_chat => {
            let instance = &thread.provider_instance_id;
            agent_icon(app, titles::driver(app, &child.environment, instance), 14.0)
        }
        _ => icon(Icon::MessagesSquare, 14.0).color(c.text_muted),
    };
    let facts = thread.zip(status).filter(|_| !side_chat).map(|(thread, status)| {
        let started = thread.working_since().or(thread.latest_run_started_at);
        let ran = subagents::elapsed(app, cx, status, started, thread.latest_run_completed_at);
        let facts: Vec<String> =
            std::iter::once(subagents::status_label(app, status)).chain(ran).collect();
        text(facts.join(" · ")).font(font::TINY.features("'tnum' 1")).color(c.text_muted)
    });
    let stop = active.then(|| {
        let (owner, child) = (owner.clone(), child.clone());
        let label = if side_chat { "Stop" } else { "Stop subagent" };
        button(Icon::Square, label, "stop")
            .on_press(move |app, tx| subagents::stop(app, tx, &owner, Some(&child), None))
            .build(app)
    });
    let main_view = {
        let child = child.clone();
        button(Icon::ArrowUpRight, "Open in main view", "main")
            .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(child.clone()))))
    };
    let close = {
        let (owner, id) = (owner.clone(), Surface::thread(child).id());
        button(Icon::X, "Close", "close").on_press(move |app, tx| {
            update(app, tx, &owner, |tabs| tabs.close(|other| other == id));
        })
    };
    row()
        .w_full()
        .h(36.0)
        .pl(8.0)
        .pr(6.0)
        .gap(6.0)
        .items_center()
        .children(back)
        .child(mark)
        .child(
            text(title.clone())
                .font(font::SMALL_MEDIUM)
                .color(c.text)
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .help_when_truncated(title),
        )
        .children(facts)
        .children(stop)
        .child(main_view.build(app))
        .child(close.build(app))
}

fn conversation(app: &App, cx: &mut Cx<App>, child: &ThreadRef, detail: &ThreadDetail) -> El {
    let rows: Vec<El> = detail
        .rows()
        .iter()
        .filter_map(|line| Some((&line.item, detail.item(&line.item)?)))
        .filter_map(|(id, item)| {
            let content = match &item.body {
                ItemBody::UserMessage(_) => t3_timeline_user::row(app, cx, child, id),
                ItemBody::AssistantMessage(message) => t3_markdown::markdown(
                    app,
                    cx,
                    &format!("panel-{id}"),
                    &message.text,
                    message.streaming,
                    Some(child),
                ),
                ItemBody::SecretRequest(_) | ItemBody::LinkRequest(_) => {
                    t3_requests::item_card(app, child, item)?
                }
                // Asked first: a few tool calls are cards rather than work.
                _ if t3_timeline_cards::owns(item) => {
                    if !t3_timeline_cards::is_shown(item) {
                        return None;
                    }
                    t3_timeline_cards::row(app, cx, child, id)
                }
                _ if t3_timeline_work::is_shown(item) => t3_timeline_work::row(app, cx, child, id),
                _ => return None,
            };
            Some(col().key(format!("panel-item-{id}")).w_full().py(6.0).child(content))
        })
        .collect();
    let older = {
        let child = child.clone();
        move |app: &mut App, scroll: ScrollPos, tx: &mut Tx| {
            let near = scroll.offset[1] < scroll.viewport[1];
            let detail = app.get::<Store>().detail(&child);
            if near && detail.is_some_and(|d| d.has_older() && !d.is_loading_older()) {
                t3_store::load_older(app, &child);
            } else {
                tx.live_only();
            }
        }
    };
    col()
        .key("panel-thread-scroll")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::stick_bottom())
        .on_scroll_offset_state(older)
        .child(
            col()
                .key("panel-thread-rows")
                .w_full()
                .px(16.0)
                .py(10.0)
                .growth(GrowthSpec { spring: motion::LAYOUT, ..GrowthSpec::default() })
                .virtualize(48.0)
                .children(rows),
        )
}
