//! Draws one row. Messages, work and cards come from the crates that own them; the folds, the
//! working line and the dividers between turns are drawn here.

use std::sync::Arc;

use rune::{Cx, El, TextStyle, Transition, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, ChatPane, Route, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::{Id, Item, ItemBody, Status, Store, Timestamp};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, motion};

use crate::derive::{FoldLabel, Key, MoreAgents, Row, RowKind};
use crate::footer::{self, footer};
use crate::place;
use crate::state::{Laid, Lead, Timeline, row_key};

/// A line of prose, and one that stands for work.
const LINE: f32 = 23.0;
const WORK: f32 = 28.0;
const TEXT: TextStyle = TextStyle::new(13.5, 400.0).lh(22.0);

fn item<'a>(app: &'a App, thread: &ThreadRef, id: &str) -> Option<&'a Arc<Item>> {
    app.get::<Store>().detail(thread)?.item(id)
}

/// A row of the list, whole with its gap below.
pub fn list_row(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, laid: &Laid, index: usize) -> El {
    let Some(it) = laid.row(index) else {
        let lead = laid.lead.as_ref().map(|lead| draw_lead(app, thread, lead));
        return col().key("lead").w_full().pb(16.0).no_scroll_anchor().children(lead);
    };
    let below = gap(app, thread, it, laid.row(index + 1));
    let pane = ChatPane::of(app, thread);
    let timeline = pane.get::<Timeline>(app);
    let is_streaming = matches!(&it.kind, RowKind::Assistant { item: id, .. }
        if item(app, thread, id).is_some_and(|item| item.is_streaming()));
    let mark = (timeline.marked.as_ref() == Some(&it.key)).then(|| {
        el().key("mark")
            .pin(Some(-10.0), Some(-6.0), Some(-10.0), Some(below - 6.0))
            .radius(8.0)
            .fill(app.colors.accent.alpha(0.12))
            .transition(Transition::opacity())
    });
    let whole = col()
        .key(row_key(pane, &it.key))
        .w_full()
        .pb(below)
        .hover_group()
        .streaming(is_streaming)
        .children(mark)
        .child(draw(app, cx, thread, it));
    if timeline.arrived.contains(&it.key) { whole.transition(motion::rise()) } else { whole }
}

/// Work and news read as one list: their lines touch, and everything else keeps its distance.
fn is_line(app: &App, thread: &ThreadRef, row: &Row) -> bool {
    match &row.kind {
        RowKind::Work { .. }
        | RowKind::Group { .. }
        | RowKind::Thinking { .. }
        | RowKind::Compaction { .. }
        | RowKind::Subagents { .. }
        | RowKind::AttemptFold { .. } => true,
        RowKind::Card { item: id } => item(app, thread, id).is_some_and(|item| {
            !matches!(
                item.body,
                ItemBody::ProposedPlan(_)
                    | ItemBody::FeedbackRequest(_)
                    | ItemBody::HandoffRequest(_)
                    | ItemBody::DynamicTool(_)
            )
        }),
        _ => false,
    }
}

/// The space below a row, given the one that follows.
fn gap(app: &App, thread: &ThreadRef, row: &Row, next: Option<&Row>) -> f32 {
    let asks = |row: &Row| matches!(row.kind, RowKind::User { .. } | RowKind::Sending { .. });
    match &row.kind {
        RowKind::User { grouped: true, .. } => 0.0,
        // The message keeps a line of its own below for its actions.
        RowKind::User { .. } | RowKind::Sending { .. } => 4.0,
        RowKind::Assistant { footer: true, .. } => 16.0,
        _ if next.is_some_and(asks) => 24.0,
        RowKind::Working { .. } | RowKind::TurnFold { .. } => 8.0,
        _ if is_line(app, thread, row) => match next {
            Some(next) if !is_line(app, thread, next) => 12.0,
            _ => 0.0,
        },
        RowKind::Card { .. } => 12.0,
        RowKind::Assistant { item: id, .. }
            if item(app, thread, id).is_none_or(|item| item.status != Status::Interrupted) =>
        {
            12.0
        }
        _ => 16.0,
    }
}

/// About how tall a row is, for the scroll bar and jumps to rows never drawn.
pub fn estimate(app: &App, thread: &ThreadRef, row: &Row, next: Option<&Row>) -> f32 {
    let lines = |text: &str, width: usize| {
        let wrapped = text.lines().map(|line| 1 + line.len() / width);
        wrapped.sum::<usize>().max(1) as f32
    };
    let length = |id: &Id, width| {
        item(app, thread, id).and_then(|item| item.text()).map_or(1.0, |text| lines(text, width))
    };
    let content = match &row.kind {
        RowKind::User { item, .. } => (length(item, 78) * LINE).min(260.0) + 46.0,
        RowKind::Sending { .. } => 68.0,
        RowKind::Assistant { item, footer } => {
            length(item, 100) * (LINE + 4.0) + if *footer { 32.0 } else { 0.0 }
        }
        RowKind::Footer { .. } => 24.0,
        RowKind::Subagents { items, .. } => items.len() as f32 * WORK,
        RowKind::Card { item } => t3_timeline_cards::estimate(app, thread, item),
        RowKind::Setup { embedded: false } => 6.0 * WORK,
        _ => WORK,
    };
    content + gap(app, thread, row, next)
}

fn draw(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, row: &Row) -> El {
    match &row.kind {
        RowKind::User { item, .. } => t3_timeline_user::row(app, cx, thread, item),
        RowKind::Sending { id } => {
            let message = app.get::<Store>().sending(thread).find(|message| message.id == *id);
            message.map_or_else(el, |it| t3_timeline_user::sending_row(app, thread, it))
        }
        RowKind::Assistant { item: id, footer } => match item(app, thread, id) {
            Some(item) => assistant(app, cx, thread, row, item, *footer),
            None => el(),
        },
        RowKind::Footer { item: id } => {
            let item = item(app, thread, id);
            item.map_or_else(el, |item| footer(app, thread, row, item, footer::Shown::Always))
        }
        RowKind::Work { item: id } => match item(app, thread, id) {
            Some(item) if t3_timeline_work::is_work(item) && !t3_timeline_cards::owns(item) => {
                t3_timeline_work::row(app, cx, thread, id)
            }
            Some(item) => t3_timeline_cards::item_row(app, cx, thread, item),
            None => el(),
        },
        RowKind::Group { items, active } => {
            t3_timeline_work::group(app, cx, thread, items, *active)
        }
        RowKind::Card { item: id } => {
            let card = t3_timeline_cards::row(app, cx, thread, id);
            let is_wide =
                item(app, thread, id).is_some_and(|it| t3_timeline_cards::may_be_wide(it));
            if is_wide { crate::view::widened(app, cx, thread, card) } else { card }
        }
        RowKind::Thinking { waiting_on } => thinking(app, *waiting_on),
        RowKind::TurnFold { toggle, label, elapsed, agents, open } => turn_fold(
            app,
            ChatPane::of(app, thread),
            row,
            toggle,
            (*label, *elapsed),
            *agents,
            *open,
        ),
        RowKind::AttemptFold { toggle, open } => {
            attempt_fold(app, ChatPane::of(app, thread), row, toggle, *open)
        }
        RowKind::Working { since, waiting, compacting, agents, preparing, carries_setup } => {
            let chip = t3_timeline_cards::setup(app, thread).filter(|_| *carries_setup);
            let chip = chip.map(|setup| t3_timeline_cards::setup_chip(app, thread, setup));
            let label = working_label(app, *since, *waiting, *compacting, *preparing);
            working(app, ChatPane::of(app, thread), row, label, agents.as_ref(), chip)
        }
        RowKind::Setup { embedded } => match t3_timeline_cards::setup(app, thread) {
            Some(setup) => t3_timeline_cards::setup_card(app, thread, setup, *embedded),
            None => el(),
        },
        RowKind::Compaction { item: id, active, .. } => match item(app, thread, id) {
            Some(item) if matches!(item.body, ItemBody::Compaction(_)) => {
                t3_timeline_cards::item_row(app, cx, thread, item)
            }
            _ => compacting(app, *active),
        },
        RowKind::Subagents { items, more } => {
            let agents = items.iter().map(|id| t3_timeline_cards::row(app, cx, thread, id));
            let agents: Vec<El> = agents.collect();
            let more =
                more.as_ref().map(|more| show_more(app, ChatPane::of(app, thread), row, more));
            col().w_full().children(agents).children(more)
        }
    }
}

fn assistant(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    row: &Row,
    item: &Item,
    has_footer: bool,
) -> El {
    let ItemBody::AssistantMessage(message) = &item.body else { return el() };
    let content = if message.text.trim().is_empty() && !message.streaming {
        text(t(app, "(empty response)", &[])).font(font::BODY).color(app.colors.text_faint)
    } else {
        let streaming = item.is_streaming();
        let marks = t3_thread_find::marks(app, thread, &item.id);
        let (words, marks) = (&message.text, marks.as_ref());
        t3_markdown::searched(app, cx, &item.id, words, streaming, Some(thread), marks)
    };
    let below = if has_footer {
        Some(footer(app, thread, row, item, footer::Shown::OnHover))
    } else if item.status == Status::Interrupted {
        Some(footer::ended(app, item.status))
    } else {
        None
    };
    col().w_full().child(content).children(below.map(|below| el().pt(6.0).child(below)))
}

fn now_since(since: Timestamp) -> i64 {
    (now_ms() - since.0).max(0)
}

/// When the working line next reads differently.
pub fn next_tick(since: Timestamp) -> i64 {
    let elapsed = now_since(since);
    let step = if elapsed < 60_000 { 1_000 } else { 60_000 };
    since.0 + (elapsed / step + 1) * step
}

/// The line that closes a turn's work, over a hairline.
fn divider(app: &App, content: El) -> El {
    content
        .w_full()
        .min_h(WORK)
        .gap(6.0)
        .center_y()
        .pb(6.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], app.colors.hairline)
}

fn agents_text(app: &App, count: usize) -> El {
    let words = "{count, plural, one {{count} active agent} other {{count} active agents}}";
    let words = format!("· {}", t(app, words, &[("count", count.into())]));
    text(words).font(TEXT).color(app.colors.text_faint)
}

fn fold_line(
    app: &App,
    pane: ChatPane,
    row_of: &Row,
    toggle: &Key,
    open: bool,
    label: String,
) -> El {
    let (toggle, key) = (toggle.clone(), row_of.key.clone());
    row()
        .key(format!("fold:{toggle}"))
        .role("button")
        .label(label.clone())
        .child(
            text(label)
                .font(TEXT.features("'tnum' 1"))
                .color(app.colors.text_muted)
                .group_color(app.colors.text),
        )
        .on_press(move |app: &mut App, tx: &mut Tx| place::toggle(app, tx, pane, &toggle, &key))
        .expanded(open)
}

fn turn_fold(
    app: &App,
    pane: ChatPane,
    row: &Row,
    toggle: &Key,
    (label, elapsed): (FoldLabel, Option<i64>),
    agents: usize,
    open: bool,
) -> El {
    let label = match elapsed {
        Some(elapsed) => {
            let words = match label {
                FoldLabel::Worked => "Worked for {duration}",
                FoldLabel::Stopped => "You stopped after {duration}",
                FoldLabel::Continued => "Continued for {duration}",
                FoldLabel::Waiting => "Waiting for you",
            };
            t(app, words, &[("duration", tr(app).duration(elapsed).into())])
        }
        None => {
            let words = match label {
                FoldLabel::Worked => "Worked",
                FoldLabel::Stopped => "You stopped this response",
                FoldLabel::Continued => "Continued",
                FoldLabel::Waiting => "Waiting for you",
            };
            t(app, words, &[])
        }
    };
    let time = tr(app).day_time(row.at.0, now_ms());
    let line = fold_line(app, pane, row, toggle, open, label)
        .children((!open && agents > 0).then(|| agents_text(app, agents)))
        .child(t3_ui::disclosure_chevron(app, open, 12.0))
        .child(el().grow(1.0))
        .child(motion::reveal_on_hover(
            text(time).font(font::SMALL).color(app.colors.text_faint),
            row_key(pane, &row.key),
        ));
    divider(app, line)
}

fn attempt_fold(app: &App, pane: ChatPane, row: &Row, toggle: &Key, open: bool) -> El {
    fold_line(app, pane, row, toggle, open, t(app, "Superseded attempt", &[]))
        .min_h(WORK)
        .gap(6.0)
        .center_y()
        .child(
            text(format!("· {}", t(app, "Cut off by a steer", &[])))
                .font(TEXT)
                .color(app.colors.text_faint),
        )
        .child(t3_ui::disclosure_chevron(app, open, 12.0))
}

fn working_label(
    app: &App,
    since: Option<Timestamp>,
    waiting: bool,
    compacting: bool,
    preparing: bool,
) -> String {
    match since {
        _ if waiting => t(app, "Waiting for you", &[]),
        _ if preparing => t(app, "Setting up worktree…", &[]),
        Some(since) => {
            let words = if compacting { "Compacting for {timer}" } else { "Working for {timer}" };
            t(app, words, &[("timer", tr(app).working(now_since(since)).into())])
        }
        None if compacting => t(app, "Compacting…", &[]),
        None => t(app, "Working...", &[]),
    }
}

/// `end` closes the line.
fn working(
    app: &App,
    pane: ChatPane,
    row_of: &Row,
    label: String,
    agents: Option<&MoreAgents>,
    end: Option<El>,
) -> El {
    let end = end.into_iter().flat_map(|end| [el().grow(1.0), end]);
    let Some(agents) = agents else {
        let label = text(label).font(TEXT.features("'tnum' 1")).color(app.colors.text_muted);
        return divider(app, row().child(label).children(end));
    };
    let line = fold_line(app, pane, row_of, &agents.toggle, agents.open, label)
        .children((!agents.open && agents.count > 0).then(|| agents_text(app, agents.count)))
        .child(t3_ui::disclosure_chevron(app, agents.open, 12.0))
        .children(end);
    divider(app, line)
}

fn thinking(app: &App, waiting_on: usize) -> El {
    let label = match waiting_on {
        0 => t(app, "Thinking", &[]),
        count => {
            let words =
                "{count, plural, =1 {Waiting on a subagent} other {Waiting on {count} subagents}}";
            t(app, words, &[("count", count.into())])
        }
    };
    let mark = if waiting_on == 0 { Icon::Brain } else { Icon::Bot };
    row()
        .min_h(WORK)
        .gap(8.0)
        .center_y()
        .child(icon(mark, 16.0).color(app.colors.text_faint))
        .child(text(label).font(TEXT).color(app.colors.text_muted))
}

fn compacting(app: &App, active: bool) -> El {
    let label = if active { "Compacting context" } else { "Context compacted" };
    let rule = || el().grow(1.0).h(1.0).fill(app.colors.hairline);
    row()
        .w_full()
        .min_h(WORK)
        .gap(12.0)
        .center_y()
        .child(rule())
        .child(text(t(app, label, &[])).font(font::SMALL).color(app.colors.text_muted))
        .child(rule())
}

fn show_more(app: &App, pane: ChatPane, row_of: &Row, more: &MoreAgents) -> El {
    let (toggle, key) = (more.toggle.clone(), row_of.key.clone());
    let (label, chevron) = if more.open {
        (t(app, "Show less", &[]), Icon::ChevronUp)
    } else {
        (t(app, "Show {count} more", &[("count", more.count.into())]), Icon::ChevronDown)
    };
    let button = Button::new(label)
        .key(format!("more:{toggle}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .trail(chevron)
        .on_press(move |app, tx| place::toggle(app, tx, pane, &toggle, &key))
        .build(app);
    // The button's own padding sits in the margin, so its words line up with the names above.
    row().pl(17.0).child(button)
}

fn draw_lead(app: &App, thread: &ThreadRef, lead: &Lead) -> El {
    match lead {
        Lead::Older => older(app, thread),
        Lead::Parent { thread, side_chat } => parent(app, thread, *side_chat),
    }
}

fn older(app: &App, thread: &ThreadRef) -> El {
    let detail = app.get::<Store>().detail(thread);
    let loading = detail.is_some_and(|detail| detail.is_loading_older());
    let error = detail.and_then(|detail| detail.older_error());
    let label = if loading { "Loading earlier turns…" } else { "Load earlier turns" };
    let thread = thread.clone();
    let button = Button::new(t(app, label, &[]))
        .key("load-older")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .disabled(loading)
        .on_press(move |app, _| t3_store::load_older(app, &thread))
        .build(app);
    let error = error.map(|error| {
        text(error.to_owned())
            .font(font::SMALL)
            .color(app.colors.error)
            .wrap()
            .align(rune::Align::Center)
    });
    col().w_full().items_center().gap(4.0).child(button).children(error)
}

fn parent(app: &App, thread: &ThreadRef, side_chat: bool) -> El {
    let title = app.get::<Store>().thread(thread).map(|parent| parent.title.clone());
    let (words, mark) =
        if side_chat { ("Context from", Icon::MessagesSquare) } else { ("Subagent of", Icon::Bot) };
    let c = &app.colors;
    let thread = thread.clone();
    let rule = || el().grow(1.0).min_w(12.0).h(1.0).fill(c.hairline);
    let link = row()
        .key("parent-thread")
        .hover_group()
        .role("button")
        .label(t(app, "Open parent thread", &[]))
        .shrink()
        .gap(6.0)
        .center_y()
        .child(icon(mark, 13.0).color(c.text_faint))
        .child(text(t(app, words, &[])).font(font::SMALL).color(c.text_faint))
        .child(
            text(title.unwrap_or_default())
                .font(font::SMALL_MEDIUM)
                .color(c.text_muted)
                .group_color(c.text)
                .truncate()
                .shrink(),
        )
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(thread.clone())));
        });
    row().w_full().gap(10.0).center_y().child(rule()).child(link).child(rule())
}
