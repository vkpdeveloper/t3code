//! Everything about the open bot beside its chat: what it does now, what waits for the user, its
//! sessions and routines, and what it did, made, knows, learned and may use.

mod activity;
mod files;
mod memory;
mod now;
mod routines;
mod secrets;
mod sessions;
mod skills;

use std::collections::HashSet;

use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, row, text};
use rune_kit::TimeFieldState;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, t, t_in, ui_state};
use t3_store::Id;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, disclosure_chevron, font, icon, motion, section_label,
};

use crate::data::{BotRef, bot, bots, state};
use crate::model::*;
use crate::pet_jobs;

const CLOSED: &str = "bots.detailsClosed";
const WIDTH: f32 = 328.0;

/// What is listed only once it is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Activity,
    Files,
    Memory,
    Skills,
    Secrets,
}

/// None while it loads.
type Loaded<T> = Option<Result<T, String>>;

#[derive(Default)]
pub struct Details {
    /// The user put it away, where there is room for it.
    closed: bool,
    /// Open over the chat, where there is not.
    floating: bool,
    of: Option<BotRef>,
    /// The run the lists were read during.
    run: Option<Id>,
    opened: HashSet<Part>,
    all_sessions: bool,
    activity_limit: u32,
    activity: Loaded<Vec<ActivityEntry>>,
    files: Loaded<Files>,
    notes: Loaded<Vec<MemoryNote>>,
    skills: Loaded<Vec<Skill>>,
    secrets: Loaded<Vec<Secret>>,
    note: TextEdit,
    editing: Option<(Id, TextEdit)>,
    secret_name: TextEdit,
    secret_value: TextEdit,
    replacing: Option<(String, TextEdit)>,
    /// The saved time and the field that changes it.
    brief: Option<(String, TimeFieldState)>,
    /// What is on its way to the server, by its row.
    saving: HashSet<String>,
}

fn details(app: &App) -> &Details {
    &bots(app).details
}

fn details_mut(app: &mut App) -> &mut Details {
    &mut state(app).details
}

pub fn restore(app: &mut App) {
    let closed = ui_state::get(app, CLOSED).unwrap_or(false);
    details_mut(app).closed = closed;
}

pub fn is_open(app: &App, inline: bool) -> bool {
    if inline { !details(app).closed } else { details(app).floating }
}

pub fn set_open(app: &mut App, tx: &mut Tx, open: bool) {
    ui_state::set(app, CLOSED, &!open);
    let details = details_mut(app);
    details.closed = !open;
    details.floating = open;
    tx.animated();
}

/// Opens the full list of sessions.
pub fn show_sessions(app: &mut App, tx: &mut Tx) {
    details_mut(app).all_sessions = true;
    set_open(app, tx, true);
    tx.scroll_into_view("part-sessions");
}

/// Starts over for the bot whose chat opened.
pub fn load(app: &mut App, tx: &mut Tx) {
    t3_workflows::follow(app, tx);
    let Some(at) = bots(app).chat.as_ref().map(|chat| chat.at.clone()) else { return };
    let run = active_run(app);
    let before = std::mem::take(details_mut(app));
    let same = before.of.as_ref() == Some(&at);
    *details_mut(app) = Details {
        closed: before.closed,
        floating: before.floating && same,
        opened: before.opened,
        of: Some(at),
        run,
        activity_limit: activity::PAGE,
        secret_value: TextEdit::new("").secure(),
        ..Details::default()
    };
    bots_changed(app);
    refresh(app);
}

/// Keeps the brief's field on the saved time, unless it was changed here.
pub fn bots_changed(app: &mut App) {
    let Some(at) = details(app).of.clone() else { return };
    let saved = bot(app, &at).and_then(|bot| bot.morning_brief.as_ref()).map(|it| it.time.clone());
    let brief = &mut details_mut(app).brief;
    if brief.as_ref().map(|(time, _)| time) != saved.as_ref() {
        *brief = saved.map(|time| (time.clone(), crate::clock::field(&time)));
    }
}

fn active_run(app: &App) -> Option<Id> {
    let chat = bots(app).chat.as_ref()?;
    app.get::<t3_store::Store>().thread(&chat.thread)?.active_run_id.clone()
}

/// A bot writes notes, files and skills while it runs, so the open lists are read again when a run
/// starts or ends.
pub fn run_changed(app: &mut App, thread: &ThreadRef) {
    let open = bots(app).chat.as_ref().is_some_and(|chat| chat.thread == *thread);
    let run = active_run(app);
    if open && details(app).run != run {
        details_mut(app).run = run;
        refresh(app);
    }
}

fn refresh(app: &App) {
    for part in &details(app).opened {
        read_part(app, *part);
    }
}

fn read_part(app: &App, part: Part) {
    let Some(at) = &details(app).of else { return };
    let bot = &at.bot;
    match part {
        Part::Activity => {
            let input = json!({ "botId": bot, "limit": details(app).activity_limit });
            read_list(app, "bots.activityList", input, "entries", |it| &mut it.activity);
        }
        Part::Files => {
            read_list(app, "bots.artifactsList", json!({ "botId": bot }), "", |it| &mut it.files);
        }
        Part::Memory => {
            read_list(app, "bots.memoryList", json!({ "botId": bot }), "notes", |it| &mut it.notes);
        }
        Part::Skills => {
            read_list(app, "bots.skillsList", json!({ "botId": bot }), "skills", |it| {
                &mut it.skills
            });
        }
        Part::Secrets => {
            read_list(app, "botSecrets.list", json!({ "botId": bot }), "secrets", |it| {
                &mut it.secrets
            });
        }
    }
}

/// Puts what is under `key` of the answer into `place`, unless another bot is open by then.
fn read_list<T: DeserializeOwned + 'static>(
    app: &App,
    method: &str,
    input: Value,
    key: &'static str,
    place: fn(&mut Details) -> &mut Loaded<T>,
) {
    let Some(at) = details(app).of.clone() else { return };
    let environment = at.environment.clone();
    app.call(&environment, method, input, move |app, tx, answer| {
        let details = details_mut(app);
        if details.of.as_ref() != Some(&at) {
            return;
        }
        let answer = answer.map_err(|error| error.to_string()).and_then(|mut value| {
            let list = if key.is_empty() { value } else { value[key].take() };
            serde_json::from_value(list).map_err(|error| error.to_string())
        });
        let place = place(details);
        // A list that is shown stays when reading it again fails.
        if answer.is_ok() || !matches!(place, Some(Ok(_))) {
            *place = Some(answer);
        }
        tx.animated();
    });
}

pub fn panel(app: &App, at: &BotRef, bot: &Bot, inline: bool) -> El {
    let c = &app.colors;
    let runs = bot.runs_today.filter(|runs| *runs > 0).map(|runs| {
        let count = ("count", Arg::from(i64::from(runs)));
        match bot.daily_run_cap {
            Some(cap) => {
                let args = [count, ("limit", Arg::from(i64::from(cap)))];
                t(app, "{count} of {limit} today", &args)
            }
            None => t(app, "{count} today", &[count]),
        }
    });
    let jobs = pet_jobs::of_pet(app, &at.environment, &bot.pet);
    let drawings = (!jobs.is_empty()).then(|| {
        let jobs = jobs.into_iter().map(|job| pet_jobs::item(app, &at.environment, job));
        section(app, "drawings", t(app, "Pet drawings", &[]), None)
            .child(col().w_full().px(8.0).children(jobs))
    });
    let files = t_in(app, "files a bot made", "Files", &[]);
    let part = |part, mark, title: String, detail, content: &dyn Fn() -> El| {
        disclosure(app, part, mark, title, detail, content)
    };
    let parts = col()
        .key("parts")
        .w_full()
        .child(part(Part::Activity, Icon::Clock, t(app, "Activity", &[]), runs, &|| {
            activity::view(app)
        }))
        .child(part(Part::Files, Icon::Folder, files, None, &|| files::view(app, at, bot)))
        .child(part(Part::Memory, Icon::Brain, t(app, "Memory", &[]), None, &|| memory::view(app)))
        .child(part(Part::Skills, Icon::Box, t(app, "Skills", &[]), None, &|| {
            skills::view(app, at, bot)
        }))
        .child(part(Part::Secrets, Icon::KeyRound, t(app, "Secrets", &[]), None, &|| {
            secrets::view(app)
        }));
    let body = col()
        .key("details-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .px(8.0)
                .pb(24.0)
                .gap(20.0)
                .child(now::portrait(app, at, bot))
                .children(now::view(app, at, bot))
                .children(now::needs_you(app, at, bot))
                .child(sessions::view(app, at, bot))
                .child(routines::view(app, at, bot))
                .children(drawings)
                .child(parts),
        );
    let panel = col()
        .key("bot-details-panel")
        .w(WIDTH)
        .h_full()
        .fill(c.canvas)
        .border_sides([0.0, 0.0, 0.0, 1.0], c.hairline)
        .transition(motion::panel())
        .role("region")
        .label(t(app, "Details", &[]))
        .child(body)
        .child(close(app));
    if inline {
        return panel;
    }
    panel.pin(None, Some(0.0), Some(0.0), Some(0.0)).fill(c.surface).shadow(
        0.0,
        32.0,
        c.canvas.alpha(0.8),
    )
}

/// Level with the buttons of the bar beside it.
fn close(app: &App) -> El {
    let close = Button::icon(Icon::X, t(app, "Close", &[]))
        .key("details-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(|app: &mut App, tx: &mut Tx| set_open(app, tx, false))
        .build(app);
    let line = row().h(crate::header::HEIGHT).items_center().child(close);
    line.pin(None, Some(0.0), Some(12.0), None)
}

/// A titled block of rows.
fn section(app: &App, key: &str, title: String, action: Option<El>) -> El {
    let head = row()
        .w_full()
        .h(28.0)
        .px(8.0)
        .items_center()
        .child(section_label(app, &title).grow(1.0))
        .children(action);
    col().key(format!("part-{key}")).w_full().transition(motion::rise()).child(head)
}

/// One row that opens a part in place.
fn disclosure(
    app: &App,
    part: Part,
    mark: Icon,
    title: String,
    detail: Option<String>,
    content: &dyn Fn() -> El,
) -> El {
    let c = &app.colors;
    let open = details(app).opened.contains(&part);
    let head = row()
        .key("head")
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .role("button")
        .label(title.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let opened = &mut details_mut(app).opened;
            if !opened.remove(&part) {
                opened.insert(part);
                read_part(app, part);
            }
            tx.animated();
        })
        .child(icon(mark, 14.0).color(c.text_muted))
        .child(text(title).font(font::ROW).color(c.text).grow(1.0))
        .children(detail.map(|it| text(it).font(font::SMALL).color(c.text_muted)))
        .child(disclosure_chevron(app, open, 14.0));
    let body = col().w_full().px(8.0).pt(4.0).pb(12.0);
    let body = if open { body.child(content()) } else { body };
    let key = format!("part-{part:?}");
    col().key(key).w_full().child(head).child(motion::expand("body", open, body))
}

fn small(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_muted).wrap()
}

/// Words that open something.
fn opens(
    app: &App,
    words: String,
    style: TextStyle,
    color: Color,
    open: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    row()
        .key("open")
        .min_w(0.0)
        .shrink()
        .hover_group()
        .role("link")
        .label(words.clone())
        .radius(3.0)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(open)
        .child(text(words).font(style).color(color).group_color(c.link_hover).truncate().shrink())
}

/// A list, or what stands in for it while it loads or after it failed.
fn listed<T>(app: &App, part: Part, list: &Loaded<T>, view: impl FnOnce(&T) -> El) -> El {
    match list {
        Some(Ok(list)) => view(list),
        None => small(app, t(app, "Loading", &[])).role("status"),
        Some(Err(why)) => {
            let retry = Button::new(t(app, "Try again", &[]))
                .key("retry")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .on_press(move |app: &mut App, _: &mut Tx| read_part(app, part));
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(small(app, why.clone()).color(app.colors.error).grow(1.0).shrink())
                .child(retry.build(app))
        }
    }
}

/// What can be done with the row called `row_key`, out of sight until it is pointed at.
fn row_actions(row_key: &str, actions: Vec<El>) -> El {
    let shown = row().gap(2.0).items_center().children(actions);
    motion::reveal_on_hover(shown, row_key.to_owned())
}

/// A small icon button at the end of a row.
fn row_button(key: &str, mark: Icon, label: String, kind: ButtonKind) -> Button {
    Button::icon(mark, label).key(key).kind(kind).size(ButtonSize::Xs)
}

fn set_saving(app: &mut App, tx: &mut Tx, key: &str, on: bool) {
    let saving = &mut details_mut(app).saving;
    if on {
        saving.insert(key.to_owned())
    } else {
        saving.remove(key)
    };
    tx.animated();
}
