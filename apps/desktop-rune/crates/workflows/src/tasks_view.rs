//! The tasks page: which Plane project is on screen, its board, and the task beside it.

use rune::{Cx, El, Tx, col, row, text};
use t3_core::{App, Route, intent::Navigate};
use t3_prefs::{t, t_in};
use t3_ui::{Brand, Button, ButtonKind, ButtonSize, Icon, MenuItem, brand, font, menu, motion};

use crate::common::page_header;
use crate::tasks::{self, Chosen, Picked, Tasks, state};
use crate::{board, linking, task};

const PAGE: &str = "tasks-page";
/// Under this width the open task covers the board.
const NARROW: f32 = 768.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let list = state(app);
    list.visit.begin(app, tasks::visit);
    let chosen = tasks::chosen(app);
    let width = cx.layout_with(PAGE, |[_, _, width, _]| width).unwrap_or(cx.window_width());
    let open = list.open.as_ref().zip(chosen.as_ref());
    let panel = open.map(|(open, chosen)| task::panel(app, cx, chosen, open));
    let page = row().key(PAGE).w_full().h_full().min_h(0.0).fill(app.colors.canvas);
    let main = col()
        .key("tasks-main")
        .grow(1.0)
        .w(0.0)
        .h_full()
        .min_h(0.0)
        .child(header(app, cx, list, chosen.as_ref()))
        .child(body(app, list, chosen.as_ref()));
    match panel {
        Some(panel) if width < NARROW => page.child(panel.w_full()),
        Some(panel) => page.child(main).child(
            panel
                .w((width / 2.0).min(704.0))
                .border_sides([0.0, 0.0, 0.0, 1.0], app.colors.hairline),
        ),
        None => page.child(main),
    }
}

fn header(app: &App, cx: &Cx<App>, list: &Tasks, chosen: Option<&Chosen>) -> El {
    let title = t_in(app, "page title, a board of Plane work items", "Tasks", &[]);
    let servers = tasks::capable(app);
    let machine = tasks::environment(app).filter(|_| servers.len() > 1).map(|now| {
        let options = servers.iter().map(|(id, label)| ((*id).to_string(), (*label).to_owned()));
        let set = |picked: &mut Picked, id: &str| {
            let environment = Some(id.into());
            *picked = Picked { environment, mine: picked.mine, ..Picked::default() };
        };
        picker(app, "Machine", None, now, options.collect(), set)
    });
    let accounts = tasks::accounts(app);
    let account = tasks::account(app).filter(|_| accounts.len() > 1).map(|now| {
        let options = accounts.iter().map(|it| (it.id().to_owned(), it.label()));
        let set = |picked: &mut Picked, id: &str| {
            (picked.account, picked.scope) = (Some(id.to_owned()), None);
        };
        picker(app, "Plane account", None, now.id(), options.collect(), set)
    });
    let project = chosen.map(|chosen| {
        let scopes = chosen.account.scopes.iter();
        let options = scopes.map(|scope| (scope.key.clone(), scope.name.clone())).collect();
        let mark = brand(app, Brand::Plane, 14.0);
        let set = |picked: &mut Picked, key: &str| picked.scope = Some(key.to_owned());
        picker(app, "Plane project", Some(mark), &chosen.scope.key, options, set)
    });
    let reader = chosen.and_then(|chosen| Some((chosen, chosen.reader?)));
    let links = reader.map(|(chosen, _)| linking::button(app, chosen));
    let board = list.board.as_ref();
    let error = reader.and_then(|(_, reader)| board?.error(&reader.id)).map(|error| {
        let words = text(error.to_owned()).font(font::SMALL).color(app.colors.error);
        words.help_when_truncated(error.to_owned()).truncate().shrink()
    });
    let picks = row()
        .key("task-picks")
        .grow(1.0)
        .w(0.0)
        .h_full()
        .gap(8.0)
        .items_center()
        .scroll_x()
        .children(machine)
        .children(account)
        .children(project)
        .children(links)
        .children(error);
    let mine = list.picked.mine;
    let tools = board.map(|board| {
        let label = t_in(app, "filter, tasks assigned to me", "Mine", &[]);
        let mine = Button::new(label)
            .key("tasks-mine")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .lead(Icon::ListFilter)
            .pressed(mine)
            .on_press(move |app, tx| tasks::pick(app, tx, |picked| picked.mine = !mine));
        let refresh = Button::icon(Icon::RefreshCw, t(app, "Refresh tasks", &[]))
            .key("tasks-refresh")
            .size(ButtonSize::Sm)
            .disabled(board.is_loading())
            .on_press(tasks::refresh);
        row().gap(4.0).items_center().child(mine.build(app)).child(refresh.build(app))
    });
    page_header(app, cx, &title).child(picks).children(tools)
}

/// A button that names what is picked and opens the choices.
fn picker(
    app: &App,
    label: &'static str,
    lead: Option<El>,
    now: &str,
    options: Vec<(String, String)>,
    set: fn(&mut Picked, &str),
) -> El {
    let label = t(app, label, &[]);
    let shown = options.iter().find(|(id, _)| id == now).map_or(&label, |(_, name)| name);
    let mut trigger = Button::new(shown.clone())
        .key(format!("pick-{label}"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Compact)
        .chevron();
    if let Some(lead) = lead {
        trigger = trigger.lead_el(lead);
    }
    let trigger = trigger.build(app).max_w(224.0).label(format!("{label}: {shown}"));
    menu(app, &format!("pick-menu-{label}"), trigger, |menu| {
        menu.label(label.clone()).items(options.iter().map(|(id, name)| {
            let picked = id.clone();
            MenuItem::new(name.clone()).key(id).radio(id == now).on_select(
                move |app: &mut App, tx: &mut Tx| tasks::pick(app, tx, |to| set(to, &picked)),
            )
        }))
    })
}

fn body(app: &App, list: &Tasks, chosen: Option<&Chosen>) -> El {
    let Some(environment) = tasks::environment(app) else {
        return message(app, "No connected server can read tasks.");
    };
    let server = list.servers.get(environment);
    if server.is_none_or(|server| server.list.is_none()) {
        return match server.and_then(|server| server.error.clone()) {
            Some(error) => blank().child(words(app, error)),
            None => message(app, "Loading…"),
        };
    }
    if tasks::account(app).is_none() {
        let connect = Button::new(t(app, "Connect Plane", &[]))
            .key("connect-plane")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("source-control"))))
            .build(app);
        let about = "Connect Plane with an API key to see your tasks here.";
        return blank()
            .child(brand(app, Brand::Plane, 24.0))
            .child(words(app, t(app, about, &[])))
            .child(connect);
    }
    let Some(chosen) = chosen else {
        return message(app, "This Plane account has no projects yet.");
    };
    if chosen.reader.is_none() {
        let name = (&*chosen.scope.name).into();
        let about = t(app, "Link a project to {name} to see its tasks.", &[("name", name)]);
        return blank().child(words(app, about)).child(linking::button(app, chosen));
    }
    let Some(read) = &list.board else { return message(app, "Loading…") };
    let tasks = read.tasks(&chosen.scope.key);
    if tasks.is_empty() && read.is_loading() {
        return message(app, "Loading…");
    }
    board::board(app, list, chosen, tasks)
}

fn blank() -> El {
    col()
        .key("tasks-message")
        .w_full()
        .grow(1.0)
        .px(24.0)
        .gap(12.0)
        .center()
        .transition(motion::rise())
}

fn words(app: &App, words: String) -> El {
    text(words).font(font::ROW).color(app.colors.text_muted).wrap()
}

fn message(app: &App, about: &'static str) -> El {
    blank().child(words(app, t(app, about, &[])))
}
