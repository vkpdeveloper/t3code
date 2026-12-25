//! The list of pages, and search over every setting in its place.

use rune::{Cursor, El, Key, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, FieldSize, Icon, font, icon, input, motion};

use crate::frame::HEADER;
use crate::index::{self, Entry};
use crate::sections::{self, GROUPS, Section};
use crate::{Settings, jump};

const WIDTH: f32 = 224.0;
const SIDE: f32 = 10.0;
pub const RAIL_WIDTH: f32 = 56.0;
const FIELD: &str = "settings-search";
const LIST: &str = "settings-nav-list";
const RESULTS: &str = "settings-results";

pub fn view(app: &App, section: &'static str, narrow: bool) -> El {
    let width = if narrow { RAIL_WIDTH } else { WIDTH };
    let nav = col()
        .key("settings-nav")
        .w(width)
        .h_full()
        .fill(app.colors.text.alpha(if app.colors.is_dark() { 0.025 } else { 0.03 }))
        .border_sides([0.0, 1.0, 0.0, 0.0], app.colors.hairline)
        .role("navigation")
        .label(t(app, "Settings", &[]));
    if narrow && app.get::<Settings>().search_open {
        // The search panel covers this and holds the same rows.
        return nav;
    }
    if narrow {
        let search = Button::icon(Icon::Search, t(app, "Search settings", &[]))
            .key("settings-search-open")
            .tooltip_side(Side::Right)
            .on_press(focus_search)
            .build(app);
        let top = row().w_full().h(HEADER).justify_center().items_center().child(search);
        return nav.child(top).child(list(app, section, true));
    }
    nav.child(search_bar(app)).child(body(app, section)).children(account(app))
}

/// Who is signed in to T3 Connect, or the way in.
fn account(app: &App) -> Option<El> {
    let shown = t3_cloud::sidebar_account(app).or_else(|| t3_cloud::sidebar_sign_in(app))?;
    Some(row().key("settings-account").w_full().padding(SIDE).child(shown))
}

/// The narrow layout's search, with room for words, over the page.
pub fn overlay(app: &App, section: &'static str) -> El {
    let c = &app.colors;
    let away = |app: &mut App, tx: &mut Tx| {
        app.get_mut::<Settings>().search_open = false;
        tx.animated();
    };
    let panel = col()
        .key("settings-search-panel")
        .absolute(0.0, 0.0)
        .w(WIDTH + RAIL_WIDTH)
        .h_full()
        .fill(c.overlay)
        .border_sides([0.0, 1.0, 0.0, 0.0], c.overlay_border)
        .on_escape(away)
        .on_press(|_: &mut App, _: &mut Tx| {})
        .child(search_bar(app))
        .child(body(app, section));
    el().key("settings-search-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(away)
        .child(panel)
}

fn body(app: &App, section: &'static str) -> El {
    let query = &app.get::<Settings>().query.text;
    if query.trim().is_empty() { list(app, section, false) } else { results(app) }
}

pub fn focus_search(app: &mut App, tx: &mut Tx) {
    let settings = app.get_mut::<Settings>();
    settings.search_open = true;
    let empty = settings.query.text.is_empty();
    tx.focus_when_shown(FIELD, false);
    if !empty {
        tx.select_all_text(FIELD);
    }
}

fn clear(app: &mut App, tx: &mut Tx) {
    let settings = app.get_mut::<Settings>();
    settings.query = TextEdit::new("");
    settings.active = 0;
    tx.animated();
}

/// As tall as the page's own header, so the field and the title share one middle line.
fn search_bar(app: &App) -> El {
    row().w_full().h(HEADER).px(SIDE).items_center().child(field(app))
}

fn field(app: &App) -> El {
    let c = &app.colors;
    let query = &app.get::<Settings>().query;
    let edit = input(query, t(app, "Search settings", &[]), FieldSize::Sm)
        .plain()
        .placeholder(t_in(app, "search field placeholder", "Search", &[]))
        .text_style(font::ROW)
        .on_edit(|app: &mut App| {
            let settings = app.get_mut::<Settings>();
            settings.active = 0;
            &mut settings.query
        })
        .on_key_preview(on_key)
        .build(&app.kit)
        .key(FIELD);
    let clear = (!query.text.is_empty()).then(|| {
        Button::icon(Icon::X, t(app, "Clear settings search", &[]))
            .key("settings-search-clear")
            .size(ButtonSize::Micro)
            .on_press(|app: &mut App, tx: &mut Tx| {
                clear(app, tx);
                tx.focus(FIELD, false);
            })
            .build(app)
    });
    row()
        .key("settings-search-field")
        .w_full()
        .h(28.0)
        .pl(8.0)
        .pr(4.0)
        .items_center()
        .radius(8.0)
        .fill(c.hover())
        .focus_within_ring(1.5, -1.5, c.focus)
        .child(icon(Icon::Search, 14.0).color(c.text_faint))
        .child(edit.grow(1.0).w(0.0))
        .children(clear)
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let settings = app.get::<Settings>();
    if event.key == Key::Escape {
        if settings.query.text.is_empty() {
            app.get_mut::<Settings>().search_open = false;
            tx.focus(crate::frame::FRAME, false);
        } else {
            clear(app, tx);
        }
        return true;
    }
    let found = index::search(app, &settings.query.text);
    let Some(last) = found.len().checked_sub(1) else { return false };
    let at = settings.active.min(last);
    let next = match event.key {
        Key::Down if at == last => 0,
        Key::Down => at + 1,
        Key::Up if at == 0 => last,
        Key::Up => at - 1,
        Key::Enter => {
            jump::open_setting(app, tx, found[at].id);
            return true;
        }
        _ => return false,
    };
    app.get_mut::<Settings>().active = next;
    tx.scroll_into_view_in(RESULTS, result_key(found[next]));
    true
}

/// Scrolls the list of pages to the open one.
pub fn reveal(tx: &mut Tx, section: &'static str) {
    let current = sections::parent(section).map_or(section, |parent| parent.id);
    tx.scroll_into_view_in(LIST, format!("settings-nav-{current}"));
}

fn list(app: &App, section: &'static str, rail: bool) -> El {
    let secrets = index::has_secrets(app);
    let current = sections::parent(section).map_or(section, |parent| parent.id);
    let groups = GROUPS.iter().map(|group| {
        let shown = group.sections.iter().filter(|section| section.id != "secrets" || secrets);
        let heading = (!group.quiet && !rail).then(|| {
            let name = text(t(app, group.heading, &[])).font(font::SMALL_MEDIUM);
            row().h(24.0).px(8.0).items_center().child(name.color(app.colors.text_faint).truncate())
        });
        let here = group.sections.iter().any(|section| section.id == current);
        let rows = col().w_full().gap(2.0);
        let rows = if here { rows.paint_order(-1) } else { rows };
        rows.role("group")
            .label(t(app, group.heading, &[]))
            .children(heading)
            .children(shown.map(|section| item(app, section, section.id == current, rail)))
    });
    col()
        .key(LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(SIDE)
        .pb(12.0)
        .gap(12.0)
        .scroll(ScrollSpec::default())
        .scroll_margin(16.0)
        .scroll_edge_fade(16.0)
        .children(groups)
}

pub fn label(app: &App, section: &Section) -> String {
    if matches!(section.id, "source-control" | "access") {
        return t_in(app, "settings navigation item", section.label, &[]);
    }
    t(app, section.label, &[])
}

fn item(app: &App, section: &'static Section, selected: bool, rail: bool) -> El {
    let c = &app.colors;
    let name = label(app, section);
    let ink = if selected { c.text_strong } else { c.text_muted };
    let item = row()
        .key(format!("settings-nav-{}", section.id))
        .w_full()
        .h(if rail { 36.0 } else { 30.0 })
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .role("link")
        .label(name.clone())
        .a11y_selected(selected)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Settings(section.id)));
        });
    let item = if selected {
        // The selection slides under the other rows, not over their words.
        item.child(motion::selection(app, "settings-nav", 8.0)).paint_order(-1)
    } else {
        item.hover_fill(c.hover())
    };
    let mark =
        icon(section.icon, 16.0).key("icon").color(if selected { c.link } else { c.text_muted });
    if rail {
        return item.justify_center().help(name).child(mark);
    }
    // Keyed, or the selection arriving before them makes them slide aside.
    item.child(mark)
        .child(text(name).key("name").font(font::ROW_MEDIUM).color(ink).truncate().shrink())
}

fn result_key(entry: &Entry) -> String {
    format!("settings-result-{}", entry.id)
}

fn results(app: &App) -> El {
    let c = &app.colors;
    let settings = app.get::<Settings>();
    let found = index::search(app, &settings.query.text);
    if found.is_empty() {
        let none = text(t(app, "No settings found", &[])).font(font::SMALL).color(c.text_muted);
        return row().w_full().pt(16.0).justify_center().child(none);
    }
    let active = settings.active.min(found.len() - 1);
    let rows = found.into_iter().enumerate().map(|(at, entry)| {
        let section = sections::find(entry.section);
        let mark = section.map_or(Icon::Settings2, |section| section.icon);
        let place = section.map(|section| label(app, section)).unwrap_or_default();
        let words = col()
            .grow(1.0)
            .w(0.0)
            .child(text(index::title(app, entry.id)).font(font::ROW_MEDIUM).color(c.text).wrap())
            .child(text(place).font(font::SMALL).color(c.text_muted).truncate());
        let result = row()
            .key(result_key(entry))
            .w_full()
            .min_h(40.0)
            .px(8.0)
            .py(6.0)
            .gap(8.0)
            .items_start()
            .radius(8.0)
            .role("option")
            .a11y_selected(at == active)
            .cursor(Cursor::Pointer)
            .on_hover_change(move |app: &mut App, over: bool, _: &mut Tx| {
                if over {
                    app.get_mut::<Settings>().active = at;
                }
            })
            .on_press(move |app: &mut App, tx: &mut Tx| {
                jump::open_setting(app, tx, entry.id);
            })
            .child(icon(mark, 16.0).color(c.text_faint).mt(2.0))
            .child(words);
        if at == active { result.fill(c.accent_soft()) } else { result }
    });
    col()
        .key(RESULTS)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(SIDE)
        .pb(12.0)
        .gap(2.0)
        .role("listbox")
        .label(t(app, "Search settings", &[]))
        .scroll(ScrollSpec::default())
        .children(rows)
}
