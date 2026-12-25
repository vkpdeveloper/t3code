//! Writing to the bot.

use rune::{ClipboardContent, El, Key, KeyEvent, Transition, Tx, col, el, row, text};
use t3_attachments::Paste;
use t3_core::{App, RpcError};
use t3_prefs::{Arg, t, t_in};
use t3_store::{Id, NewMessage};
use t3_ui::{Button, ButtonSize, Icon, Toast, font, motion, toast};

use crate::data::{Chat, bot, bots, state};
use crate::reply::{self, Reply};
use crate::{chat, copy};

const FIELD: &str = "bot-composer";

fn open(app: &App) -> Option<&Chat> {
    bots(app).chat.as_ref()
}

pub fn focus(tx: &mut Tx) {
    tx.focus_when_shown(FIELD, false);
}

/// Types after what is there, for messages the user finishes.
pub fn write(app: &mut App, tx: &mut Tx, words: &str) {
    if let Some(chat) = &mut state(app).chat {
        let written = chat.draft.text.trim_end();
        let gap = if written.is_empty() { "" } else { " " };
        chat.draft = rune::TextEdit::new(format!("{written}{gap}{words}"));
        focus(tx);
        tx.animated();
    }
}

pub fn answer(app: &mut App, tx: &mut Tx, reply: Reply) {
    if let Some(chat) = &mut state(app).chat {
        chat.reply = Some(reply);
        focus(tx);
        tx.animated();
    }
}

fn send(app: &mut App, tx: &mut Tx) {
    let Some(chat) = open(app) else { return };
    let thread = chat.thread.clone();
    let words = chat.draft.text.trim().to_owned();
    if words.is_empty() && t3_attachments::count(app, &thread) == 0 {
        return;
    }
    let attachments = match t3_attachments::take(app, tx, &thread) {
        Ok(attachments) => attachments,
        Err(reason) => return toast(app, tx, Toast::info(reason).key("bot-attachments")),
    };
    let Some(chat) = &mut state(app).chat else { return };
    let reply = chat.reply.take();
    chat.draft = rune::TextEdit::default();
    let (text, context) = match &reply {
        Some(reply) => {
            let (text, context) = reply::quoting(&thread, reply, &words);
            (text, Some(context))
        }
        None => (words.clone(), None),
    };
    let files = attachments.clone();
    let message = NewMessage { attachments, context, ..NewMessage::text(text) };
    deliver(app, tx, message, move |app, tx, _| {
        // Whatever was written since then stays.
        if let Some(chat) = state(app).chat.as_mut().filter(|chat| chat.thread == thread)
            && chat.draft.text.is_empty()
        {
            chat.draft = rune::TextEdit::new(words);
            chat.reply = reply;
        }
        t3_attachments::put_back(app, tx, &thread, files);
    });
}

/// Sends words of the app's own: a starter or an offered answer.
pub fn say(app: &mut App, tx: &mut Tx, words: &str) {
    deliver(app, tx, NewMessage::text(words), |_, _, _| {});
}

/// Sends one of the answers the bot offered. They can be used once.
pub fn choose(app: &mut App, tx: &mut Tx, run: &Id, words: &str) {
    if let Some(chat) = &mut state(app).chat {
        chat.chosen = Some(run.clone());
        chat.revision += 1;
    }
    deliver(app, tx, NewMessage::text(words), |app, _, _| {
        if let Some(chat) = &mut state(app).chat {
            chat.chosen = None;
            chat.revision += 1;
        }
    });
}

pub fn deliver(
    app: &mut App,
    tx: &mut Tx,
    message: NewMessage,
    failed: impl FnOnce(&mut App, &mut Tx, &RpcError) + Send + 'static,
) {
    let Some(thread) = open(app).map(|chat| chat.thread.clone()) else { return };
    t3_store::send_message(app, tx, &thread, message, move |app: &mut App, tx: &mut Tx, sent| {
        if let Err(error) = sent {
            failed(app, tx, &error);
            copy::say_failed(app, tx, "Could not send the message", &error);
        }
    });
    tx.scroll_to_bottom(chat::LIST);
    tx.animated();
}

pub fn view(app: &App, cx: &mut rune::Cx<App>, chat: &Chat) -> El {
    let c = &app.colors;
    let name = bot(app, &chat.at).map_or("", |bot| &bot.name);
    let hint = t(app, "Message {name}", &[("name", Arg::from(name))]);
    let thread = chat.thread.clone();
    let editor = rune::text_input(&chat.draft, font::BODY)
        .key(FIELD)
        .label(hint.clone())
        .w_full()
        .color(c.text)
        .placeholder(hint, c.text_faint)
        .wrap_anywhere()
        .on_edit_opt(|app: &mut App| state(app).chat.as_mut().map(|chat| &mut chat.draft))
        .on_input_change(|_: &mut App, tx: &mut Tx| tx.animated())
        .on_submit(send)
        .on_key(leave)
        .on_input_paste(move |app: &mut App, content: &ClipboardContent, tx: &mut Tx| {
            let length = open(app).map_or(0, |chat| chat.draft.text.encode_utf16().count());
            t3_attachments::paste(
                app,
                tx,
                &thread,
                content,
                Paste { text_chars: length, as_text: false },
            )
        });
    let empty = chat.draft.text.trim().is_empty() && t3_attachments::count(app, &chat.thread) == 0;
    let send_button = Button::icon(Icon::ArrowUp, t(app, "Send", &[]))
        .key("send")
        .size(ButtonSize::Sm)
        .primary()
        .pill()
        .disabled(empty)
        .on_press(send)
        .build(app);
    let line = row()
        .w_full()
        .items_end()
        .gap(6.0)
        .padding(8.0)
        .child(t3_attachments::attach_button(app, &chat.thread))
        .child(el().grow(1.0).shrink().min_w(0.0).py(4.0).child(rune::auto_grow(editor, 1, 10)))
        .child(send_button);
    let field = col()
        .w_full()
        .radius(18.0)
        .fill(c.composer)
        .border(1.0, c.composer_border)
        .children(chat.reply.as_ref().map(|reply| answering(app, reply)))
        .child(el().w_full().px(8.0).child(t3_attachments::strip(app, cx, &chat.thread)))
        .child(line);
    t3_attachments::drop_target(app, &chat.thread, field)
}

fn leave(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    let replying = open(app).is_some_and(|chat| chat.reply.is_some());
    if key.key == Key::Escape && replying {
        stop_answering(app, tx);
    }
    key.key == Key::Escape && replying
}

fn stop_answering(app: &mut App, tx: &mut Tx) {
    if let Some(chat) = &mut state(app).chat {
        chat.reply = None;
        tx.animated();
    }
}

fn answering(app: &App, reply: &Reply) -> El {
    let c = &app.colors;
    let to = t_in(app, "banner title; the message being replied to follows", "Replying to", &[]);
    let said = reply::preview(&reply::plain(&reply.text), 200);
    let close = Button::icon(Icon::X, t(app, "Cancel reply", &[]))
        .key("cancel-reply")
        .size(ButtonSize::Xs)
        .kind(t3_ui::ButtonKind::GhostMuted)
        .on_press(stop_answering);
    row()
        .key("replying")
        .w_full()
        .items_center()
        .gap(8.0)
        .pl(14.0)
        .pr(8.0)
        .pt(8.0)
        .transition(
            Transition::opacity().combined(Transition::offset(0.0, 6.0)).springs(motion::PANEL),
        )
        .child(t3_ui::icon(Icon::Reply, 14.0).color(c.text_muted))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(to).font(font::SMALL_MEDIUM).color(c.text))
                .child(text(said).font(font::SMALL).color(c.text_muted).truncate()),
        )
        .child(close.build(app))
}
