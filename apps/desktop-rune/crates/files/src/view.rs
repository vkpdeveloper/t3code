//! The panel: a field to search, where the selection is, and the tree.

use rune::{El, GrowthSpec, KeyEvent, PointerPress, ScrollSpec, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonSize, Empty, FieldSize, Icon, busy, error_state, font, menu, motion,
    search_input, separator,
};

use crate::load::{hidden, refresh, search_changed, shown};
use crate::state::{Browser, browser, browser_mut, root_of, set_all_open};
use crate::{breadcrumbs, keys, menu as menus, row as rows};

pub const TREE: &str = "files-tree";
pub const SCROLLER: &str = "files-scroller";
pub const FIELD: &str = "files-search";

pub fn panel(app: &App, thread: &ThreadRef) -> El {
    let Some((root, project)) = root_of(app, thread) else { return col() };
    let (thread_shown, root_shown, root_hidden) = (thread.clone(), root.clone(), root.clone());
    let panel = col()
        .key(format!("files:{}:{}:{}", root.environment, thread.thread, root.cwd))
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_mount(move |app: &mut App, _: &mut Tx| shown(app, &thread_shown, &root_shown))
        .on_unmount(move |app: &mut App, _: &mut Tx| hidden(app, &root_hidden));
    // It appears once the panel is there.
    let Some(browser) = browser(app, &root) else { return panel };
    let place = browser.selection.cursor().cloned().unwrap_or_default();
    panel
        .child(header(app, browser))
        .child(
            row()
                .w_full()
                .h(26.0)
                .px(8.0)
                .child(breadcrumbs::trail(app, thread, &root, &project, &place, false)),
        )
        .child(separator(app))
        .child(body(app, browser))
        .children(footer(app, browser))
        .child(menus::layer(app, browser))
}

fn header(app: &App, browser: &Browser) -> El {
    let [edited, changed, submitted, keyed] = std::array::from_fn(|_| browser.root.clone());
    let search = search_input(&browser.search.edit, t!(app, "Search files"), FieldSize::Compact)
        .on_edit_opt(move |app: &mut App| {
            browser_mut(app, &edited).map(|browser| &mut browser.search.edit)
        })
        .on_change(move |app: &mut App, tx: &mut Tx| search_changed(app, tx, &changed))
        .on_submit(move |app: &mut App, tx: &mut Tx| keys::open_selected(app, tx, &submitted))
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            keys::in_search(app, event, tx, &keyed)
        })
        .build(&app.kit)
        .key(FIELD);

    let add = Button::icon(Icon::Plus, t!(app, "New")).size(ButtonSize::Compact).build(app);
    let folder = browser.cursor_row().map(|row| row.folder().into()).unwrap_or_default();
    let add = menu(app, "files-new", add, |menu| menus::new_items(app, browser, menu, folder));

    let root = browser.root.clone();
    let toggle = browser.all_open.map(|all_open| {
        let is_open = browser.opens_all || all_open;
        let (icon, label) = match is_open {
            true => (Icon::ChevronsDownUp, t!(app, "Collapse all folders")),
            false => (Icon::ChevronsUpDown, t!(app, "Expand all folders")),
        };
        Button::icon(icon, label)
            .key("files-all")
            .size(ButtonSize::Compact)
            .on_press(move |app, tx| set_all_open(app, tx, &root, !is_open))
            .build(app)
    });
    let root = browser.root.clone();
    let is_reading = browser.requests > 0;
    let label = if is_reading { t!(app, "Refreshing\u{2026}") } else { t!(app, "Refresh files") };
    let again = Button::icon(Icon::RefreshCw, t!(app, "Refresh workspace files"))
        .key("files-refresh")
        .size(ButtonSize::Compact)
        .tooltip(label)
        .on_press(move |app, tx| refresh(app, tx, &root))
        .build(app);
    row()
        .w_full()
        .items_center()
        .gap(2.0)
        .pt(8.0)
        .pb(4.0)
        .px(8.0)
        .child(row().grow(1.0).min_w(0.0).pr(4.0).child(search))
        .child(add)
        .children(toggle)
        .child(again)
}

fn body(app: &App, browser: &Browser) -> El {
    let c = &app.colors;
    let search = &browser.search;
    let is_searching = !search.query().is_empty();
    let listing = browser.tree.folders.get("");
    let root = browser.root.clone();
    let failed = |title: String, reason: &str| {
        let root = root.clone();
        error_state(app, title, reason, move |app, tx| refresh(app, tx, &root))
    };
    if let Some(error) = search.error.as_deref().filter(|_| is_searching) {
        return failed(t!(app, "Unable to search files."), error).key("files-search-failed");
    }
    let is_waiting = listing.is_none_or(|l| l.entries.is_none() && l.error.is_none());
    if browser.rows.is_empty() && (is_searching && search.found.is_none() || is_waiting) {
        let note = busy(app, t!(app, "Loading files\u{2026}"));
        return col().key("files-loading").w_full().grow(1.0).center().child(note);
    }
    if browser.rows.is_empty() {
        if let Some(error) = listing.and_then(|listing| listing.error.as_deref()) {
            return failed(t!(app, "Unable to load files."), error).key("files-failed");
        }
        let title = match is_searching {
            true => t!(app, "No matching files."),
            false => t!(app, "This folder is empty."),
        };
        let empty = Empty::new(title).compact().build(app).key("files-empty");
        return target(empty, browser);
    }

    let [keys_of, draws, watches, hears] = std::array::from_fn(|_| browser.root.clone());
    let list = col()
        .key("files-rows")
        .w_full()
        .growth(GrowthSpec { spring: motion::LAYOUT, ..GrowthSpec::default() })
        .virtual_rows(
            browser.item_count(),
            rows::ROW,
            move |app: &App, index| match self::browser(app, &keys_of) {
                Some(browser) => rows::key(browser, index).into(),
                None => index.to_string().into(),
            },
            move |app: &App, index| rows::item(app, &draws, index),
        )
        .virtual_rows_version(browser.version)
        .on_visible_rows(move |app: &mut App, range| {
            if let Some(browser) = browser_mut(app, &watches) {
                browser.visible = range;
            }
            crate::load::load_visible(app, &watches);
            false
        });
    let scroller = col()
        .key(SCROLLER)
        .w_full()
        .h_full()
        .px(6.0)
        .pb(8.0)
        .scroll(ScrollSpec::default())
        .child(list);
    let tree = col()
        .key(TREE)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .focusable(true)
        .no_focus_ring()
        .role("tree")
        .label(t!(app, "Files"))
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            keys::in_tree(app, event, tx, &hears)
        })
        .child(app.kit.scroll_bar(scroller));
    let is_target = browser.drop_on.as_deref() == Some("");
    let tree = if is_target { tree.border(1.0, c.row_selected_border) } else { tree };
    target(tree, browser)
}

/// The room around the rows stands for the workspace itself.
fn target(area: El, browser: &Browser) -> El {
    let root = browser.root.clone();
    let area = area.on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
        menus::open_on(app, tx, &root, None, [press.x, press.y]);
    });
    if browser.local { rows::drop_target(area, browser.root.clone(), "".into()) } else { area }
}

/// Says when the server left something out.
fn footer(app: &App, browser: &Browser) -> Option<El> {
    let is_partial = |browser: &Browser| browser.tree.folders.values().any(|l| l.truncated);
    let note = if browser.search.found.is_some() {
        browser.search.truncated.then(|| t!(app, "More matches available. Refine your search."))
    } else {
        is_partial(browser).then(|| t!(app, "Some workspace entries are not shown."))
    }?;
    let words = text(note).font(font::SMALL).color(app.colors.text_muted).wrap();
    Some(
        col()
            .key("files-note")
            .w_full()
            .transition(motion::rise())
            .child(separator(app))
            .child(row().px(12.0).py(6.0).child(words)),
    )
}
