//! Searching Open VSX and installing what it finds.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rune::{El, Key, KeyEvent, LiveRegion, Pixels, SurfaceFit, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Empty, FieldSize, Icon, Select, SelectOption, Tone,
    after, busy, busy_mark, confirm, font, host_icon, icon, input, notice, open_link,
};

use super::openvsx::{self, Extension, Sort};
use super::{finish, say_added, state, state_mut, ticket};
use crate::{in_background, library};

const FIELD: &str = "theme-search";
const SUGGESTED: [&str; 4] = ["Dracula", "Catppuccin", "Nord", "Tokyo Night"];
const PAUSE: Duration = Duration::from_millis(350);
const ICON: f32 = 40.0;

type Wanted = (String, Sort);

#[derive(Default)]
pub(super) struct Search {
    field: TextEdit,
    query: String,
    sort: Sort,
    results: Option<Vec<Extension>>,
    icons: HashMap<String, Pixels>,
    problem: Option<String>,
    /// The ticket of the pause that waits for typing to end.
    pause: Option<u64>,
    /// The ticket of the search under way, and how to stop it.
    request: Option<(u64, Arc<AtomicBool>)>,
    /// The extension being installed.
    installing: Option<(String, u64, Arc<AtomicBool>)>,
    /// What the results on screen answer. Only successful searches count.
    shown: Option<Wanted>,
    handled: Option<Wanted>,
    /// An install stopped a search, which has to run again afterwards.
    interrupted: bool,
}

impl Search {
    fn wanted(&self) -> Wanted {
        (self.query.clone(), self.sort)
    }

    fn stop_request(&mut self) {
        if let Some((_, stopped)) = self.request.take() {
            stopped.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop(&mut self) {
        self.stop_request();
        if let Some((_, _, stopped)) = self.installing.take() {
            stopped.store(true, Ordering::Relaxed);
        }
    }

    fn clear(&mut self) {
        self.stop_request();
        *self = Self {
            field: std::mem::take(&mut self.field),
            sort: self.sort,
            icons: std::mem::take(&mut self.icons),
            ..Self::default()
        };
    }
}

fn search(app: &App) -> &Search {
    &state(app).search
}

fn search_mut(app: &mut App) -> &mut Search {
    &mut state_mut(app).search
}

/// Waits for typing to pause: a search for half a word is for text no longer on screen.
fn typed(app: &mut App, tx: &mut Tx) {
    let query = search(app).field.text.trim().to_owned();
    if query == search(app).query {
        return;
    }
    let ticket = ticket(app);
    let search = search_mut(app);
    search.query = query;
    search.pause = None;
    tx.animated();
    if search.query.is_empty() {
        if search.installing.is_none() {
            search.clear();
        }
        return;
    }
    search.pause = Some(ticket);
    after(app, PAUSE, move |app, tx| {
        if search_mut(app).pause.take_if(|pause| *pause == ticket).is_some() {
            settle(app, tx);
        }
    });
}

/// Starts the search the field and the sort order ask for, unless its results are here already.
fn settle(app: &mut App, tx: &mut Tx) {
    let search = search_mut(app);
    let wanted = Some(search.wanted());
    let changed = search.handled != wanted;
    if search.installing.is_some() || search.query.is_empty() || !(changed || search.interrupted) {
        return;
    }
    let is_shown = search.shown == wanted;
    search.handled = wanted;
    search.interrupted = false;
    if changed || !is_shown {
        search.problem = None;
    }
    tx.animated();
    if is_shown { search.stop_request() } else { fetch(app, tx) }
}

/// Return, or the same suggestion again, searches even for what is on screen.
fn search_now(app: &mut App, tx: &mut Tx) {
    let search = search_mut(app);
    if search.installing.is_some() || search.query.is_empty() {
        return;
    }
    search.pause = None;
    search.handled = Some(search.wanted());
    search.interrupted = false;
    search.problem = None;
    tx.animated();
    fetch(app, tx);
}

fn fetch(app: &mut App, tx: &mut Tx) {
    let ticket = ticket(app);
    let stopped = Arc::<AtomicBool>::default();
    let search = search_mut(app);
    search.stop_request();
    search.request = Some((ticket, stopped.clone()));
    let wanted = search.wanted();
    let (query, sort) = wanted.clone();
    tx.announce(t(app, "Searching themes...", &[]), LiveRegion::Polite);
    let work = move || openvsx::search(&query, sort, &stopped);
    in_background(app, work, move |app, tx, found| {
        if self::search(app).request.as_ref().is_none_or(|(current, _)| *current != ticket) {
            return;
        }
        let problem = found.as_ref().err().map(|problem| problem.text(app));
        let search = search_mut(app);
        search.request = None;
        search.shown = found.is_ok().then_some(wanted);
        search.results = found.ok();
        search.problem = problem;
        tx.animated();
        if let Some(results) = &search.results {
            let count = [("count", results.len().into())];
            let says = "{count, plural, one {{count} supported theme found.} other {{count} supported themes found.}}";
            tx.announce(t(app, says, &count), LiveRegion::Polite);
            load_icons(app);
        }
    });
}

fn load_icons(app: &App) {
    let search = search(app);
    let missing = search.results.iter().flatten().filter_map(|extension| extension.icon.clone());
    for url in missing.filter(|url| !search.icons.contains_key(url)) {
        // Drawn at twice its size, for sharp screens.
        let side = ICON as u32 * 2;
        let source = url.clone();
        in_background(
            app,
            move || openvsx::icon(&source, side),
            move |app, tx, rgba| {
                if let Some(rgba) = rgba {
                    search_mut(app).icons.insert(url, Pixels::from_rgba(side, side, rgba));
                    tx.animated();
                }
            },
        );
    }
}

fn install(app: &mut App, tx: &mut Tx, extension: Extension, may_update: bool) {
    search_mut(app).problem = None;
    let before = library::collection(app, &extension.collection);
    let updates = !before.is_empty();
    if updates && !may_update {
        let name = [("name", extension.name.as_str().into())];
        let about = "This replaces its installed variants, including any local edits. Variants no longer in the extension will be removed.";
        let question = Confirm::new(t(app, "Update “{name}”?", &name))
            .body(t(app, about, &[]))
            .action(t(app, "Update theme", &[]))
            .cancel_label(t(app, "Cancel", &[]))
            .on_confirm(move |app, tx| install(app, tx, extension.clone(), true));
        confirm(app, tx, question);
        return;
    }
    let ticket = ticket(app);
    let stopped = Arc::<AtomicBool>::default();
    let search = search_mut(app);
    search.stop_request();
    search.interrupted = true;
    search.installing = Some((extension.id.clone(), ticket, stopped.clone()));
    tx.animated();
    let collection = extension.collection.clone();
    let work = move || openvsx::themes(&extension, &stopped);
    in_background(app, work, move |app, tx, themes| {
        let current = |(_, current, _): &(String, u64, Arc<AtomicBool>)| *current == ticket;
        if !self::search(app).installing.as_ref().is_some_and(current) {
            return;
        }
        let result = themes.and_then(|themes| {
            library::replace_collection(app, tx, &collection, &themes, &before).map(|()| themes)
        });
        match result {
            Ok(themes) => {
                say_added(app, tx, &themes, updates);
                finish(app, tx);
            }
            Err(problem) => {
                let problem = problem.text(app);
                let search = search_mut(app);
                search.installing = None;
                if search.query.is_empty() {
                    search.clear();
                } else if search.pause.is_none() {
                    settle(app, tx);
                }
                search_mut(app).problem = Some(problem);
                tx.animated();
            }
        }
    });
}

pub(super) fn section(app: &App) -> El {
    let c = &app.colors;
    let search = search(app);
    let heading = col()
        .w_full()
        .gap(2.0)
        .child(text(t(app, "Search community themes", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(
            text(t(app, "Find open-source themes from Open VSX.", &[]))
                .font(font::SMALL)
                .color(c.text_muted)
                .wrap(),
        );
    let searching = search.request.is_some();
    let section = col().key("theme-search-section").w_full().gap(12.0);
    let section = section.child(heading).child(field(app));
    let section = section.children((!searching || search.results.is_some()).then(|| tools(app)));
    let problem = search.problem.as_ref();
    let section = section.children(
        problem.map(|problem| notice(app, Tone::Error, problem.as_str(), None).key("problem")),
    );
    section.children(match &search.results {
        None if searching => Some(
            row()
                .key("busy")
                .w_full()
                .h(80.0)
                .center()
                .child(busy(app, t(app, "Searching themes...", &[]))),
        ),
        None => None,
        Some(results) if results.is_empty() => Some(
            Empty::new(t(app, "No supported open-source themes found", &[]))
                .description(t(app, "Try a broader search.", &[]))
                .compact()
                .build(app),
        ),
        Some(results) => {
            let cards = results.iter().map(|extension| card(app, extension));
            Some(el().key("results").w_full().equal_columns(2).gap(8.0).children(cards))
        }
    })
}

fn field(app: &App) -> El {
    let search = search(app);
    let mark =
        if search.request.is_some() { busy_mark(app, 16.0) } else { icon(Icon::Search, 16.0) };
    let hint = t(app, "Search themes...", &[]);
    let field = input(&search.field, t(app, "Search Open VSX themes", &[]), FieldSize::Lg)
        .leading(mark.color(app.colors.text_muted))
        .placeholder(hint)
        .autofocus()
        .on_edit(|app: &mut App| &mut search_mut(app).field)
        .on_change(typed)
        .on_key(|app: &mut App, key: &KeyEvent, tx: &mut Tx| match key.key {
            Key::Escape if !search_mut(app).field.text.is_empty() => {
                search_mut(app).field.clear();
                typed(app, tx);
                true
            }
            Key::Enter => {
                if self::search(app).request.is_none() {
                    // The pause may not be over yet, so the field is read here.
                    typed(app, tx);
                    search_now(app, tx);
                }
                true
            }
            _ => false,
        });
    field.build(&app.kit).key(FIELD).w_full()
}

fn tools(app: &App) -> El {
    let c = &app.colors;
    let search = search(app);
    let held = search.installing.is_some();
    let small = |words: &str| text(t(app, words, &[])).font(font::SMALL).color(c.text_muted);
    let suggestions = SUGGESTED.iter().map(|name| {
        Button::new(*name)
            .key(format!("theme-search-{name}"))
            .ghost()
            .size(ButtonSize::Xs)
            .disabled(held)
            .on_press(|app, tx| {
                if search_mut(app).query == *name {
                    return search_now(app, tx);
                }
                search_mut(app).field = TextEdit::new(*name);
                typed(app, tx);
            })
            .build(app)
    });
    let suggestions = row().gap(6.0).items_center().child(small("Popular")).children(suggestions);
    let found = search.results.as_ref().is_some_and(|results| !results.is_empty());
    let sort = found.then(|| {
        let select = Select::new("theme-search-sort", t(app, "Sort themes", &[]))
            .width(184.0)
            .disabled(held)
            .current(search.sort.id());
        let select = Sort::ALL.into_iter().fold(select, |select, sort| {
            select.item(SelectOption::new(sort.id(), t(app, sort.label(), &[])))
        });
        let select = select.on_change(|app, id, tx| {
            let Some(sort) = Sort::ALL.into_iter().find(|sort| sort.id() == id) else {
                return;
            };
            search_mut(app).sort = sort;
            if search_mut(app).pause.is_none() {
                settle(app, tx);
            }
        });
        row().gap(8.0).items_center().child(small("Sort")).child(select.build(app))
    });
    row()
        .key("tools")
        .w_full()
        .min_h(32.0)
        .items_center()
        .child(suggestions)
        .child(el().grow(1.0))
        .children(sort)
}

/// `999`, `1.2K`, `3.4M`.
fn compact(app: &App, number: u64) -> String {
    let (scaled, unit) = match number {
        ..1_000 => return number.to_string(),
        1_000..999_950 => (number as f64 / 1e3, "K"),
        _ => (number as f64 / 1e6, "M"),
    };
    let digits = usize::from((scaled * 10.0).round() % 10.0 != 0.0);
    format!("{}{unit}", tr(app).decimal(scaled, digits))
}

fn card(app: &App, extension: &Extension) -> El {
    let c = &app.colors;
    let search = search(app);
    let name = [("name", extension.name.as_str().into())];
    let picture = extension.icon.as_ref().and_then(|url| search.icons.get(url));
    let tile = row().size(ICON, ICON).radius(8.0).center().fill(c.raised);
    let tile = match picture {
        Some(picture) => tile.pixels_fit(picture, SurfaceFit::Fill),
        None => tile.child(icon(Icon::Palette, 16.0).color(c.text_muted)),
    };
    let count = [
        ("count", extension.downloads.into()),
        ("formatted", compact(app, extension.downloads).into()),
    ];
    let downloads = "{count, plural, one {{formatted} download} other {{formatted} downloads}}";
    let by = format!("{} · {}", extension.publisher, t(app, downloads, &count));
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text(extension.name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .child(text(by).font(font::SMALL).color(c.text_muted).truncate());
    let about = match extension.description.as_str() {
        "" => t(app, "A community color theme for your editor.", &[]),
        about => about.to_owned(),
    };
    let about = text(about).font(font::SMALL).color(c.text_muted).wrap().max_lines(2);

    let source = extension.source.clone().map(|url| {
        let hosts = [("github.com", "github"), ("gitlab.com", "gitlab")];
        let host = hosts.iter().find(|(host, _)| url.starts_with(&format!("https://{host}/")));
        let source = Button::icon(Icon::ExternalLink, t(app, "View source for {name}", &name));
        let source = match host {
            Some((_, kind)) => source.lead_el(host_icon(app, kind, 14.0)),
            None => source,
        };
        source
            .key("source")
            .ghost()
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| open_link(app, tx, &url))
            .build(app)
    });
    let has = !library::collection(app, &extension.collection).is_empty();
    let runs = search.installing.as_ref().is_some_and(|(id, ..)| *id == extension.id);
    let (word, mark) = match (runs, has) {
        (true, true) => ("Updating...", Icon::RefreshCw),
        (true, false) => ("Installing...", Icon::PackagePlus),
        (false, true) => ("Update", Icon::RefreshCw),
        (false, false) => ("Install", Icon::PackagePlus),
    };
    let chosen = extension.clone();
    let action = Button::new(t(app, word, &[]))
        .key("install")
        .lead(mark)
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .busy(runs)
        .disabled(search.installing.is_some() && !runs)
        .on_press(move |app, tx| install(app, tx, chosen.clone(), false));
    let says = match (runs, has) {
        (true, true) => "Updating {name}",
        (true, false) => "Installing {name}",
        (false, true) => "Update {name}",
        (false, false) => "Install {name}",
    };
    col()
        .key(format!("theme-result-{}", extension.id))
        .min_w(0.0)
        .padding(12.0)
        .gap(12.0)
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .child(row().w_full().gap(12.0).items_center().child(tile).child(words))
        .child(col().w_full().min_h(32.0).grow(1.0).child(about))
        .child(
            row()
                .w_full()
                .items_center()
                .children(source)
                .child(el().grow(1.0))
                .child(action.build(app).label(t(app, says, &name))),
        )
}
