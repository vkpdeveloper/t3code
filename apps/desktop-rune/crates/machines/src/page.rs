use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonSize, ComboboxOption, Empty, Icon, MenuItem, Placement, SearchSelect, font, menu,
    motion, settings_label,
};

use crate::health::Level;
use crate::live::{self, Machine, Machines};
use crate::{add, card, details};

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let groups = &app.get::<Machines>().groups;
    let mut body = col().w_full().gap(24.0).px(24.0).pt(12.0).pb(48.0);
    if groups.iter().next().is_none() {
        let nothing = t!(app, "No machines connected.");
        let nothing = Empty::new(nothing).icon(Icon::Server).build(app);
        body = body.child(nothing.key("empty").pt(80.0).transition(motion::rise()));
    } else {
        body = body.child(cards(app, cx));
    }
    if t3_cloud::account(app).is_some() {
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
                .scroll_edge_fade(16.0)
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
        .child(text(title).font(font::HEADING).color(c.text_strong).role("heading"))
        .child(
            text(t!(app, "{count} online", count = online)).font(font::SMALL).color(c.text_muted),
        )
        .child(el().grow(1.0))
        .children(find_machine(app))
        .child(add_menu);
    t3_sidebar_chrome::fit_bar(app, cx, "machines-bar", [24.0; 2], bar)
}

fn find_machine(app: &App) -> Option<El> {
    let groups = &app.get::<Machines>().groups;
    groups.iter().nth(1)?;
    let options = groups.iter().map(|machine| {
        let entry = &machine.entry;
        ComboboxOption::new(entry.key.clone(), entry.label.clone())
    });
    let title = t!(app, "Find a machine");
    let trigger = Button::icon(Icon::Search, title.clone()).size(ButtonSize::Sm).ghost().build(app);
    Some(
        SearchSelect::new("find-machine", title.clone())
            .trigger(trigger)
            .list_width(288.0)
            .search_placeholder(title)
            .empty(t!(app, "No matches found."))
            .options(options.collect())
            .on_change(|app, key, tx| details::show(app, tx, key))
            .build(app),
    )
}

fn section_title(app: &App, title: String) -> El {
    settings_label(app, title).role("heading")
}

/// All machines, those with problems first. Each goes under the shortest column so far, so the
/// cards leave no holes between them.
fn cards(app: &App, cx: &Cx<App>) -> El {
    const GAP: f32 = 12.0;
    let state = app.get::<Machines>();
    let machines: Vec<_> = state.groups.iter().collect();
    let width = cx.layout_size("machines-cards").map_or(cx.window_width(), |[width, _]| width);
    let columns = match width {
        width if width >= 1700.0 => 4,
        width if width >= 900.0 => 3,
        width if width >= 520.0 => 2,
        _ => 1,
    };
    // Few machines share the whole width, but one alone would only be stretched.
    let columns = columns.min(machines.len().max(2));
    let wide = (width - GAP * (columns - 1) as f32) / columns as f32;
    let name = |machine: &Machine| format!("machine-card-{}", machine.entry.key);
    let height = |machine: &&Arc<Machine>| {
        cx.layout_size(&name(machine)).map_or(200.0, |[_, height]| height) + GAP
    };
    let heights: Vec<f32> = machines.iter().map(height).collect();
    let mut placed = state.placed.borrow_mut();
    let before: Vec<_> = machines.iter().map(|it| placed.get(&it.entry.key).copied()).collect();
    let places = pack(&heights, columns, &before);
    *placed = machines.iter().map(|it| it.entry.key.clone()).zip(places.iter().copied()).collect();
    let mut tall = vec![0.0; columns];
    let mut grid = el().key("machines-cards").w_full();
    for (index, machine) in machines.into_iter().enumerate() {
        let place = places[index];
        let card =
            card::view(app, machine).w(wide).absolute(place as f32 * (wide + GAP), tall[place]);
        grid = grid.child(motion::list_item(card, index).key(name(machine)));
        tall[place] += heights[index];
    }
    grid.h((tall.into_iter().fold(0.0, f32::max) - GAP).max(0.0))
}

/// The column of each card. Cards stay in the columns they had `before` while that is about as
/// short, so they do not jump about when one of them gets a line more.
fn pack(heights: &[f32], columns: usize, before: &[Option<usize>]) -> Vec<usize> {
    const SLACK: f32 = 80.0;
    let tallest = |places: &[usize]| {
        let mut tall = vec![0.0; columns];
        places.iter().zip(heights).for_each(|(&place, height)| tall[place] += height);
        tall.into_iter().fold(0.0, f32::max)
    };
    let mut tall = vec![0.0; columns];
    let packed: Vec<usize> = heights
        .iter()
        .map(|height| {
            let place = (0..columns).min_by(|a, b| f32::total_cmp(&tall[*a], &tall[*b]));
            let place = place.unwrap_or(0);
            tall[place] += height;
            place
        })
        .collect();
    let before: Option<Vec<usize>> =
        before.iter().map(|place| place.filter(|&place| place < columns)).collect();
    match before {
        Some(before)
            if (0..columns.min(heights.len())).all(|column| before.contains(&column))
                && tallest(&before) <= tallest(&packed) + SLACK =>
        {
            before
        }
        _ => packed,
    }
}

#[cfg(test)]
mod tests {
    use super::pack;

    #[test]
    fn cards_fill_the_shortest_column_and_stay_there() {
        let heights = [400.0, 220.0, 410.0, 220.0, 215.0, 130.0];
        let places = pack(&heights, 3, &[None; 6]);
        assert_eq!(places, [0, 1, 2, 1, 0, 2]);
        let before: Vec<_> = places.iter().copied().map(Some).collect();
        // One more line in the second card moves nothing, a much longer one does.
        assert_eq!(pack(&[400.0, 245.0, 410.0, 220.0, 215.0, 130.0], 3, &before), places);
        assert_ne!(pack(&[400.0, 700.0, 410.0, 220.0, 215.0, 130.0], 3, &before), places);
        assert_eq!(pack(&heights, 2, &before).iter().max(), Some(&1));
    }
}
