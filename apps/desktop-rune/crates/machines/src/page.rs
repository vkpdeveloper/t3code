use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, Icon, MenuItem, Placement, font, menu, motion};

use crate::health::Level;
use crate::live::{self, Machine, Machines};
use crate::{add, card, details, map};

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let groups = &app.get::<Machines>().groups;
    let columns = match cx.window_width() {
        width if width >= 1280.0 => 3,
        width if width >= 768.0 => 2,
        _ => 1,
    };
    let title = |context, title| t_in(app, context, title, &[]);
    let sections = [
        (
            "attention",
            title("section title, machines with problems", "Needs attention"),
            &groups.attention,
        ),
        ("healthy", title("section title, machines without problems", "Healthy"), &groups.healthy),
        ("silent", title("health of a computer", "No live data"), &groups.silent),
    ];
    let on_map = map::is_shown(app);
    let mut body = col().w_full().gap(24.0).px(24.0).pt(16.0).pb(48.0);
    if on_map {
        body = body.child(map::view(app));
    } else if groups.iter().next().is_none() {
        let nothing = t!(app, "No machines connected.");
        let nothing = text(nothing).font(font::ROW).color(c.text_muted);
        body = body.child(nothing.key("empty").transition(motion::rise()));
    }
    for (key, title, machines) in sections {
        if !on_map && !machines.is_empty() {
            body = body.child(section(app, key, title, machines, columns));
        }
    }
    if !on_map && t3_cloud::account(app).is_some() {
        body = body.child(
            col()
                .key("t3-connect")
                .w_full()
                .gap(8.0)
                .on_mount(t3_cloud::check_environments)
                .child(section_title(app, t!(app, "T3 Connect")))
                .child(t3_cloud::connect_rows(app)),
        );
    }
    add::dialog(app);
    details::dialog(app, cx.window_width());
    col()
        .key("machines-page")
        .w_full()
        .h_full()
        .fill(c.canvas)
        .on_mount(|app: &mut App, tx: &mut Tx| live::start(app, tx))
        .on_unmount(|app: &mut App, _: &mut Tx| live::stop(app))
        .child(header(app, cx))
        .child(
            col()
                .key("machines-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
}

fn header(app: &App, cx: &Cx<App>) -> El {
    let c = &app.colors;
    let is_online = |machine: &&Arc<Machine>| {
        !matches!(machine.health.level, Level::Offline | Level::Connecting)
    };
    let online = app.get::<Machines>().groups.iter().filter(is_online).count();
    let title = t_in(app, "page title, list of connected computers", "Machines", &[]);
    let add_button = Button::new(t!(app, "Add machine"))
        .key("machines-add")
        .size(ButtonSize::Sm)
        .primary()
        .lead(Icon::Plus)
        .build(app);
    let add_menu = menu(app, "machines-add-menu", add_button, |menu| {
        menu.placement(Placement::BottomEnd)
            .item(MenuItem::new(t!(app, "T3 Code server")).on_select(|app, tx| {
                app.emit(tx, Navigate(Route::Settings("connections")));
            }))
            .item(
                MenuItem::new(t!(app, "SSH machine"))
                    .disabled(!add::can_add(app))
                    .on_select(add::start),
            )
    });
    let bar = row()
        .w_full()
        .h(52.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(text(title).font(font::HEADING).color(c.text_strong).role("heading"))
        .child(
            text(t!(app, "{count} online", count = online)).font(font::SMALL).color(c.text_muted),
        )
        .child(el().grow(1.0))
        .child(map::switch(app))
        .child(add_menu);
    t3_sidebar_chrome::fit_bar(app, cx, "machines-bar", [24.0; 2], bar)
}

fn section_title(app: &App, title: String) -> El {
    text(title).font(font::SMALL_MEDIUM).color(app.colors.text_muted).role("heading")
}

fn section(
    app: &App,
    key: &'static str,
    title: String,
    machines: &[Arc<Machine>],
    columns: usize,
) -> El {
    let cards = machines.iter().enumerate().map(|(index, machine)| {
        motion::list_item(card::view(app, machine), index).key(machine.entry.key.clone())
    });
    col()
        .key(key)
        .w_full()
        .gap(8.0)
        .child(section_title(app, title))
        .child(el().w_full().equal_columns(columns).gap(12.0).items_start().children(cards))
}
