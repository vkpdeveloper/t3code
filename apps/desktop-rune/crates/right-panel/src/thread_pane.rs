//! A conversation beside its parent, or over it in a small window.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, ChatPane, Route, ThreadRef};
use t3_prefs::{client, t};
use t3_store::{DetailState, Store, Thread};
use t3_ui::{Button, ButtonSize, Confirm, Icon, Toast, confirm, font, toast};

use crate::state::Surface;
use crate::{Shown, show, storage_key, titles, update};

pub fn pane(app: &App, cx: &mut Cx<App>, owner: &ThreadRef, child: &ThreadRef) -> El {
    let store = app.get::<Store>();
    let detail = store.detail(child);
    let thread = store
        .thread(child)
        .map(|it| &**it)
        .or_else(|| detail.filter(|d| d.is_loaded()).map(|d| &d.thread));
    let popped = t3_popout::is_open(app, child);
    let content = if popped {
        t3_popout::placeholder(app, child)
    } else if ChatPane::Side.thread(app) != Some(child) {
        el()
    } else if detail.is_some_and(|d| d.is_loaded()) {
        let chat = col()
            .w_full()
            .h_full()
            .child(t3_timeline::embedded(app, cx, child))
            .child(t3_composer::embedded(app, cx, child));
        t3_composer::drop_target(app, child, chat)
    } else if detail.is_some_and(|d| matches!(d.state, DetailState::Failed(_))) {
        t3_timeline::embedded(app, cx, child)
    } else if thread.is_none()
        && store.shell(&child.environment).is_some_and(|s| s.is_loaded())
        && !detail.is_some_and(|d| matches!(d.state, DetailState::Loading))
    {
        t3_ui::Empty::new(t(app, "This thread is no longer available.", &[])).compact().build(app)
    } else {
        col().w_full().h_full().center().child(t3_ui::busy(app, t(app, "Loading…", &[])))
    };
    let mut body =
        col().key(format!("panel-thread-{}-{popped}", storage_key(child))).w_full().h_full();
    if !popped {
        let (opened, closed) = (child.clone(), child.clone());
        body = body
            .on_mount(move |app: &mut App, tx: &mut Tx| {
                t3_timeline::open_side(app, tx, &opened);
                tx.instant();
            })
            .on_unmount(move |app: &mut App, _: &mut Tx| {
                t3_timeline::close_side(app, &closed);
            });
    }
    body.child(
        col()
            .key(ChatPane::SIDE_KEY)
            .focusable(true)
            .w_full()
            .h_full()
            .child(header(app, owner, child, thread))
            .child(el().w_full().h(1.0).fill(app.colors.hairline))
            .child(col().w_full().grow(1.0).min_h(0.0).child(content)),
    )
}

fn close(app: &mut App, tx: &mut Tx, owner: &ThreadRef, child: &ThreadRef) {
    let id = Surface::thread(child).id();
    update(app, tx, owner, |tabs| tabs.close(|other| other == id));
}

fn header(app: &App, owner: &ThreadRef, child: &ThreadRef, thread: Option<&Thread>) -> El {
    let side_chat = thread.is_some_and(|thread| thread.lineage.side_chat);
    let fallback = if side_chat { "Side chat" } else { "Subagent" };
    let title = thread
        .map(titles::thread_title)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| t(app, fallback, &[]));
    let button = |mark, label: &str, key: &str| {
        Button::icon(mark, t(app, label, &[]))
            .key(format!("panel-thread-{key}"))
            .size(ButtonSize::Xs)
    };
    let mut line = row().w_full().h(36.0).pl(8.0).pr(6.0).gap(4.0).items_center();
    if side_chat {
        let can_add = thread.is_some_and(|it| it.latest_user_message_at.is_some());
        let help = if can_add {
            "Adds this side chat to the main thread's next message."
        } else {
            "Available after the first message."
        };
        let (parent, chat) = (owner.clone(), child.clone());
        let add = Button::new(t(app, "Add to chat", &[]))
            .key("side-chat-add")
            .ghost()
            .size(ButtonSize::Xs)
            .disabled(!can_add)
            .tooltip(t(app, help, &[]))
            .on_press(move |app, tx| t3_composer::add_thread(app, tx, &parent, &chat));
        let (parent, chat, name) = (owner.clone(), child.clone(), title.clone());
        let delete = button(Icon::Trash2, "Delete side chat", "delete")
            .disabled(!app.environments.contains_key(&child.environment))
            .busy(app.get::<Shown>().deleting.contains(child))
            .on_press(move |app, tx| delete_chat(app, tx, &parent, &chat, &name));
        line = line
            .child(
                text(title.clone())
                    .font(font::SMALL_MEDIUM)
                    .color(app.colors.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .help_when_truncated(title),
            )
            .child(add.build(app))
            .child(delete.build(app));
    } else {
        let parent = owner.clone();
        let back = button(Icon::ArrowLeft, "Back to subagents", "back")
            .on_press(move |app, tx| show(app, tx, &parent, Surface::Subagents));
        let target = child.clone();
        let main = button(Icon::ArrowUpRight, "Open in main view", "main")
            .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(target.clone()))));
        line = line
            .child(back.build(app))
            .child(t3_timeline_cards::agent_header(app, owner, child, &title))
            .child(main.build(app));
    }
    let (owner, child) = (owner.clone(), child.clone());
    let label = if side_chat { "Close side chat" } else { "Close" };
    line.child(
        button(Icon::X, label, "close")
            .on_press(move |app, tx| close(app, tx, &owner, &child))
            .build(app),
    )
}

fn delete_chat(app: &mut App, tx: &mut Tx, owner: &ThreadRef, child: &ThreadRef, name: &str) {
    let (owner, child) = (owner.clone(), child.clone());
    let delete = move |app: &mut App, tx: &mut Tx| {
        if !app.get_mut::<Shown>().deleting.insert(child.clone()) {
            return;
        }
        let (owner, chat) = (owner.clone(), child.clone());
        t3_store::delete_thread(
            app,
            tx,
            &child,
            move |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
                app.get_mut::<Shown>().deleting.remove(&chat);
                match result {
                    Ok(()) => {
                        t3_composer::discard_unsent(app, tx, &chat);
                        close(app, tx, &owner, &chat);
                    }
                    Err(error) => {
                        let title = t(app, "Could not delete the side chat", &[]);
                        toast(app, tx, Toast::error(title).description(error.to_string()));
                    }
                }
            },
        );
        tx.animated();
    };
    if !client::settings(app).confirm_thread_delete {
        return delete(app, tx);
    }
    let title = t(app, r#"Delete side chat "{title}"?"#, &[("title", name.into())]);
    let body = t(app, "This permanently clears its conversation history.", &[]);
    let action = t(app, "Delete", &[]);
    confirm(app, tx, Confirm::new(title).body(body).action(action).danger().on_confirm(delete));
}
