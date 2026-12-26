//! The rows: the person's own messages, and those that came from agents, guests and automations.

use rune::{El, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::markdown::Dialect;
use rune_kit::{Markdown, MarkdownStyle};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::{Item, ItemBody, SendingMessage, Store, ThreadDetail, UserMessage};
use t3_thread_find::Marks;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, copy_button, disclosure_chevron, font, icon, motion,
};

use crate::actions::{ask_edit, can_edit, fork_from_run, plain_text};
use crate::attachments::{cards, gallery, line, small_gallery, sound};
use crate::chips::{self, SCHEME, follow, prepare, quote_card};
use crate::folds::TALL;
use crate::note::{Files, Note};
use crate::text::{Delivery, Sender, delivery, is_steer, presentation, prompt_link, summary};
use crate::{Folds, media};

/// The same words as the agent's, a little closer together.
const TEXT: TextStyle = TextStyle::new(14.0, 400.0).lh(22.0);
const FOLDED: f32 = 176.0;

/// One of the person's messages.
pub fn row_of(app: &App, cx: &mut rune::Cx<App>, thread: &ThreadRef, id: &str) -> El {
    let Some(detail) = app.try_get::<Store>().and_then(|store| store.detail(thread)) else {
        return el();
    };
    let Some(item) = detail.item(id) else { return el() };
    let ItemBody::UserMessage(message) = &item.body else { return el() };
    if (detail.thread.is_provider_subagent() || message.linked_sender.is_some())
        && let Some(renderer) = app.try_get::<crate::MessageCard>()
        && let Some(card) = (renderer.0)(app, cx, thread, item)
    {
        return card;
    }
    let at = detail.index_of(id);
    let near = |index: Option<usize>| -> Option<(&Item, &UserMessage)> {
        let item = detail.item_at(index?)?;
        match &item.body {
            ItemBody::UserMessage(message) => Some((item, message)),
            _ => None,
        }
    };
    let shown = presentation(message);
    let own = |near: Option<(&Item, &UserMessage)>| {
        shown.sender == Sender::Person
            && near.is_some_and(|(_, it)| presentation(it).sender == Sender::Person)
    };
    let before = near(at.and_then(|at| at.checked_sub(1)));
    let after = near(at.map(|at| at + 1));
    let steer = is_steer(message);
    let continues = steer && before.is_some_and(|(_, before)| is_steer(before));
    let place = Place { joins: [own(before), own(after)], detail: Some((detail, item)) };
    let marker = delivery(steer, item.status, continues);
    let body = Body {
        app,
        thread,
        key: id,
        message,
        sent: item.started_at.unwrap_or(item.updated_at).0,
        sending: false,
    };
    body.draw(&place, marker)
}

/// A message that is on its way to the server.
pub fn sending_row(app: &App, thread: &ThreadRef, sending: &SendingMessage) -> El {
    let message = UserMessage {
        message_id: sending.id.clone(),
        text: sending.text.clone(),
        context: sending.context.clone(),
        attachments: sending.attachments.clone(),
        ..UserMessage::default()
    };
    let body = Body {
        app,
        thread,
        key: &sending.id,
        message: &message,
        sent: sending.sent_at.0,
        sending: true,
    };
    body.draw(&Place { joins: [false; 2], detail: None }, None)
}

struct Place<'a> {
    /// Whether the person also wrote the message above and the one below.
    joins: [bool; 2],
    detail: Option<(&'a ThreadDetail, &'a Item)>,
}

struct Body<'a> {
    app: &'a App,
    thread: &'a ThreadRef,
    key: &'a str,
    message: &'a UserMessage,
    sent: i64,
    sending: bool,
}

impl Body<'_> {
    fn draw(&self, place: &Place, marker: Option<Delivery>) -> El {
        let (app, message) = (self.app, self.message);
        let shown = presentation(message);
        let raw = shown.text.clone();
        let mut note = Note::new(
            app,
            self.thread,
            self.key,
            shown.text,
            message.context.as_ref(),
            &message.attachments,
        );
        note.sending = self.sending;
        let files = note.split();
        let mut rows = col().key(format!("message-{}", self.key)).w_full().gap(4.0).items_end();
        if message.fresh_context == Some(true) {
            rows = rows.child(divider(app, t!(app, "New session")));
        }
        rows = rows.hover_group();
        let caption = match shown.sender {
            Sender::App => Some(t!(app, "Sent by {appName}", appName = "T3 Code")),
            _ => shown.guest,
        };
        rows =
            rows.children(caption.map(|line| {
                text(line).key("sender").font(font::SMALL).color(app.colors.text_muted)
            }));
        rows = rows.children(marker.map(|marker| delivered(app, message, marker)));
        let mut parts = match shown.sender {
            Sender::Agent | Sender::Automation => {
                vec![self.collapsed(&note, &files, shown.sender)]
            }
            Sender::Guest => vec![self.guest(&note, &files)],
            Sender::Person | Sender::App => self.own(&note, &files, place.joins),
        };
        let last = parts.pop();
        rows = rows.children(parts);
        let actions = self.footer(place, raw);
        let last = match last {
            Some(last) if place.joins[1] => last,
            last => return rows.children(last).child(actions),
        };
        // Beside the message, so that two in a row stay close.
        let beside = row().key("beside").w_full().gap(8.0).justify_end().items_center();
        rows.child(beside.child(actions).child(last.shrink()))
    }

    fn own(&self, note: &Note, files: &Files, joins: [bool; 2]) -> Vec<El> {
        let has_text = !note.text.trim().is_empty();
        let has_files = !files.cards.is_empty() || !files.sounds.is_empty();
        let mut parts = Vec::new();
        if !files.gallery.is_empty() {
            let more = has_text || has_files || joins[1];
            parts.push(gallery(note, &files.gallery, [joins[0], more]));
        }
        parts.extend(files.sounds.iter().map(|file| sound(note, file)));
        if !files.cards.is_empty() {
            parts.push(cards(note, &files.cards, if has_text || joins[1] { 6.0 } else { 16.0 }));
        }
        if has_text {
            let above = joins[0] || !parts.is_empty();
            let corner = |joined: bool| if joined { 6.0 } else { 16.0 };
            let corners = [16.0, corner(above), corner(joins[1]), 16.0];
            parts.push(self.bubble(note, files, corners));
        }
        parts
    }

    fn bubble(&self, note: &Note, files: &Files, corners: [f32; 4]) -> El {
        let (app, c) = (self.app, &self.app.colors);
        let folds = app.get::<Folds>();
        let key = format!("text-{}", self.key);
        let long = folds.height(&key).map_or_else(|| looks_long(&note.text), |tall| tall >= TALL);
        let open = folds.is_open(&key) || self.marks().is_some();
        let measured = key.clone();
        let words = col().key("words").w_full().child(self.words(note, files)).on_layout_tx(
            move |app: &mut App, rect: [f32; 4], tx: &mut Tx| {
                if app.get_mut::<Folds>().measured(&measured, rect[3], long) {
                    tx.instant();
                } else {
                    tx.live_only();
                }
            },
        );
        let mut frame = col().key("frame").w_full().child(words);
        if long && !open {
            frame = frame.h(FOLDED).clip_y().mask_fade_y(0.0, 28.0 / FOLDED);
        }
        let mut bubble = col()
            .key("bubble")
            .max_w_frac(0.8)
            .px(16.0)
            .py(10.0)
            .corners(corners)
            .fill(c.message)
            .child(frame);
        if long {
            let label = if open { t!(app, "Show less") } else { t!(app, "Show full message") };
            let button = Button::new(label)
                .key(format!("fold-{}", self.key))
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .expanded(open)
                .on_press(move |app, tx| {
                    app.get_mut::<Folds>().toggle(&key);
                    tx.motion(motion::LAYOUT);
                });
            bubble = bubble
                .child(row().w_full().mt(6.0).justify_end().child(button.build(app).mr(-7.0)));
        }
        bubble
    }

    /// What find marks in this message while it is open on the thread.
    fn marks(&self) -> Option<Marks> {
        t3_thread_find::marks(self.app, self.thread, self.key)
    }

    /// The text itself, with its chips and quotes.
    fn words(&self, note: &Note, files: &Files) -> El {
        let c = &self.app.colors;
        let (markdown, chips, quotes) = prepare(note, &files.gallery);
        let (thread, opened) = (self.thread.clone(), self.thread.clone());
        let words = (!markdown.trim().is_empty()).then(|| {
            let markdown = markdown.trim();
            let dialect = Dialect::new().hard_breaks(true).html_as_text(true);
            let marks = self.marks().map(|marks| marks.markdown(markdown, dialect));
            Markdown::new(markdown)
                .key(format!("markdown-{}", self.key))
                .dialect(dialect)
                .highlights(marks.unwrap_or_default())
                .selectable(true)
                .on_link_tx(move |app: &mut App, url: &str, tx: &mut Tx| {
                    if !url.starts_with(SCHEME) {
                        follow(app, tx, &opened, url);
                    }
                })
                .on_inline_text(move |ctx, _| decorate(&chips, &thread, ctx))
                .render(&style(self.app))
        });
        col()
            .gap(8.0)
            .color(c.text)
            .children(words)
            .children(quotes.iter().enumerate().map(|(at, quote)| quote_card(note, at, quote)))
    }

    /// Files and text together, for messages the person did not write.
    fn contents(&self, note: &Note, files: &Files) -> El {
        col()
            .key("contents")
            .gap(8.0)
            .children((!files.gallery.is_empty()).then(|| small_gallery(note, &files.gallery)))
            .children(files.sounds.iter().map(|file| sound(note, file)))
            .children(files.cards.iter().map(|file| line(note, file)))
            .children((!note.text.trim().is_empty()).then(|| self.words(note, files)))
    }

    fn guest(&self, note: &Note, files: &Files) -> El {
        col()
            .key("bubble")
            .max_w_frac(0.8)
            .px(16.0)
            .py(10.0)
            .radius(16.0)
            .fill(self.app.colors.message)
            .child(self.contents(note, files))
    }

    /// One line that opens to the whole message.
    fn collapsed(&self, note: &Note, files: &Files, sender: Sender) -> El {
        let (app, c) = (self.app, &self.app.colors);
        let key = format!("agent-{}", self.key);
        let open = app.get::<Folds>().is_open(&key) || self.marks().is_some();
        let source = self.sender_thread();
        let (glyph, name) = if sender == Sender::Automation {
            (Icon::CalendarClock, t!(app, "Automation"))
        } else {
            let title = source.as_ref().map(|(_, title)| title.clone());
            (Icon::MessagesSquare, title.unwrap_or_else(|| t!(app, "Agent")))
        };
        let label = text(name).font(font::ROW_MEDIUM).color(c.text).truncate();
        let label = match source {
            Some((from, _)) if sender == Sender::Agent => label
                .key(format!("sender-{}", self.key))
                .role("link")
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    app.emit(tx, Navigate(Route::Thread(from.clone())));
                }),
            _ => label,
        };
        let line = text(summary(&plain_text(&note.text, self.message)))
            .font(font::ROW)
            .color(c.text_muted)
            .truncate()
            .shrink()
            .grow(1.0);
        let folded = key.clone();
        let head = row()
            .key(format!("{key}-head"))
            .role("button")
            .expanded(open)
            .w_full()
            .h(36.0)
            .px(12.0)
            .gap(8.0)
            .items_center()
            .cursor(rune::Cursor::Pointer)
            .focusable(true)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                app.get_mut::<Folds>().toggle(&folded);
                tx.motion(motion::LAYOUT);
            })
            .child(icon(glyph, 14.0).color(c.text_muted))
            .child(label)
            .child(line)
            .focus_ring(1.5, -1.5, c.focus)
            .child(disclosure_chevron(app, open, 12.0));
        // Kept once opened, so that it can also close in motion.
        let drawn = open || app.get::<Folds>().was_opened(&key);
        let below = drawn.then(|| {
            let words = col()
                .key("open")
                .w_full()
                .max_h(384.0)
                .px(12.0)
                .pb(12.0)
                .scroll(ScrollSpec::default())
                .child(self.contents(note, files));
            let automation = (sender == Sender::Automation).then(|| {
                let button = Button::new(t!(app, "Open automation"))
                    .key("open-automation")
                    .kind(ButtonKind::GhostMuted)
                    .size(ButtonSize::Xs)
                    .on_press(|app, tx| {
                        app.emit(tx, Navigate(Route::Settings("scheduled-tasks")));
                    });
                row().px(4.0).pb(8.0).child(button.build(app))
            });
            col().w_full().child(words).children(automation)
        });
        let below = below.unwrap_or_else(el);
        col()
            .key("bubble")
            .w_frac(0.8)
            .radius(16.0)
            .clip_rounded(16.0)
            .fill(c.message)
            .child(head)
            .child(motion::expand(format!("{key}-below"), open, below))
    }

    fn sender_thread(&self) -> Option<(ThreadRef, String)> {
        if let Some(linked) = &self.message.linked_sender {
            let here = &self.thread.environment;
            let environment = linked.environment_id.clone().unwrap_or_else(|| here.clone());
            let from = ThreadRef { environment, thread: linked.thread_id.clone() };
            return Some((from, linked.title.clone()?));
        }
        let from = ThreadRef {
            environment: self.thread.environment.clone(),
            thread: self.message.sender_thread_id.clone()?,
        };
        let title = self.app.get::<Store>().thread(&from)?.title.clone();
        Some((from, title))
    }

    fn footer(&self, place: &Place, raw: String) -> El {
        let (app, c) = (self.app, &self.app.colors);
        let write = tr(app);
        let time = text(write.day_time(self.sent, now_ms()))
            .font(font::SMALL.features("'tnum' 1"))
            .color(c.text_faint)
            .help(write.full_time(self.sent));
        let mut line = row().key("actions").gap(2.0).items_center().child(time.mr(6.0));
        let button = |glyph, label: String, key: &str| {
            Button::icon(glyph, label)
                .key(format!("{key}-{}", self.key))
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
        };
        let shown = presentation(self.message).sender;
        if let Some((detail, item)) = place.detail {
            if shown == Sender::Person && can_edit(app, self.thread, item) {
                let (thread, id) = (self.thread.clone(), item.id.clone());
                let words = raw.clone();
                line = line.child(
                    button(Icon::Pencil, t!(app, "Edit from here"), "edit")
                        .on_press(move |app, tx| ask_edit(app, tx, &thread, &id, &words))
                        .build(app),
                );
            }
            let run = item.run_id.as_ref().filter(|_| item.thread_id == detail.thread.id);
            let run = run.and_then(|run| detail.run(run));
            if let Some(run) = run.filter(|run| !run.status.is_active()) {
                let (thread, run) = (self.thread.clone(), run.id.clone());
                line = line.child(
                    button(Icon::GitFork, t!(app, "Fork from here"), "fork")
                        .on_press(move |app, tx| fork_from_run(app, tx, &thread, &run))
                        .build(app),
                );
            }
        }
        let words = plain_text(&raw, self.message);
        if !words.trim().is_empty() {
            let copied = words.clone();
            line = line.child(copy_button(
                app,
                &format!("copy-{}", self.key),
                &t!(app, "Copy message"),
                ButtonSize::Xs,
                move |_| copied.clone(),
            ));
        }
        if shown == Sender::Person
            && let Some(link) = prompt_link(&words)
        {
            let key = format!("link-{}", self.key);
            let copied = t3_ui::is_copied(app, &key);
            let (glyph, label) = if copied {
                (Icon::Check, t!(app, "Copied"))
            } else {
                (Icon::Link, t!(app, "Copy prompt link"))
            };
            line = line.child(
                button(glyph, label, "link")
                    .on_press(move |app, tx| t3_ui::copy_marked(app, tx, &key, link.clone()))
                    .build(app),
            );
        }
        motion::reveal_on_hover(line.h(24.0).mr(-5.0), format!("message-{}", self.key))
    }
}

/// Before it has been laid out once: whether the text will surely be folded.
fn looks_long(text: &str) -> bool {
    let lines: usize = text.lines().map(|line| 1 + line.chars().count() / 90).sum();
    lines > 20
}

fn decorate(
    chips: &[chips::Chip],
    thread: &ThreadRef,
    ctx: &rune_kit::InlineTextCtx,
) -> rune_kit::InlineDecorations {
    let mut out = rune_kit::InlineDecorations::new();
    for (start, end, url) in ctx.links() {
        let number = url.strip_prefix(SCHEME).and_then(|number| number.parse::<usize>().ok());
        if let Some(chip) = number.and_then(|number| chips.get(number)) {
            let (slot, drawn) = chip.draw(thread, ctx.font(), ctx.color());
            out = out.with_box_replacing(*start..*end, slot, drawn);
        }
    }
    out
}

fn style(app: &App) -> MarkdownStyle {
    let c = &app.colors;
    MarkdownStyle::from_kit(&app.kit)
        .body_font(TEXT)
        .list(22.0, 6.0)
        .text(c.text)
        .strong_color(c.text_strong)
        .link(c.link)
        .link_hover(c.link_hover)
        .code_block(c.hover(), rune::Color::TRANSPARENT)
        .inline_code_text(c.inline_code)
        .selection(c.selection)
        .code_block_radius(8.0)
        .paragraph_margin(0.0, 8.0)
}

fn divider(app: &App, label: String) -> El {
    let line = || el().h(1.0).grow(1.0).fill(app.colors.hairline);
    row()
        .key("new-session")
        .w_full()
        .py(8.0)
        .gap(12.0)
        .items_center()
        .child(line())
        .child(text(label).font(font::SMALL).color(app.colors.text_muted))
        .child(line())
}

fn delivered(app: &App, message: &UserMessage, marker: Delivery) -> El {
    let c = &app.colors;
    let note = |line: String, color| text(line).font(font::SMALL).color(color);
    let line = row().key("delivery").gap(4.0).items_center();
    let steer = |line: El, label| {
        line.child(icon(Icon::Redo2, 12.0).color(c.text_muted)).child(note(label, c.text_muted))
    };
    match marker {
        Delivery::Failed => line.child(note(t!(app, "Not sent"), c.error)),
        Delivery::Unread => steer(line, t!(app, "Steer · waiting to be read")).help(t!(
            app,
            "Waiting for the agent to read this. It reads steers between steps, after a running command finishes."
        )),
        Delivery::Cancelled => steer(line, t!(app, "Steer"))
            .child(note(t!(app, "Cancelled"), c.error))
            .help(t!(
                app,
                "Stopped before the agent confirmed reading this. It may not have been delivered."
            )),
        Delivery::Delivered => {
            let promoted = &*message.input_intent == "promoted_queued_to_steer";
            steer(line, t!(app, "Steer")).help(if promoted {
                t!(app, "Originally queued, then promoted to steer the active turn")
            } else {
                t!(app, "Steered the active turn")
            })
        }
    }
}

/// Changes with anything outside the item that a row draws, for the key of a memoised row.
pub fn revision(app: &App) -> u64 {
    media::revision(app) + app.try_get::<Folds>().map_or(0, Folds::revision)
}
