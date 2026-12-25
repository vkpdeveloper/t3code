//! Messages as bubbles: the bot's on the left, the user's on the right.

use rune::{Cx, El, Transition, Tx, Vec2, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, t, tr};
use t3_store::{Attachment, Id, Item, ItemBody, SendingMessage, Store};
use t3_timeline_user::{Media, Source};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, copy_button, font, icon, motion};

use crate::data::Chat;
use crate::reply::{self, Quote, Reply};
use crate::rows::{self, Bubble};
use crate::{chat, composer, files, reactions, rules};

const RADIUS: f32 = 16.0;
/// The corners two bubbles of one side turn to each other.
const TIGHT: f32 = 6.0;
/// Only what was just said makes an entrance.
const FRESH: i64 = 4_000;

/// Springs in from the side it belongs to.
pub fn entrance(content: El, said_at: i64, mine: bool) -> El {
    if t3_prefs::now_ms() - said_at > FRESH {
        return content;
    }
    let (from, corner) = if mine { (24.0, 1.0) } else { (-24.0, 0.0) };
    let arrive = Transition::opacity()
        .combined(Transition::offset(from, 10.0))
        .combined(Transition::scale_anchor(0.9, Vec2::new(corner, 1.0)));
    content
        .transition(Transition::asymmetric(arrive, Transition::opacity()).springs(motion::OVERLAY))
}

pub fn message(app: &App, cx: &mut Cx<App>, chat: &Chat, bubble: &Bubble) -> El {
    let detail = app.get::<Store>().detail(&chat.thread);
    let Some(item) = detail.and_then(|detail| detail.item(&bubble.item)) else { return el() };
    let row = if bubble.mine {
        mine(app, chat, item, bubble)
    } else {
        theirs(app, cx, chat, item, bubble)
    };
    let id = item.id.clone();
    row.selection_group(true).on_selection_change(move |app: &mut App, change, tx: &mut Tx| {
        if change.dragging() {
            return;
        }
        let Some(chat) = &mut crate::data::state(app).chat else { return };
        if change.selection().is_some_and(|selection| !selection.text().trim().is_empty()) {
            chat.selected_message = Some(id.clone());
        } else if chat.selected_message.as_ref() == Some(&id) {
            chat.selected_message = None;
        }
        tx.instant();
    })
}

fn anchor(item: &Id) -> String {
    format!("bubble-{item}")
}

fn corners(bubble: &Bubble) -> [f32; 4] {
    let above = if bubble.joins_above { TIGHT } else { RADIUS };
    let below = if bubble.joins_below { TIGHT } else { RADIUS };
    match bubble.mine {
        true => [RADIUS, above, below, RADIUS],
        false => [above, RADIUS, RADIUS, below],
    }
}

fn theirs(app: &App, cx: &mut Cx<App>, chat: &Chat, item: &Item, bubble: &Bubble) -> El {
    let c = &app.colors;
    let Some(words) = rows::words(item) else { return el() };
    let said_at = rows::said_at(item);
    let key = anchor(&item.id);
    let tapback = reactions::tapback(app, chat, words.message, false, &key);
    let hangs = tapback.is_some();
    let mut body = col()
        .key(key.clone())
        .shrink()
        .min_w(0.0)
        .corners(corners(bubble))
        .fill(c.text.alpha(0.09))
        .px(14.0)
        .py(10.0)
        .gap(8.0);
    if !words.text.trim().is_empty() {
        let thread = Some(&chat.thread);
        let markdown = t3_markdown::markdown(app, cx, &key, words.text, words.streaming, thread);
        body = body.child(markdown);
    }
    body = body.children(attachments(app, &chat.thread, words.attachments)).children(tapback);

    let (react_to, over) = (words.message.clone(), key.clone());
    let react = Button::icon(Icon::SmilePlus, t(app, "Add reaction", &[])).key("react").on_press(
        move |app: &mut App, tx: &mut Tx| {
            reactions::open(app, tx, react_to.clone(), over.clone());
        },
    );
    let mut buttons = vec![react];
    if !words.text.trim().is_empty() {
        buttons.push(reply_button(app, chat, bubble, words.text));
    }
    let actions = actions(app, &key, said_at, buttons, words.text);
    let gap = if bubble.joins_below { 6.0 } else { 20.0 } + if hangs { 8.0 } else { 0.0 };
    let line = row()
        .key("line")
        .max_w_frac(0.85)
        .shrink()
        .min_w(0.0)
        .items_end()
        .gap(8.0)
        .child(body)
        .children((!words.streaming).then_some(actions));
    row().w_full().hover_group().pb(gap).child(entrance(line, said_at, false))
}

fn mine(app: &App, chat: &Chat, item: &Item, bubble: &Bubble) -> El {
    let ItemBody::UserMessage(message) = &item.body else { return el() };
    let said_at = rows::said_at(item);
    let (quote, said) = reply::split(&message.text, message.context.as_ref());
    let said = reply::plain(said);
    let key = anchor(&item.id);
    let tapback = reactions::tapback(app, chat, &message.message_id, true, &key);
    let gap =
        if bubble.joins_below { 4.0 } else { 12.0 } + if tapback.is_some() { 12.0 } else { 0.0 };
    let buttons = (!said.trim().is_empty()).then(|| reply_button(app, chat, bubble, &said));
    let actions = actions(app, &key, said_at, buttons.into_iter().collect(), &said);
    let pictures = attachments(app, &chat.thread, &message.attachments);
    // Another thread's agent wrote this one, so it says which.
    let sender = message.sender_thread_id.as_ref().filter(|_| !rules::is_typed(message));
    let sender = sender.and_then(|sender| {
        let at = ThreadRef { environment: chat.thread.environment.clone(), thread: sender.clone() };
        Some(app.get::<Store>().thread(&at)?.title.clone())
    });
    let side = Side { bubble, quote, said, pictures, sender };
    let body = side.build(app).key(key).children(tapback);
    let line = row()
        .key("line")
        .max_w_frac(0.85)
        .shrink()
        .min_w(0.0)
        .items_end()
        .gap(8.0)
        .child(actions)
        .child(body);
    let seen = bubble.seen.then(|| {
        text(t(app, "Seen", &[]))
            .key("seen")
            .font(font::SMALL)
            .color(app.colors.text_muted)
            .pt(4.0)
            .transition(motion::rise())
    });
    col()
        .w_full()
        .items_end()
        .hover_group()
        .pb(gap)
        .child(entrance(line, said_at, true))
        .children(seen)
}

/// A message on its way, drawn as it will stay.
pub fn sending(app: &App, chat: &Chat, sending: &SendingMessage, above: bool) -> El {
    let (quote, said) = reply::split(&sending.text, sending.context.as_ref());
    let bubble = Bubble { mine: true, joins_above: above, ..Bubble::default() };
    let side = Side {
        bubble: &bubble,
        quote,
        said: reply::plain(said),
        pictures: attachments(app, &chat.thread, &sending.attachments),
        sender: None,
    };
    let line =
        row().key("line").max_w_frac(0.85).shrink().min_w(0.0).child(side.build(app).key("body"));
    col().w_full().items_end().pb(12.0).child(entrance(line, sending.sent_at.0, true))
}

/// The user's side of the chat: what they answer, then their own words.
struct Side<'a> {
    bubble: &'a Bubble,
    quote: Option<Quote>,
    said: String,
    pictures: Vec<El>,
    sender: Option<String>,
}

impl Side<'_> {
    fn build(self, app: &App) -> El {
        let c = &app.colors;
        let words = (!self.said.trim().is_empty() || !self.pictures.is_empty()).then(|| {
            col()
                .key("words")
                .min_w(0.0)
                .corners(corners(self.bubble))
                .fill(c.accent_soft())
                .px(14.0)
                .py(10.0)
                .gap(8.0)
                .children(self.pictures)
                .children((!self.said.trim().is_empty()).then(|| {
                    text(self.said.trim().to_owned())
                        .key("text")
                        .font(chat::WORDS)
                        .color(c.text)
                        .selectable(true)
                        .wrap_anywhere()
                }))
        });
        col()
            .min_w(0.0)
            .shrink()
            .items_end()
            .gap(4.0)
            .children(self.sender.map(|sender| {
                text(sender).font(font::SMALL).color(c.text_muted).truncate().key("sender")
            }))
            .children(self.quote.map(|quote| quoted(app, quote)))
            .children(words)
    }
}

/// What a reply answers. Pressing it goes there.
fn quoted(app: &App, quote: Quote) -> El {
    let c = &app.colors;
    let label =
        t(app, "Go to the message this replies to: {label}", &[("label", Arg::from(&*quote.text))]);
    let item = quote.item;
    row()
        .key("quote")
        .shrink()
        .max_w(400.0)
        .min_w(0.0)
        .radius(RADIUS)
        .fill(c.text.alpha(0.07))
        .hover_fill(c.text.alpha(0.11))
        .px(12.0)
        .py(8.0)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| chat::reveal(app, tx, &item))
        .child(
            text(quote.text)
                .font(font::SMALL)
                .color(c.text_muted)
                .wrap()
                .max_lines(2)
                .min_w(0.0)
                .shrink(),
        )
}

fn reply_button(app: &App, chat: &Chat, bubble: &Bubble, words: &str) -> Button {
    let selected = chat.selected_message.as_ref() == Some(&bubble.item);
    let label = if selected { "Reply to the selected text" } else { "Reply" };
    let (bubble, words) = (bubble.clone(), words.to_owned());
    Button::icon(Icon::Reply, t(app, label, &[])).key("reply").on_press(
        move |app: &mut App, tx: &mut Tx| {
            let passage = tx.text_selection().filter(|_| selected).map(|selection| {
                let start = selection.texts().first().map_or(0, |part| part.range().start);
                (selection.text(), start)
            });
            let reply = Reply::new(&bubble, &words, passage);
            tx.clear_text_selection();
            composer::answer(app, tx, reply);
        },
    )
}

/// What can be done with a message, beside it while the pointer is on its line.
fn actions(app: &App, key: &str, said_at: i64, buttons: Vec<Button>, words: &str) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let words = words.trim().to_owned();
    let copies = (!words.is_empty()).then(|| {
        let label = t(app, "Copy message", &[]);
        let key = format!("copy-{key}");
        copy_button(app, &key, &label, ButtonSize::Xs, move |_| words.clone())
    });
    let small =
        |button: Button| button.kind(ButtonKind::GhostMuted).size(ButtonSize::Xs).build(app);
    row()
        .key("actions")
        .keeps_text_selection()
        .group_opacity(0.0, 1.0)
        .group_focus_within("line")
        .items_center()
        .gap(2.0)
        .padding(2.0)
        .radius(14.0)
        .fill(c.raised)
        .child(
            text(tr.time(said_at))
                .font(font::SMALL)
                .color(c.text_muted)
                .px(6.0)
                .help(tr.full_time(said_at)),
        )
        .children(buttons.into_iter().map(small))
        .children(copies)
}

fn attachments(app: &App, thread: &ThreadRef, files: &[Attachment]) -> Vec<El> {
    let is_picture = |file: &&Attachment| file.mime_type.starts_with("image/");
    let media = |file: &Attachment| {
        let source = Source::attachment(&thread.environment, file);
        Media::image(format!("bot-{}", file.id), source, file.name.clone())
    };
    let pictures: Vec<Media> = files.iter().filter(is_picture).map(media).collect();
    let mut out = Vec::new();
    if !pictures.is_empty() {
        let side = if pictures.len() == 1 { [240.0, 180.0] } else { [140.0, 105.0] };
        let thumbs = pictures.iter().enumerate().map(|(index, item)| {
            let (all, thread) = (pictures.clone(), thread.clone());
            t3_timeline_user::thumbnail(app, item, side, 10.0).on_press(
                move |app: &mut App, tx: &mut Tx| {
                    let thread = Some(thread.clone());
                    t3_timeline_user::open_media(app, tx, all.clone(), index, thread);
                },
            )
        });
        out.push(row().key("pictures").flex_wrap().gap(6.0).children(thumbs));
    }
    out.extend(files.iter().filter(|file| !is_picture(file)).map(|file| {
        file_chip(app, Source::attachment(&thread.environment, file), &file.name, file.size_bytes)
    }));
    out
}

/// A file with its size. Pressing it saves it.
fn file_chip(app: &App, source: Source, name: &str, bytes: u64) -> El {
    let c = &app.colors;
    let owned = name.to_owned();
    row()
        .key(format!("file-{name}"))
        .items_center()
        .gap(8.0)
        .h(32.0)
        .px(10.0)
        .min_w(0.0)
        .radius(8.0)
        .fill(c.text.alpha(0.06))
        .hover_fill(c.text.alpha(0.1))
        .role("button")
        .label(t(app, "Download {name}", &[("name", Arg::from(name))]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            files::save(app, tx, source.clone(), &owned);
        })
        .child(icon(Icon::FileText, 14.0).color(c.text_muted))
        .child(text(name).font(font::ROW).color(c.text).truncate().shrink())
        .child(text(tr(app).bytes(bytes)).font(font::SMALL).color(c.text_muted))
}
