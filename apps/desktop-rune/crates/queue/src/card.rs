//! The cards of a thread's queue.

use std::rc::Rc;

use rune::{Anim, Color, Cursor, Cx, El, ScrollSpec, Side, Tx, col, el, row, text};
use t3_core::{App, Route, ThreadRef, intent, motion};
use t3_prefs::{keys, t, t_in};
use t3_store::{Attachment, Id, Store};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, attachment_icon, disclosure_chevron, font, icon,
};

use crate::edit::{self, Edit};
use crate::queue::{self, Dragging, Queue, strip, strip_mut};
use crate::thumbs::{is_image, thumbnail};
use crate::workflow::{Queued, Sender, Workflow};
use crate::{chips, drag};

/// The controls of a row, which its first line of text stands beside.
const LINE: f32 = 24.0;

/// What every card of one thread shares.
struct Deck<'a> {
    app: &'a App,
    thread: &'a ThreadRef,
    flow: &'a Workflow,
    /// How many can change places.
    queued: usize,
    is_busy: bool,
    edit: Option<&'a Edit>,
    heights: Rc<[f32]>,
}

pub fn section(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, flow: &Workflow) -> El {
    let strip = strip(app, thread);
    let count = flow.items.len();
    let expanded = strip.is_some_and(|strip| strip.expanded);
    let shown = queue::visible(count, expanded);
    let queued = flow.runs().count();
    let height = |item: &Queued| cx.layout_size(&card_key(item)).map_or(0.0, |size| size[1]);
    let deck = Deck {
        app,
        thread,
        flow,
        queued,
        is_busy: strip.is_some_and(|strip| strip.busy.is_some()),
        edit: strip.and_then(|strip| strip.edit.as_ref()),
        heights: flow.items[..shown.min(queued)].iter().map(height).collect(),
    };
    let label = t!(
        app,
        "{count, plural, one {{count} queued message} other {{count} queued messages}}",
        count = count
    );
    let cards = flow.items[..shown].iter().enumerate().map(|(index, item)| deck.card(index, item));
    let fold = (count > queue::VISIBLE_ROWS).then(|| fold_button(app, thread, count, expanded));
    col()
        .key("queue")
        .w_full()
        .role("list")
        .label(label)
        .px(8.0)
        .py(6.0)
        .children(cards)
        .children(fold)
}

fn card_key(item: &Queued) -> String {
    format!("queued-{}", item.message)
}

fn fold_button(app: &App, thread: &ThreadRef, count: usize, expanded: bool) -> El {
    let label = if expanded {
        t(app, "Show fewer", &[])
    } else {
        t!(
            app,
            "{count, plural, one {Show all {count} queued} other {Show all {count} queued}}",
            count = count
        )
    };
    let chevron = icon(Icon::ChevronDown, 14.0)
        .color(app.colors.text_muted)
        .rotate(if expanded { std::f32::consts::PI } else { 0.0 })
        .rotate_motion(motion::CONTROL);
    let thread = thread.clone();
    let button = Button::new(label)
        .key("queue-fold")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .trail_el(chevron)
        .expanded(expanded)
        .on_press(move |app, tx| queue::set_expanded(app, tx, &thread, !expanded));
    // Its words start where the messages do.
    el().key("queue-fold-row")
        .self_start()
        .pl(25.0)
        .py(2.0)
        .animate_layout()
        .child(button.build(app))
}

impl Deck<'_> {
    fn card(&self, index: usize, item: &Queued) -> El {
        let editing = self.edit.filter(|edit| Some(&edit.run) == item.run.as_ref());
        let key = card_key(item);
        let c = &self.app.colors;
        let above = match &item.sender {
            Sender::App => Some(t(self.app, "Sent by T3 Code", &[])),
            Sender::Guest(name) => Some(name.clone()),
            _ => None,
        };
        let above = above.map(|name| text(name).font(font::SMALL).color(c.text_faint).truncate());
        let place = t!(
            self.app,
            "Queued message {position} of {total}, not sent",
            position = index + 1,
            total = self.flow.items.len(),
        );
        let is_held = self.is_held(index);
        let fill = match editing {
            Some(_) => c.accent_soft(),
            None if is_held => c.raised,
            None => Color::TRANSPARENT,
        };
        let glyph = match &item.sender {
            Sender::Agent { .. } => Icon::MessagesSquare,
            Sender::Automation => Icon::CalendarClock,
            _ => Icon::Clock3,
        };
        let time = t3_prefs::tr(self.app).time(item.at.0);
        let mark = row()
            .h(LINE)
            .center_y()
            .help(time.clone())
            .label(time)
            .child(icon(glyph, 16.0).color(c.text_faint));
        let message = self.message(index, item).child(
            col().w_full().min_h(LINE).py(2.0).gap(6.0).children(above).child(self.body(item)),
        );
        let card = row()
            .key(key.clone())
            .w_full()
            .px(8.0)
            .py(4.0)
            .gap(8.0)
            .items_start()
            .radius(8.0)
            .fill(fill)
            .hover_group()
            .role("listitem")
            .label(place)
            .child(mark)
            .child(message)
            .child(match editing {
                Some(edit) => self.editing(edit),
                None if is_held => self.actions(index, item, &key).opacity(0.0),
                None => self.actions(index, item, &key),
            })
            .transition(motion::rise())
            .animate_layout();
        let card = if editing.is_some() || is_held { card } else { card.hover_fill(c.hover()) };
        self.held(card, index)
    }

    fn is_held(&self, index: usize) -> bool {
        self.moving().is_some_and(|drag| drag.from == index)
    }

    /// The drag at work in this thread.
    fn moving(&self) -> Option<&Dragging> {
        let drag = self.app.get::<Queue>().drag.as_ref();
        drag.filter(|drag| drag.is_moving && drag.thread == *self.thread)
    }

    /// Moves the card with the pointer that holds it, or aside for the one held.
    fn held(&self, card: El, index: usize) -> El {
        match self.moving() {
            Some(held) if held.from == index => {
                card.offset(0.0, held.dy).offset_motion(Anim::INSTANT).raise()
            }
            Some(held) if index < held.heights.len() => {
                let shift = drag::shift(&held.heights, held.from, held.to, index);
                card.offset(0.0, shift).offset_motion(motion::LAYOUT)
            }
            _ => card.offset(0.0, 0.0).offset_motion(motion::LAYOUT),
        }
    }

    /// What a pointer takes hold of to move the message.
    fn message(&self, index: usize, item: &Queued) -> El {
        let message = col().key("message").grow(1.0).w(0.0);
        let can_move =
            item.run.is_some() && self.queued > 1 && !self.is_busy && self.edit.is_none();
        if !can_move {
            return message;
        }
        let (thread, heights) = (self.thread.clone(), self.heights.clone());
        message.cursor(Cursor::Grab).on_drag(move |app: &mut App, drag, tx| {
            queue::drag(app, drag, tx, &thread, index, &heights);
        })
    }

    fn body(&self, item: &Queued) -> El {
        match item.sender {
            Sender::Automation | Sender::Agent { .. } => self.folded(item),
            _ => self.contents(item, Some(3)),
        }
    }

    fn contents(&self, item: &Queued, lines: Option<usize>) -> El {
        let files =
            (!item.attachments.is_empty()).then(|| self.files(&item.attachments, &item.text));
        let words = (!item.preview.is_empty()).then(|| {
            let words =
                text(item.preview.clone()).font(font::BODY).color(self.app.colors.text_prose);
            let words = words.wrap().wrap_anywhere();
            match lines {
                Some(lines) => words.max_lines(lines).help_when_truncated(item.preview.clone()),
                None => words,
            }
        });
        col().w_full().gap(6.0).children(files).children(words)
    }

    /// Pictures, and the files the text does not already name.
    fn files(&self, attachments: &[Attachment], words: &str) -> El {
        let named = chips::plain(words);
        let shown = attachments.iter().filter(|file| is_image(file) || !named.contains(&file.name));
        let files = shown.map(|file| {
            let c = &self.app.colors;
            let body = if is_image(file) {
                thumbnail(self.app, file, 32.0, 6.0).role("img").label(file.name.clone())
            } else {
                row()
                    .h(32.0)
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(6.0)
                    .fill(c.hover())
                    .child(attachment_icon(&file.name, &file.mime_type, 14.0))
                    .child(
                        text(file.name.clone())
                            .font(font::SMALL)
                            .color(c.text_muted)
                            .truncate()
                            .max_w(200.0),
                    )
            };
            row()
                .key(format!("file-{}", file.id))
                .center_y()
                .gap(2.0)
                .child(body)
                .transition(motion::swap())
                .animate_layout()
        });
        row().flex_wrap().center_y().gap(6.0).children(files)
    }

    /// A message from an agent or a schedule: one line until it is opened.
    fn folded(&self, item: &Queued) -> El {
        let app = self.app;
        let c = &app.colors;
        let is_open =
            strip(app, self.thread).is_some_and(|strip| strip.unfolded.contains(&item.message));
        let (label, sender) = match &item.sender {
            Sender::Agent { thread, title } => {
                let known = thread.as_ref().and_then(|thread| app.get::<Store>().thread(thread));
                let title = known.map(|thread| thread.title.clone()).or_else(|| title.clone());
                let fallback =
                    || t_in(app, "fallback name of the agent that sent a message", "Agent", &[]);
                (title.unwrap_or_else(fallback), thread.clone())
            }
            _ => (t(app, "Automation", &[]), None),
        };
        let toggle = label.clone();
        let name = match sender {
            Some(sender) => row()
                .key("sender")
                .hover_group()
                .role("link")
                .label(t!(app, "Open thread {title}", title = &label))
                .focusable(true)
                .press_on_return()
                .radius(3.0)
                .focus_ring(1.5, 0.0, c.focus)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    app.emit(tx, intent::Navigate(Route::Thread(sender.clone())));
                })
                .child(
                    text(label)
                        .font(font::SMALL_MEDIUM)
                        .color(c.text_muted)
                        .group_color(c.text)
                        .truncate()
                        .max_w(220.0),
                ),
            None => text(label).font(font::SMALL_MEDIUM).color(c.text_muted),
        };
        let summary = item.preview.lines().next().unwrap_or_default().to_owned();
        let (thread, message) = (self.thread.clone(), item.message.clone());
        let header = row()
            .key("header")
            .hover_group()
            .h(20.0)
            .gap(6.0)
            .center_y()
            .role("button")
            .label(toggle)
            .expanded(is_open)
            .focusable(true)
            .press_on_return()
            .radius(4.0)
            .focus_ring(1.5, 2.0, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                let unfolded = &mut strip_mut(app, &thread).unfolded;
                if !unfolded.remove(&message) {
                    unfolded.insert(message.clone());
                }
                tx.animated();
                tx.motion(motion::LAYOUT);
            })
            .child(name)
            .child(
                text(summary).font(font::SMALL).color(c.text_faint).truncate().min_w(0.0).shrink(),
            )
            .child(disclosure_chevron(app, is_open, 14.0));
        let body = self.contents(item, None).pt(6.0).pb(2.0);
        let body = col().max_h(384.0).scroll(ScrollSpec::default()).child(body);
        col().w_full().child(header).child(t3_ui::motion::expand("body", is_open, body))
    }

    fn actions(&self, index: usize, item: &Queued, card: &str) -> El {
        let app = self.app;
        let c = &app.colors;
        let automation = (item.sender == Sender::Automation).then(|| {
            let open =
                t3_ui::text_button(app, "automation", t(app, "Open automation", &[]), |app, tx| {
                    app.emit(tx, intent::Navigate(Route::Settings("scheduled-tasks")));
                });
            t3_ui::motion::reveal_on_hover(row().px(4.0).child(open), card)
        });
        let line = row().h(LINE).gap(2.0).center_y().children(automation);
        let Some(run) = &item.run else {
            let saving = row()
                .key("saving")
                .center_y()
                .gap(4.0)
                .px(4.0)
                .child(icon(Icon::Clock3, 12.0).color(c.text_faint))
                .child(text(t(app, "Saving", &[])).font(font::SMALL).color(c.text_muted));
            return line.child(saving);
        };
        let moves = (self.queued > 1 && self.edit.is_none()).then(|| {
            let arrows = row()
                .gap(2.0)
                .child(self.move_button(index, index.checked_sub(1), Icon::ChevronUp, "Move up"))
                .child(self.move_button(
                    index,
                    Some(index + 1).filter(|to| *to < self.queued),
                    Icon::ChevronDown,
                    "Move down",
                ));
            t3_ui::motion::reveal_on_hover(arrows, card)
        });
        let edit = edit::can_edit(item).then(|| {
            let blocked = edit::is_blocked(app, self.thread);
            let shortcut = keys::label(app, "thread.editQueuedMessage");
            let hint = match shortcut.filter(|_| index + 1 == self.queued) {
                _ if blocked => t(app, "Answer the question to edit queued messages", &[]),
                Some(keys) => {
                    t(app, "Edit in the composer ({shortcut})", &[("shortcut", keys.into())])
                }
                None => t(app, "Edit in the composer", &[]),
            };
            let label = t(app, "Edit queued message", &[]);
            let button = self.icon_button("edit", Icon::Pencil, label, run, edit::start);
            let button = if blocked { button.disabled(true) } else { button };
            button.tooltip(hint).build(app)
        });
        let remove = self
            .icon_button(
                "remove",
                Icon::X,
                t(app, "Remove queued message", &[]),
                run,
                queue::remove,
            )
            .tooltip(t(app, "Remove from queue", &[]))
            .build(app);
        line.children(moves).child(self.send_button(index, item, run)).children(edit).child(remove)
    }

    fn icon_button(
        &self,
        key: &str,
        glyph: Icon,
        label: String,
        run: &Id,
        act: fn(&mut App, &mut Tx, &ThreadRef, &Id),
    ) -> Button {
        let (thread, run) = (self.thread.clone(), run.clone());
        Button::icon(glyph, label)
            .key(key)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .tooltip_side(Side::Top)
            .disabled(self.is_busy || self.edit.is_some_and(|edit| edit.is_saving))
            .on_press(move |app, tx| act(app, tx, &thread, &run))
    }

    fn move_button(&self, index: usize, to: Option<usize>, glyph: Icon, label: &'static str) -> El {
        let thread = self.thread.clone();
        let label = t(self.app, label, &[]);
        Button::icon(glyph, label.clone())
            .key(if glyph == Icon::ChevronUp { "up" } else { "down" })
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .tooltip(label)
            .tooltip_side(Side::Top)
            .disabled(self.is_busy || to.is_none())
            .on_press(move |app, tx| {
                if let Some(to) = to {
                    queue::move_to(app, tx, &thread, index, to);
                }
            })
            .build(self.app)
    }

    fn send_button(&self, index: usize, item: &Queued, run: &Id) -> El {
        let app = self.app;
        let flow = self.flow;
        let hint = if flow.can_start {
            "Start a turn with this message"
        } else if flow.skips_compaction {
            "Skip compaction and send this message"
        } else if item.is_command {
            "Move this command to the front of the queue"
        } else {
            "Send into the current turn"
        };
        let mut hint = t(app, hint, &[]);
        let shortcut = keys::label(app, "thread.steerQueuedMessage").filter(|_| index == 0);
        if let Some(shortcut) = &shortcut {
            hint = format!("{hint} ({shortcut})");
        }
        let (thread, run) = (self.thread.clone(), run.clone());
        let button = Button::new(t(app, "Send now", &[]));
        button
            .key("send")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .lead(Icon::ArrowUp)
            .tooltip(hint)
            .tooltip_side(Side::Top)
            .disabled(self.is_busy || self.edit.is_some() || !flow.can_send(item))
            .on_press(move |app, tx| queue::send_now(app, tx, &thread, &run))
            .build(app)
    }

    fn editing(&self, edit: &Edit) -> El {
        let app = self.app;
        let stop = self.thread.clone();
        let cancel = Button::new(t(app, "Cancel", &[]))
            .key("cancel")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .disabled(edit.is_saving)
            .on_press(move |app, tx| edit::cancel(app, tx, &stop))
            .build(app)
            .label(t(app, "Cancel editing queued message", &[]));
        let words = t(app, "Editing in the composer", &[]);
        let words = text(words).font(font::SMALL).color(app.colors.text);
        row().h(LINE).gap(8.0).center_y().child(words).child(cancel)
    }
}
