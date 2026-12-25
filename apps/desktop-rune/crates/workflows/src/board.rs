//! The task board: a column for each of the tracker's states and a card for each task.

use std::collections::HashMap;
use std::sync::Arc;

use rune::{
    Color, El, PayloadDragOutcome, PayloadHover, PayloadHoverPhase, PointerPress, ScrollSpec, Tx,
    col, el, row, text,
};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{t, t_in, tr};
use t3_store::Id;
use t3_ui::{
    Icon, MenuItem, context_menu, font, icon, label_badge, motion, open_link, open_menu_at,
    pull_request_mark, rgb, status_dot,
};

use crate::task;
use crate::tasks::{self, Chosen, Tasks, change, state_of};
use crate::tracker::{Category, Priority, State, Task, columns};

const MENU: &str = "task-menu";
const WIDTH: f32 = 288.0;

/// What a dragged card carries.
struct TaskDrag(Arc<Task>);

type Threads = HashMap<Id, (ThreadRef, String)>;

fn hex(color: &str) -> Option<Color> {
    let digits = color.strip_prefix('#')?;
    let digits = match digits.len() {
        3 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
        _ => digits.get(..6)?.to_owned(),
    };
    u32::from_str_radix(&digits, 16).ok().map(rgb)
}

/// A state in the tracker's own colour, else by what kind of state it is.
pub fn dot(app: &App, state: &State) -> El {
    if let Some(color) = state.color.as_deref().and_then(hex) {
        return status_dot(color, 8.0);
    }
    let (mark, color) = match (state.category, state.close_reason.as_deref()) {
        (Category::Open, _) => (Icon::CircleDot, app.colors.success),
        (Category::Closed, Some("completed") | None) => {
            (Icon::CircleCheck, pull_request_mark(app, "merged").1)
        }
        (Category::Closed, Some(_)) => (Icon::CircleSlash, app.colors.text_muted),
    };
    icon(mark, 14.0).color(color)
}

pub fn board(app: &App, list: &Tasks, chosen: &Chosen, tasks: Vec<Arc<Task>>) -> El {
    let Some(board) = &list.board else { return el() };
    let columns = columns(board.states(), &tasks);
    let threads = tasks::threads(app, chosen);
    let mut sorted: HashMap<&str, Vec<Arc<Task>>> = HashMap::new();
    for task in &tasks {
        sorted.entry(&state_of(list, task).name).or_default().push(task.clone());
    }
    let columns = columns.iter().map(|state| {
        let tasks = sorted.remove(&*state.name).unwrap_or_default();
        column(app, list, state, tasks, board.is_capped(state.category), &threads)
    });
    let area = row()
        .key("task-board")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .pt(4.0)
        .gap(8.0)
        .scroll_x()
        .children(columns);
    // Cards open it themselves, so a press beside them opens nothing.
    let _ = context_menu(app, MENU, el(), |menu| {
        let Some((task, by_right_click)) = list.menu.clone() else { return menu };
        let found = threads.get(&*task.key).map(|(thread, _)| thread.clone());
        let opens = by_right_click.then(|| {
            let task = task.clone();
            MenuItem::new(t(app, "Open task", &[]))
                .on_select(move |app, tx| task::open(app, tx, &task))
        });
        let thread = found.map(|thread| {
            MenuItem::new(t(app, "Open linked thread", &[]))
                .icon(Icon::MessageSquare)
                .on_select(move |app, tx| app.emit(tx, Navigate(Route::Thread(thread.clone()))))
        });
        let moves = move_items(app, list, &task);
        let moves = (!moves.is_empty())
            .then(|| MenuItem::new(t(app, "Move to", &[])).submenu(|menu| menu.items(moves)));
        let url = task.url.clone();
        let web = MenuItem::new(t(app, "Open in Plane", &[]))
            .icon(Icon::ExternalLink)
            .on_select(move |app, tx| open_link(app, tx, &url));
        menu.maybe(opens)
            .maybe(run_item(app, chosen, &task))
            .maybe(thread)
            .maybe(moves)
            .separator()
            .item(web)
    });
    area
}

fn run_item(app: &App, chosen: &Chosen, task: &Arc<Task>) -> Option<MenuItem> {
    let item = MenuItem::new(t(app, "Run with agent", &[])).icon(Icon::MagicWand);
    let run = |id: &Id| {
        let (id, task) = (id.clone(), task.clone());
        move |app: &mut App, tx: &mut Tx| tasks::run(app, tx, &task, &id)
    };
    match chosen.run_in() {
        [] => None,
        [only] => Some(item.on_select(run(&only.id))),
        many => {
            let many = many.iter().map(|project| {
                MenuItem::new(project.title.clone()).key(&*project.id).on_select(run(&project.id))
            });
            Some(item.submenu(|menu| menu.items(many)))
        }
    }
}

/// The other columns a task can go to.
pub fn move_items(app: &App, list: &Tasks, task: &Arc<Task>) -> Vec<MenuItem> {
    let Some(board) = &list.board else { return Vec::new() };
    let now = &state_of(list, task).name;
    let others = board.states().iter().filter(|state| state.name != *now);
    let item = |to: &State| {
        let (to, task) = (to.clone(), task.clone());
        MenuItem::new(to.name.clone())
            .lead(row().size(16.0, 16.0).center().child(dot(app, &to)))
            .on_select(move |app, tx| tasks::move_to(app, tx, &task, &to))
    };
    others.map(item).collect()
}

fn column(
    app: &App,
    list: &Tasks,
    state: &State,
    tasks: Vec<Arc<Task>>,
    capped: bool,
    threads: &Threads,
) -> El {
    let c = &app.colors;
    let more = if capped && !tasks.is_empty() { "+" } else { "" };
    let count = format!("{}{more}", tr(app).count(tasks.len() as i64));
    let head = row()
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(dot(app, state))
        .child(
            text(state.name.clone())
                .font(font::ROW_MEDIUM)
                .color(c.text)
                .role("heading")
                .truncate()
                .shrink(),
        )
        .child(text(count).font(font::SMALL).color(c.text_faint));
    let is_closed = state.category == Category::Closed;
    let selected = list.open.as_ref().map(|open| &*open.key);
    // Not virtual rows: several of those on one page trip an assertion in Rune's debug builds, and
    // the reads are capped at a few hundred cards.
    let cards = tasks.iter().enumerate().map(|(index, task)| {
        let picked = selected == Some(&*task.key);
        let card = card(app, task, is_closed, picked, threads.get(&*task.key));
        motion::list_item(card, index)
    });
    let body = col()
        .key(format!("task-column-body {}", state.name))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(4.0)
        .pt(4.0)
        .pb(16.0)
        .gap(if is_closed { 2.0 } else { 8.0 })
        .scroll(ScrollSpec::default())
        .children(cards);
    let (name, to) = (state.name.clone(), state.clone());
    let column = col()
        .key(format!("task-column {}", state.name))
        .w(WIDTH)
        .h_full()
        .min_h(0.0)
        .radius(12.0)
        .on_payload_hover(move |app: &mut App, hover: &PayloadHover, tx: &mut Tx| {
            let carries = hover.payload().downcast_ref::<TaskDrag>().is_some();
            let is_over = carries && hover.phase() != PayloadHoverPhase::Leave;
            let over = &mut change(app).over;
            let is_here = over.as_deref() == Some(&*name);
            if is_over != is_here {
                *over = is_over.then(|| name.clone());
                tx.animated();
            }
        })
        .on_payload_drop_as(move |app: &mut App, drag: &TaskDrag, _, tx: &mut Tx| {
            change(app).over = None;
            tasks::move_to(app, tx, &drag.0, &to);
        })
        .child(head)
        .child(body)
        .transition(motion::rise());
    if list.over.as_deref() == Some(&*state.name) { column.fill(c.accent_faint()) } else { column }
}

fn card(
    app: &App,
    task: &Arc<Task>,
    is_closed: bool,
    selected: bool,
    thread: Option<&(ThreadRef, String)>,
) -> El {
    let c = &app.colors;
    let key = || text(task.display_key.clone()).font(font::MONO).color(c.text_muted);
    let content = if is_closed {
        let title = text(task.title.clone()).font(font::ROW).color(c.text_muted).truncate();
        row()
            .w_full()
            .h(32.0)
            .pl(12.0)
            .pr(8.0)
            .gap(8.0)
            .items_center()
            .child(icon(Icon::CircleCheck, 14.0).color(c.text_muted))
            .child(key())
            .child(row().grow(1.0).w(0.0).child(title.shrink()))
            .children(thread.map(|thread| chip(app, task, thread)))
            .child(actions(app, task))
    } else {
        let top = row()
            .w_full()
            .h(20.0)
            .gap(8.0)
            .items_center()
            .child(key().truncate().shrink())
            .children(task.priority.map(|level| priority(app, level)))
            .child(row().grow(1.0))
            .child(actions(app, task));
        let title = text(task.title.clone()).font(font::ROW_MEDIUM).color(c.text);
        let tags = (!task.labels.is_empty())
            .then(|| row().w_full().flex_wrap().gap(4.0).children(labels(app, task)));
        let days = day_chip(app, task);
        let foot = !task.assignees.is_empty() || thread.is_some() || days.is_some();
        let people = foot.then(|| {
            let faces = task.assignees.iter().take(4).enumerate().map(|(index, person)| {
                let face =
                    t3_images::person(app, person.shown(), person.avatar_url.as_deref(), 20.0);
                // A ring in the card's own colour sets apart the ones that overlap.
                let face = row().padding(2.0).radius(12.0).fill(c.raised).child(face);
                if index > 0 { face.ml(-8.0) } else { face.ml(-2.0) }
            });
            row()
                .w_full()
                .h(20.0)
                .gap(8.0)
                .items_center()
                .children(
                    (!task.assignees.is_empty()).then(|| row().items_center().children(faces)),
                )
                .children(days)
                .child(row().grow(1.0))
                .children(thread.map(|thread| chip(app, task, thread)))
        });
        col()
            .w_full()
            .padding(12.0)
            .gap(8.0)
            .child(top)
            .child(title.wrap().max_lines(3).w_full())
            .children(tags)
            .children(people)
    };
    let (opens, menu, drag) = (task.clone(), task.clone(), task.clone());
    let card = content
        .key(format!("task {}", task.key))
        .role("button")
        .label(format!("{} {}", task.display_key, task.title))
        .focusable(true)
        .press_on_return()
        .radius(if is_closed { 8.0 } else { 12.0 })
        .fill(match () {
            () if selected => c.accent_soft(),
            () if is_closed => c.surface.alpha(0.0),
            () => c.raised,
        })
        .hover_group()
        .focus_ring(1.5, -1.5, c.focus)
        .drag_payload(TaskDrag(drag))
        .drag_preview_label(format!("{} {}", task.display_key, task.title))
        .on_payload_drag_end(|app: &mut App, _: PayloadDragOutcome, tx: &mut Tx| {
            change(app).over = None;
            tx.animated();
        })
        .on_press(move |app: &mut App, tx: &mut Tx| task::open(app, tx, &opens))
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            show_menu(app, tx, &menu, true, [press.x, press.y]);
        });
    if selected {
        card
    } else {
        card.hover_fill(if is_closed { c.hover() } else { c.row_highlight })
    }
}

fn show_menu(app: &mut App, tx: &mut Tx, task: &Arc<Task>, right: bool, at: [f32; 2]) {
    change(app).menu = Some((task.clone(), right));
    open_menu_at(app, tx, MENU, at);
}

fn actions(app: &App, task: &Arc<Task>) -> El {
    let c = &app.colors;
    let of = task.key.clone();
    let label = t(app, "Actions for {task}", &[("task", (&*task.display_key).into())]);
    let task = task.clone();
    let shown = row()
        .key(format!("task-actions {}", task.key))
        .size(20.0, 20.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .hover_group()
        .hover_fill(c.hover())
        .child(icon(Icon::Ellipsis, 14.0).color(c.text_muted).group_color(c.text))
        .on_press(move |app: &mut App, tx: &mut Tx| match tx.press_point() {
            Some(at) => show_menu(app, tx, &task, false, [at.window_x, at.window_y]),
            // From the keyboard there is no place to open it, and the task has the same choices.
            None => task::open(app, tx, &task),
        });
    motion::reveal_on_hover(shown, format!("task {of}"))
}

fn chip(app: &App, task: &Task, (thread, title): &(ThreadRef, String)) -> El {
    let c = &app.colors;
    let thread = thread.clone();
    row()
        .key(format!("task-thread {}", task.key))
        .h(20.0)
        .max_w(144.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .fill(c.hover())
        .role("button")
        .label(t(app, "Open linked thread: {title}", &[("title", (&**title).into())]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .hover_group()
        .hover_fill(c.accent_soft())
        .child(icon(Icon::MessageSquare, 12.0).color(c.text_muted))
        .child(
            text(title.clone())
                .font(font::SMALL)
                .color(c.text_muted)
                .group_color(c.text)
                .truncate()
                .shrink(),
        )
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(thread.clone())));
        })
}

pub fn priority(app: &App, level: Priority) -> El {
    let c = &app.colors;
    let (label, color) = match level {
        Priority::Urgent => ("Urgent", c.error),
        Priority::High => ("High", c.attention),
        Priority::Medium => ("Medium", c.accent),
        Priority::Low => ("Low", c.text_muted),
    };
    let label = t_in(app, "issue priority", label, &[]);
    row()
        .gap(4.0)
        .items_center()
        .child(icon(Icon::Flag, 14.0).color(color))
        .child(text(label).font(font::SMALL).color(color))
}

pub fn labels(app: &App, task: &Task) -> Vec<El> {
    let badge = |label: &crate::tracker::Label| {
        let color = label.color.as_deref().and_then(hex).unwrap_or(app.colors.text_muted);
        label_badge(app, label.name.clone(), color).max_w(128.0)
    };
    task.labels.iter().map(badge).collect()
}

pub fn day_chip(app: &App, task: &Task) -> Option<El> {
    let c = &app.colors;
    let days = task.days(&tr(app))?;
    let words = text(days).font(font::SMALL).color(c.text_muted);
    let mark = icon(Icon::Calendar, 14.0).color(c.text_muted);
    Some(row().gap(4.0).items_center().child(mark).child(words))
}
