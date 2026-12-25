//! The sidebar's section of bots, from every connected machine, those that need the user first.

use rune::{Color, El, Side, Tx, col, el, row, text};
use t3_core::{App, Route, intent};
use t3_prefs::{Arg, t, tr};
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, disclosure_chevron, font, icon,
    menu, motion,
};

use crate::data::{BotRef, all, bot, bots, state};
use crate::model::{Bot, BotSession};
use crate::rows::session_title;
use crate::rules::{self, BotStatus, SessionStatus};
use crate::{copy, details, dialogs, events, pet_jobs, pets, reply};

const THREADS: usize = 8;
const PET: f32 = 24.0;

/// The bots above the sidebar's threads: a line each, or only their pets beside the heading while
/// it is closed. None when no connected server has bots turned on.
pub fn section(app: &App) -> Option<El> {
    let c = &app.colors;
    let bots = bots(app);
    if bots.machines.is_empty() {
        return None;
    }
    let order = rules::ordered(app);
    let answered = bots.machines.values().any(|machine| machine.bots.is_some());
    let open = !bots.closed;
    let title = t(app, "Bots", &[]);
    let shown = shown_on_screen(app);
    let heading = row()
        .key("bots-heading")
        .w_full()
        .h(28.0)
        .px(8.0)
        .items_center()
        .gap(6.0)
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
        .role("button")
        .label(title.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(crate::data::toggle_section)
        .child(text(title).font(font::SMALL_MEDIUM).color(c.text_muted).group_color(c.text))
        .child(el().grow(1.0))
        .children((!open).then(|| crate::strip::view(app, &order, shown.as_ref())))
        .child(new_bot(app))
        .child(row().h(16.0).w(12.0).center().child(disclosure_chevron(app, open, 12.0)));
    let content = if order.is_empty() {
        answered.then(|| make_first(app))
    } else {
        let rows = order.iter().enumerate().filter_map(|(index, at)| {
            let row = bot_row(app, at, bot(app, at)?, shown.as_ref() == Some(at) && open);
            Some(motion::list_item(row, index))
        });
        Some(col().w_full().children(rows))
    };
    let section = col()
        .key("sidebar-bots")
        .w_full()
        .pb(10.0)
        .on_hover_change(|app: &mut App, over, tx: &mut Tx| {
            let held = over.then(|| rules::ordered(app));
            state(app).held = held;
            tx.animated();
        })
        .child(heading)
        .children(content.map(|content| motion::expand("rows", open, content.pt(2.0))));
    Some(section)
}

/// The bot whose chat, or whose work, is on screen.
fn shown_on_screen(app: &App) -> Option<BotRef> {
    match &app.route {
        Route::Page("bots") => crate::data::shown(app),
        Route::Thread(thread) => crate::data::bot_of_thread(app, thread),
        _ => None,
    }
}

fn make_first(app: &App) -> El {
    let c = &app.colors;
    let label = t(app, "Make your first bot", &[]);
    pressable(app, label.clone(), false)
        .key("make-first-bot")
        .w_full()
        .h(30.0)
        .items_center()
        .hover_group()
        .on_press(|app: &mut App, tx: &mut Tx| dialogs::create::open(app, tx))
        .child(icon(Icon::PawPrint, 16.0).color(c.text_muted).group_color(c.text))
        .child(text(label).font(font::ROW).color(c.text_muted).group_color(c.text))
}

fn new_bot(app: &App) -> El {
    let trigger = Button::icon(Icon::Plus, t(app, "New bot", &[]))
        .key("new-bot")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .tooltip_side(Side::Bottom)
        .build(app);
    menu(app, "new-bot-menu", trigger, |menu| {
        menu.placement(Placement::BottomEnd)
            .item(
                MenuItem::new(t(app, "Create with chat", &[]))
                    .disabled(dialogs::create::machines(app).is_empty())
                    .on_select(dialogs::create::with_chat),
            )
            .item(
                MenuItem::new(t(app, "Create manually", &[]))
                    .on_select(|app, tx| dialogs::create::open(app, tx)),
            )
    })
}

/// Shared by every row that can be pressed here.
fn pressable(app: &App, label: String, open: bool) -> El {
    let c = &app.colors;
    let row = row()
        .gap(8.0)
        .px(8.0)
        .radius(8.0)
        .press_scale(0.985)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus);
    if open {
        row.a11y_selected(true).child(motion::selection(app, "sidebar", 8.0))
    } else {
        row.hover_fill(c.hover())
    }
}

fn bot_row(app: &App, at: &BotRef, bot: &Bot, open: bool) -> El {
    let c = &app.colors;
    let status = rules::status(app, at, bot);
    let needs_you = status == BotStatus::NeedsYou;
    let sessions = sessions_of(app, at, bot);
    let running = sessions.iter().filter(|it| it.status == SessionStatus::Working).count();
    let label = copy::status(app, at, &status).or_else(|| {
        let count = [("count", Arg::from(running as i64))];
        (running > 0).then(|| t(app, "{count} running", &count))
    });
    let machine = has_namesake(app, at, bot).then(|| copy::machine(app, at)).flatten();
    let unread = rules::unread_of(app, at, bot);
    let new = || t(app, "{count} new", &[("count", Arg::from(unread as i64))]);
    let spoken = [Some(bot.name.clone()), machine.clone(), label.clone(), (unread > 0).then(new)];
    let spoken = spoken.into_iter().flatten().collect::<Vec<_>>().join(", ");

    let last = bots(app).last_reply(at, bot);
    let waiting = sessions.iter().find(|it| it.status == SessionStatus::NeedsYou);
    let about = match (&status, waiting) {
        // What it said before says nothing about what it does now.
        (BotStatus::Working { .. }, _) => None,
        (_, Some(session)) => Some(session.title.clone()),
        _ => last.map(|last| reply::preview(&last.text, 120)).filter(|it| !it.is_empty()),
    };
    let small = |words: String| text(words).font(font::SMALL).color(c.text_faint);
    let corner = if needs_you {
        label.clone().map(|label| text(label).font(font::SMALL_MEDIUM).color(c.attention))
    } else {
        last.map(|last| small(tr(app).ago_short(last.at.0, t3_prefs::now_ms())))
    };
    let tint = match status {
        BotStatus::Working { .. } => c.link,
        _ if running > 0 => c.link,
        _ => c.text_muted,
    };
    let label = label.filter(|_| !needs_you);
    let has_both = label.is_some() && about.is_some();
    let has_second = label.is_some() || about.is_some() || unread > 0;
    let second = has_second.then(|| {
        row()
            .key("second")
            .w_full()
            .h(16.0)
            .items_center()
            .children(label.map(|label| {
                let label = small(label).color(tint).truncate();
                if has_both { label.shrink_by(0.0) } else { label.shrink() }
            }))
            .children(has_both.then(|| small(" · ".into())))
            .children(about.map(|about| small(about).truncate().shrink()))
            .child(el().grow(1.0).min_w(8.0))
            .children((unread > 0).then(|| unread_badge(app, unread)))
    });

    let hovered = bots(app).hovered.as_ref() == Some(at);
    let pet = pets::of_bot(app, at, &bot.pet, &rules::pet_state(app, at, bot, hovered), PET);
    let pet = if status == BotStatus::Offline { pet.opacity(0.5) } else { pet };
    // The pet is wider than the column of marks it stands in.
    let height = if has_second { 38.0 } else { 20.0 };
    let pet = row().size(16.0, height).shrink_by(0.0).center().child(pet.shrink_by(0.0));

    let shown = bots(app).expanded.contains(at);
    let toggle = (!sessions.is_empty()).then(|| threads_toggle(app, at, bot, shown));
    let calm = !open && !needs_you && unread == 0;
    let (style, ink) = if calm { (font::ROW, c.text_prose) } else { (font::ROW_MEDIUM, c.text) };
    let first = row()
        .key("first")
        .w_full()
        .h(20.0)
        .items_center()
        .gap(6.0)
        .child(text(bot.name.clone()).font(style).color(ink).truncate().shrink())
        .children(machine.map(|machine| small(machine).truncate().shrink()))
        .children(toggle)
        .children(drawing(app, at, bot))
        .child(el().grow(1.0))
        .children(corner.map(|corner| corner.nowrap().shrink_by(0.0)));
    let lines = col().key("lines").grow(1.0).w(0.0).gap(2.0).child(first).children(second);

    let (press, over) = (at.clone(), at.clone());
    let main = pressable(app, spoken, open)
        .key("open")
        .w_full()
        .py(if has_second { 6.0 } else { 5.0 })
        .items_start()
        .hover_group()
        .on_press(move |app: &mut App, tx: &mut Tx| go_to(app, tx, press.clone()))
        .on_hover_change(move |app: &mut App, on, tx: &mut Tx| {
            state(app).hovered = on.then(|| over.clone());
            if on && !rules::is_offline(app, &over) {
                pets::play(app, tx, &over, "greeting");
            }
            tx.instant();
        })
        .child(pet)
        .child(lines);
    let threads = (!sessions.is_empty())
        .then(|| motion::expand("threads", shown, thread_list(app, at, &sessions)));
    col().key(at.key()).w_full().py(1.0).child(main).children(threads)
}

/// Shows or hides the threads a bot has started or watches.
fn threads_toggle(app: &App, at: &BotRef, bot: &Bot, shown: bool) -> El {
    let c = &app.colors;
    let words = if shown { "Hide {name}'s threads" } else { "Show {name}'s threads" };
    let label = t(app, words, &[("name", Arg::from(&*bot.name))]);
    let at = at.clone();
    row()
        .key("threads-toggle")
        .size(18.0, 18.0)
        .shrink_by(0.0)
        .center()
        .items_center()
        .radius(5.0)
        .hover_fill(c.hover())
        .role("button")
        .label(label.clone())
        .help(label)
        .expanded(shown)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| crate::data::toggle_threads(app, tx, &at))
        .child(disclosure_chevron(app, shown, 12.0))
}

pub fn unread_badge(app: &App, count: usize) -> El {
    let c = &app.colors;
    let label = if count > 99 { "99+".to_owned() } else { count.to_string() };
    row()
        .key("unread")
        .h(16.0)
        .min_w(16.0)
        .px(4.0)
        .radius(8.0)
        .center()
        .items_center()
        .fill(c.accent)
        .transition(motion::pop())
        .child(text(label).font(font::MICRO).color(Color::WHITE))
}

/// Says that a bot's pet is being drawn.
fn drawing(app: &App, at: &BotRef, bot: &Bot) -> Option<El> {
    let jobs = pet_jobs::of_pet(app, &at.environment, &bot.pet);
    let job = jobs.into_iter().find(|job| job.is_active())?;
    let mark = icon(Icon::PawPrint, 12.0).color(app.colors.text_muted);
    Some(el().key("drawing").help(pet_jobs::summary(app, job)).child(mark))
}

pub fn has_namesake(app: &App, at: &BotRef, bot: &Bot) -> bool {
    all(app).any(|(other, it)| other.environment != at.environment && it.name == bot.name)
}

/// A session with what the lists say of it.
pub struct Shown<'a> {
    pub session: &'a BotSession,
    pub status: SessionStatus,
    pub title: String,
}

/// A bot's sessions, newest first.
pub fn sessions_of<'a>(app: &App, at: &BotRef, bot: &'a Bot) -> Vec<Shown<'a>> {
    let store = app.get::<Store>();
    let mut sessions: Vec<_> = bot
        .sessions
        .iter()
        .map(|session| {
            let live = store.thread(&rules::session_ref(at, session));
            Shown {
                session,
                status: rules::session_status(app, at, session),
                title: session_title(&session.title, live.map_or("", |it| &it.title)).to_owned(),
            }
        })
        .collect();
    sessions.sort_by_key(|it| std::cmp::Reverse(it.session.started_at.0));
    sessions
}

/// What a session does now, in a few words.
pub fn phrase(app: &App, at: &BotRef, shown: &Shown) -> String {
    let activity = rules::live_activity(app, at, shown.session);
    match activity.filter(|_| shown.status == SessionStatus::Working) {
        Some(activity) => copy::step(app, &at.environment, &rules::session_step(activity)),
        None => copy::session_status(app, shown.status),
    }
}

fn thread_list(app: &App, at: &BotRef, sessions: &[Shown]) -> El {
    let c = &app.colors;
    let rows = sessions.iter().take(THREADS).map(|shown| {
        let phrase = phrase(app, at, shown);
        let activity = rules::live_activity(app, at, shown.session).map(|it| &**it);
        let now = matches!(shown.status, SessionStatus::Working | SessionStatus::NeedsYou);
        let tint = if shown.status == SessionStatus::NeedsYou { c.attention } else { c.text_faint };
        let words = now.then(|| text(phrase.clone()).font(font::SMALL).color(tint).nowrap());
        pressable(app, format!("{}, {phrase}", shown.title), false)
            .key(format!("thread-{}", shown.session.thread_id))
            .w_full()
            .h(28.0)
            .items_center()
            .on_press(events::open_thread(rules::session_ref(at, shown.session)))
            .child(events::session_mark(app, shown.status, activity))
            .child(
                text(shown.title.clone())
                    .font(font::SMALL)
                    .color(c.text_prose)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .children(words)
    });
    let hidden = sessions.len().saturating_sub(THREADS);
    let more = (hidden > 0).then(|| {
        let at = at.clone();
        let words = t(app, "{count} more", &[("count", Arg::from(hidden as i64))]);
        pressable(app, words.clone(), false)
            .key("more")
            .w_full()
            .h(28.0)
            .items_center()
            .on_press(move |app: &mut App, tx: &mut Tx| {
                go_to(app, tx, at.clone());
                details::show_sessions(app, tx);
            })
            .child(text(words).font(font::SMALL).color(c.text_muted))
    });
    let rows = col().w_full().gap(1.0).children(rows).children(more);
    let line = el().w_full().pl(5.0).border_sides([0.0, 0.0, 0.0, 1.0], c.hairline);
    el().w_full().pl(15.5).pt(2.0).pb(4.0).child(line.child(rows))
}

/// Goes to the page from anywhere.
pub fn go_to(app: &mut App, tx: &mut Tx, at: BotRef) {
    crate::data::select(app, tx, at);
    if !matches!(app.route, Route::Page("bots")) {
        app.emit(tx, intent::Navigate(Route::Page("bots")));
    }
}
