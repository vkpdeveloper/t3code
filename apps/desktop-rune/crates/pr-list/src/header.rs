//! The page's title bar: search, sort, filters, saved views and refresh.

use rune::{Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, MenuItem, Placement, font, menu, search_input,
};

use crate::filters;
use crate::load;
use crate::model::Sort;
use crate::page::LIST;
use crate::state::{set_prefs, state, state_mut};
use crate::views;

pub const SEARCH: &str = "pull-request-search";
/// Below this the search takes a line of its own.
const ONE_LINE: f32 = 860.0;

pub fn view(app: &App, cx: &Cx<App>, width: f32) -> El {
    let c = &app.colors;
    let one_line = width >= ONE_LINE;
    let words = width >= 620.0;
    let title = text(t(app, "Pull requests", &[])).font(font::HEADING).color(c.text_strong);
    let controls = row()
        .gap(4.0)
        .items_center()
        .no_window_drag()
        .children(filters::host_button(app, words))
        .child(views::button(app, words))
        .child(sort(app, words))
        .child(filters::button(app, words))
        .child(refresh(app));
    let bar = row().w_full().h(48.0).gap(12.0).items_center().child(title);
    let bar = if one_line {
        bar.child(el().grow(1.0)).child(search(app).w(320.0).no_window_drag())
    } else {
        bar.child(el().grow(1.0))
    };
    let bar = t3_sidebar_chrome::fit_bar(app, cx, "pull-requests-bar", [16.0; 2], bar);
    col()
        .w_full()
        .child(bar.child(controls))
        .children((!one_line).then(|| row().w_full().px(16.0).pb(10.0).child(search(app).w_full())))
        .child(el().w_full().h(1.0).fill(c.hairline))
}

fn search(app: &App) -> El {
    let label = t(app, "Search pull requests, or label:bug", &[]);
    let field = search_input(&state(app).search, label, FieldSize::Sm)
        .on_edit(|app: &mut App| &mut state_mut(app).search)
        .on_change(load::typed)
        .on_submit(|app: &mut App, tx: &mut Tx| {
            load::submit(app, tx);
        })
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| match event.key {
            Key::Down => {
                tx.focus(LIST, false);
                crate::page::step(app, tx, crate::page::Step::First);
                true
            }
            Key::Escape if state(app).search.text.is_empty() => {
                tx.focus(LIST, false);
                true
            }
            Key::Escape => {
                clear(app, tx);
                true
            }
            _ => false,
        });
    let typed = !state(app).search.text.is_empty();
    let field = if typed { field.clear_button() } else { field };
    field.build(&app.kit).key(SEARCH)
}

pub fn clear(app: &mut App, tx: &mut Tx) {
    state_mut(app).search = rune::TextEdit::new("");
    load::submit(app, tx);
}

const SORTS: [(Sort, Icon, &str); 7] = [
    (Sort::Ready, Icon::GitMerge, "Merge readiness"),
    (Sort::Blocked, Icon::UserLock, "Blocked on me"),
    (Sort::Updated, Icon::Clock, "Recently updated"),
    (Sort::Newest, Icon::CalendarArrowDown, "Newest shown"),
    (Sort::Oldest, Icon::CalendarArrowUp, "Oldest shown"),
    (Sort::Largest, Icon::ArrowDown, "Largest shown"),
    (Sort::Smallest, Icon::ArrowUp, "Smallest shown"),
];

/// A header button: its words where there is room, otherwise its icon with a tooltip.
pub fn tool(app: &App, mark: Icon, label: &str, words: bool) -> Button {
    let label = t(app, label, &[]);
    let button = if words {
        Button::new(label.clone()).lead(mark).kind(ButtonKind::GhostMuted)
    } else {
        Button::icon(mark, label.clone())
    };
    button.size(ButtonSize::Sm)
}

fn sort(app: &App, words: bool) -> El {
    let current = state(app).prefs.sort;
    let trigger = tool(app, Icon::ArrowDownUp, "Sort", words).build(app);
    menu(app, "pull-request-sort", trigger, |menu| {
        let items = SORTS.map(|(sort, mark, label)| {
            MenuItem::new(t(app, label, &[]))
                .icon(mark)
                .radio(sort == current)
                .on_select(move |app, tx| set_prefs(app, tx, |prefs| prefs.sort = sort))
        });
        menu.placement(Placement::BottomEnd).items(items)
    })
}

fn refresh(app: &App) -> El {
    let list = state(app);
    let busy = list.reads.values().any(|read| read.is_busy());
    Button::icon(Icon::RefreshCw, t(app, "Refresh pull requests", &[]))
        .key("pull-request-refresh")
        .size(ButtonSize::Sm)
        .busy(busy && list.refreshing)
        .on_press(load::refresh)
        .build(app)
}
