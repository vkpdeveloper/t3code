//! The thread search field, its history and which result the arrows are on. The list itself, and
//! what matches, belong to `sidebar`.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{t, t_in, ui_state};
use t3_ui::{Button, ButtonSize, FieldSize, Icon, font, icon, input};

const FIELD: &str = "sidebar-search";
const HISTORY: &str = "sidebar.searchHistory";
const HISTORY_LIMIT: usize = 10;

struct Search {
    edit: TextEdit,
    focused: bool,
    /// What the arrows chose, while the text is still the one it was chosen for.
    highlight: Option<(String, usize)>,
    /// Newest first.
    history: Vec<String>,
    results: Option<fn(&App) -> Vec<ThreadRef>>,
}

pub fn register(app: &mut App) {
    let history = ui_state::get(app, HISTORY).unwrap_or_default();
    app.insert(Search {
        edit: TextEdit::new(""),
        focused: false,
        highlight: None,
        history,
        results: None,
    });
    // Remembers the words that found a thread, however it was opened from the results.
    app.on::<Navigate>(|app, _, Navigate(route)| {
        if let Route::Thread(thread) = route
            && results(app).contains(thread)
        {
            keep_query(app);
        }
    });
}

/// What to search threads for, without spaces around it. Empty when not searching.
pub fn search_query(app: &App) -> &str {
    app.get::<Search>().edit.text.trim()
}

/// Tells the field which threads the list shows for the current query, in order, so Enter can open
/// one. Call once while registering.
pub fn provide_results(app: &mut App, results: fn(&App) -> Vec<ThreadRef>) {
    app.get_mut::<Search>().results = Some(results);
}

/// The result to draw as chosen: the first until the arrows move.
pub fn highlighted_result(app: &App) -> Option<usize> {
    let count = results(app).len();
    (count > 0).then(|| chosen(app).unwrap_or(0).min(count - 1))
}

/// Empties the field, so the list shows every thread again.
pub fn clear_search(app: &mut App, tx: &mut Tx) {
    set_query(app, tx, "");
}

fn results(app: &App) -> Vec<ThreadRef> {
    if search_query(app).is_empty() {
        return Vec::new();
    }
    app.get::<Search>().results.map_or_else(Vec::new, |results| results(app))
}

fn set_query(app: &mut App, tx: &mut Tx, query: &str) {
    let search = app.get_mut::<Search>();
    search.edit = TextEdit::new(query);
    search.highlight = None;
    tx.focus(FIELD, false);
    tx.animated();
}

fn chosen(app: &App) -> Option<usize> {
    let search = app.get::<Search>();
    search.highlight.as_ref().filter(|(query, _)| *query == search.edit.text).map(|(_, at)| *at)
}

fn shows_history(app: &App) -> bool {
    let search = app.get::<Search>();
    search.focused && search.edit.text.trim().is_empty() && !search.history.is_empty()
}

fn keep_query(app: &mut App) {
    let search = app.get_mut::<Search>();
    remember(&mut search.history, &search.edit.text);
    let history = search.history.clone();
    ui_state::set(app, HISTORY, &history);
}

fn remember(history: &mut Vec<String>, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        return;
    }
    history.retain(|known| known != query);
    history.insert(0, query.to_owned());
    history.truncate(HISTORY_LIMIT);
}

/// The next row from `at`, wrapping. From nothing, down goes to the first and up to the last.
fn step(at: Option<usize>, count: usize, down: bool) -> usize {
    match (at, down) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(at), true) => (at + 1) % count,
        (Some(at), false) => (at + count - 1) % count,
    }
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let recent = shows_history(app);
    let count = if recent { app.get::<Search>().history.len() } else { results(app).len() };
    match event.key {
        Key::Escape => {
            if app.get::<Search>().edit.text.is_empty() {
                tx.blur();
            } else {
                keep_query(app);
                clear_search(app, tx);
            }
            true
        }
        Key::Up | Key::Down if count > 0 => {
            let at = if recent { chosen(app) } else { highlighted_result(app) };
            let next = step(at, count, event.key == Key::Down);
            let search = app.get_mut::<Search>();
            search.highlight = Some((search.edit.text.clone(), next));
            true
        }
        Key::Enter if count > 0 => {
            if recent {
                let Some(at) = chosen(app) else { return true };
                let query = app.get::<Search>().history[at].clone();
                set_query(app, tx, &query);
            } else if let Some(at) = highlighted_result(app) {
                let thread = results(app).swap_remove(at);
                t3_thread_find::search::open(app, tx, &thread);
            }
            true
        }
        Key::Enter if !search_query(app).is_empty() => {
            keep_query(app);
            true
        }
        _ => false,
    }
}

pub fn field(app: &App) -> El {
    let c = &app.colors;
    let search = app.get::<Search>();
    let placeholder = t_in(app, "search field placeholder", "Search", &[]);
    let edit = input(&search.edit, t(app, "Search threads", &[]), FieldSize::Sm)
        .plain()
        .placeholder(placeholder)
        .text_style(font::ROW)
        .on_edit(|app: &mut App| &mut app.get_mut::<Search>().edit)
        .on_key_preview(on_key)
        .build(&app.kit)
        .key(FIELD);
    let clear = (!search.edit.text.is_empty()).then(|| {
        Button::icon(Icon::X, t(app, "Clear thread search", &[]))
            .key("sidebar-search-clear")
            .size(ButtonSize::Micro)
            .on_press(clear_search)
            .build(app)
            .keyboard_focus_only()
            .preserve_focus_on_press(true)
    });
    let mut field = row()
        .key("sidebar-search-field")
        .grow(1.0)
        .w(0.0)
        .h(28.0)
        .pl(8.0)
        .pr(4.0)
        .center_y()
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
        .on_focus_within_change(|app: &mut App, focused, _: &mut Tx| {
            app.get_mut::<Search>().focused = focused;
        })
        .child(icon(Icon::Search, 16.0).color(c.text_faint).group_color(c.text))
        // The input keeps 11 of its own before the words, which start in line with the rows' words.
        .child(el().ml(-3.0).grow(1.0).w(0.0).child(edit.w_full()))
        .children(clear);
    if search.focused {
        field = field.fill(c.hover());
    }
    field
}

/// Past searches, to draw in place of the list. `None` unless the field has focus and is empty.
pub fn recent_searches(app: &App) -> Option<El> {
    if !shows_history(app) {
        return None;
    }
    let c = &app.colors;
    let chosen = chosen(app);
    let rows = app.get::<Search>().history.iter().enumerate().map(|(at, query)| {
        let on = chosen == Some(at);
        let pick = query.clone();
        let mark = icon(Icon::ArrowUpLeft, 14.0).color(c.text_faint);
        let line = row()
            .key(format!("recent-search-{query}"))
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(8.0)
            .hover_group()
            .hover_fill(c.hover())
            .role("option")
            .label(query.clone())
            .a11y_selected(on)
            .on_press(move |app: &mut App, tx: &mut Tx| set_query(app, tx, &pick))
            .child(text(query.clone()).font(font::ROW).color(c.text).truncate().grow(1.0).w(0.0))
            .child(if on { mark } else { mark.group_opacity(0.6, 1.0) });
        if on { line.fill(c.accent_soft()) } else { line }
    });
    let forget = Button::new(t(app, "Clear search history", &[]))
        .key("sidebar-clear-search-history")
        .kind(t3_ui::ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(|app, tx| {
            app.get_mut::<Search>().history.clear();
            ui_state::remove(app, HISTORY);
            tx.focus(FIELD, false);
            tx.animated();
        })
        .build(app)
        .keyboard_focus_only()
        .preserve_focus_on_press(true);
    Some(
        col()
            .w_full()
            .gap(1.0)
            .role("listbox")
            .preserve_focus_on_press(true)
            .label(t(app, "Recent searches", &[]))
            .children(rows)
            .child(row().w_full().pt(4.0).child(forget)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_the_ten_newest_once_each() {
        let mut history = Vec::new();
        for query in ["a", " b ", "a", "  "] {
            remember(&mut history, query);
        }
        assert_eq!(history, ["a", "b"]);
        for at in 0..12 {
            remember(&mut history, &at.to_string());
        }
        assert_eq!((history.len(), history[0].as_str()), (10, "11"));
    }

    #[test]
    fn arrows_wrap_around() {
        assert_eq!(step(None, 3, true), 0);
        assert_eq!(step(None, 3, false), 2);
        assert_eq!(step(Some(2), 3, true), 0);
        assert_eq!(step(Some(0), 3, false), 2);
    }
}
