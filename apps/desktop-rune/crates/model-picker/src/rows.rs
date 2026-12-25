//! The list of models: which rows a tab or a search has, and how each is drawn.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, Route, intent};
use t3_prefs::{keys, t, t_in};
use t3_ui::{Button, Empty, Icon, font, icon, outline_badge};

use crate::catalog::Model;
use crate::choice::status_message;
use crate::mark::{Mark, filled_star};
use crate::picker::{self, Subject, Tab};
use crate::provider::{Entry, kind_label};
use crate::search::{Fields, score};

/// 32 for the row and 2 between two of them.
const PITCH: f32 = 34.0;
const HEADING_PITCH: f32 = 48.0;

pub enum Row {
    Model(ModelRow),
    Heading(Heading),
}

#[derive(Clone)]
pub struct ModelRow {
    key: String,
    pub instance: String,
    pub slug: String,
    name: String,
    provider: String,
    mark: Mark,
    service: Option<String>,
    is_legacy: bool,
    is_new: bool,
    is_unavailable: bool,
    is_favorite: bool,
    pub is_selected: bool,
    /// The star waits for the pointer even when on, as in a list of only favourites.
    star_on_hover: bool,
    /// The shortcut that picks it.
    jump: Option<usize>,
}

/// Folds the rows of one service, or the older models.
pub struct Heading {
    key: String,
    title: String,
    detail: Option<String>,
    is_open: bool,
    /// Nothing behind it can run now.
    is_unavailable: bool,
}

impl Row {
    pub fn key(&self) -> &str {
        match self {
            Row::Model(it) => &it.key,
            Row::Heading(it) => &it.key,
        }
    }

    pub fn can_press(&self) -> bool {
        match self {
            Row::Model(_) => true,
            Row::Heading(it) => !it.is_unavailable,
        }
    }
}

pub fn build(
    app: &App,
    subject: &Subject,
    tab: &Tab,
    query: &str,
    turned: &HashSet<String>,
) -> Vec<Row> {
    let mut rows = if !query.is_empty() {
        search(subject, query).into_iter().map(Row::Model).collect()
    } else {
        match tab {
            Tab::Favorites => {
                let all = entries(subject).flat_map(|entry| models(subject, entry));
                let mut favorites: Vec<Row> =
                    all.filter(|it| it.is_favorite).map(Row::Model).collect();
                for row in &mut favorites {
                    if let Row::Model(model) = row {
                        model.star_on_hover = true;
                    }
                }
                favorites
            }
            Tab::Provider(id) => match entries(subject).find(|it| it.id() == id) {
                Some(entry) => of_provider(app, subject, entry, turned),
                None => Vec::new(),
            },
        }
    };
    let models = rows.iter_mut().filter_map(|row| match row {
        Row::Model(model) => Some(model),
        Row::Heading(_) => None,
    });
    models.take(9).enumerate().for_each(|(at, model)| model.jump = Some(at + 1));
    rows
}

fn entries<'a>(subject: &Subject<'a>) -> impl Iterator<Item = &'a Entry<'a>> {
    let subject = subject.clone();
    subject.catalog.entries.iter().filter(move |entry| subject.allows(entry))
}

/// The models of one account that can be picked.
fn models<'a>(subject: &Subject<'a>, entry: &'a Entry<'a>) -> Vec<ModelRow> {
    let is_listed = |it: &Model| {
        let is_alias = entry.driver() == "antigravity" && it.slug() == "antigravity-default";
        !is_alias && (entry.is_ready() || entry.enabled && it.is_unavailable)
    };
    let mark = Mark::of(&subject.catalog.entries, entry);
    let is_selected = |slug: &str| {
        let is_it = |instance: &str, model: &str| instance == entry.id() && model == slug;
        match subject.several {
            [] => subject.is_active(entry) && subject.shown.model == slug,
            several => several.iter().any(|it| is_it(&it.instance_id, &it.model)),
        }
    };
    subject
        .models(entry)
        .into_iter()
        .filter(is_listed)
        .map(|model| ModelRow {
            key: format!("model:{}:{}", entry.id(), model.slug()),
            instance: entry.id().to_owned(),
            slug: model.slug().to_owned(),
            name: model.short_name(entry.driver()),
            provider: entry.name.clone(),
            mark: mark.clone(),
            service: model.it.sub_provider.clone(),
            is_legacy: model.it.is_legacy,
            is_new: model.is_new(),
            is_unavailable: model.is_unavailable,
            is_favorite: subject.catalog.is_favorite(entry.id(), model.slug()),
            is_selected: is_selected(model.slug()),
            star_on_hover: false,
            jump: None,
        })
        .collect()
}

fn of_provider<'a>(
    app: &App,
    subject: &Subject<'a>,
    entry: &'a Entry<'a>,
    turned: &HashSet<String>,
) -> Vec<Row> {
    let mut all = models(subject, entry);
    all.sort_by_key(|it| !it.is_favorite);
    let is_open = |key: &str, starts_open: bool| starts_open != turned.contains(key);
    let services = entry.services();
    if !services.is_empty() {
        let is_known = |it: &ModelRow| {
            it.service.as_ref().is_some_and(|own| services.iter().any(|known| known.name == own))
        };
        let (mut grouped, loose): (Vec<_>, Vec<_>) = all.into_iter().partition(is_known);
        let mut rows: Vec<Row> = loose.into_iter().map(Row::Model).collect();
        for service in services {
            let of_service = |it: &mut ModelRow| it.service.as_deref() == Some(service.name);
            let own: Vec<_> = grouped.extract_if(.., of_service).collect();
            let key = format!("service:{}:{}", entry.id(), service.name);
            let is_open =
                service.unavailable.is_none() && is_open(&key, own.iter().any(|it| it.is_selected));
            let count = own.len();
            let counted = || {
                let text = if count == 1 { "{count} model" } else { "{count} models" };
                t(app, text, &[("count", count.into())])
            };
            rows.push(Row::Heading(Heading {
                key,
                title: service.name.to_owned(),
                detail: Some(service.unavailable.map_or_else(counted, str::to_owned)),
                is_open,
                is_unavailable: service.unavailable.is_some(),
            }));
            // The heading names the service already.
            let own = own.into_iter().filter(|_| is_open);
            rows.extend(own.map(|it| Row::Model(ModelRow { service: None, ..it })));
        }
        return rows;
    }
    let (older, current): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|it| it.is_legacy && !it.is_favorite);
    let mut rows: Vec<Row> = current.into_iter().map(Row::Model).collect();
    if !older.is_empty() {
        let key = format!("legacy:{}", entry.id());
        let is_open = is_open(&key, older.iter().any(|it| it.is_selected));
        if is_open {
            rows.extend(older.into_iter().map(Row::Model));
        }
        let title = t(app, if is_open { "Show less" } else { "Show more" }, &[]);
        rows.push(Row::Heading(Heading {
            key,
            title,
            detail: None,
            is_open,
            is_unavailable: false,
        }));
    }
    rows
}

fn search(subject: &Subject, query: &str) -> Vec<ModelRow> {
    let all = entries(subject)
        .flat_map(|entry| models(subject, entry).into_iter().map(move |model| (entry, model)));
    let mut found: Vec<(i32, ModelRow)> = all
        .filter_map(|(entry, model)| {
            let listed = subject.catalog.model(entry, &model.slug);
            let fields = Fields {
                name: listed.as_ref().map_or(&model.slug, |it| &it.it.name),
                short_name: &model.name,
                service: model.service.as_deref().unwrap_or_default(),
                driver: entry.driver(),
                provider: &entry.name,
                slug: &model.slug,
                is_favorite: model.is_favorite,
            };
            Some((score(query, &fields)?, model))
        })
        .collect();
    found.sort_by_key(|(score, model)| (*score, !model.is_favorite));
    found.into_iter().map(|(_, model)| model).collect()
}

/// The rows, or what to do when there are none.
pub fn list(
    app: &App,
    subject: &Subject,
    tab: &Tab,
    query: &str,
    rows: Rc<[Row]>,
    at: Option<String>,
) -> El {
    let setups = if query.is_empty() { setups(subject, tab, rows.is_empty()) } else { Vec::new() };
    let notices = setups.iter().map(|entry| setup(app, entry, setups.len() > 1));
    if rows.is_empty() {
        if setups.is_empty() {
            let is_favorites = *tab == Tab::Favorites && query.is_empty();
            let title = if is_favorites { "No favorites yet" } else { "No models found" };
            return Empty::new(t(app, title, &[])).compact().build(app);
        }
        return col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .gap(20.0)
            .padding(20.0)
            .children(notices);
    }
    let keys = rows.clone();
    let tall = rows.iter().filter(|it| matches!(it, Row::Heading(h) if h.detail.is_some())).count();
    let estimate = if tall * 2 > rows.len() { HEADING_PITCH } else { PITCH };
    let count = rows.len();
    let body = col().key("model-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        count,
        estimate,
        move |_: &App, at| keys[at].key().to_owned().into(),
        move |app: &App, index| {
            let is_at = at.as_deref() == Some(rows[index].key());
            match &rows[index] {
                Row::Model(it) => model_row(app, it, is_at),
                Row::Heading(it) => heading(app, it, is_at),
            }
        },
    );
    // A tab of its own scroller, so going back finds it where it was left.
    let tab = match tab {
        _ if !query.is_empty() => "search",
        Tab::Favorites => "favorites",
        Tab::Provider(id) => id.as_str(),
    };
    let scroller = col()
        .key(format!("model-list-{tab}"))
        .role("listbox")
        .label(t(app, "Models", &[]))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(6.0)
        .py(6.0)
        .scroll(ScrollSpec::default())
        .child(body);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(scroller)
        .children(notices.map(|it| el().w_full().padding(12.0).child(it)))
}

fn fill(app: &App, base: El, is_at: bool) -> El {
    let c = &app.colors;
    if is_at { base.fill(c.row_highlight) } else { base.hover_fill(c.row_highlight) }
}

fn model_row(app: &App, it: &ModelRow, is_at: bool) -> El {
    let c = &app.colors;
    let name = text(it.name.clone())
        .font(font::BODY)
        .color(c.text)
        .truncate()
        .shrink()
        .help_when_truncated(it.name.clone());
    let new = it.is_new.then(|| {
        el().px(3.0).h(13.0).radius(4.0).center().fill(c.accent.alpha(0.16)).child(
            text(t_in(app, "badge on a newly added model", "New", &[]).to_uppercase())
                .font(font::MICRO)
                .color(c.link),
        )
    });
    let label = row()
        .grow(1.0)
        .w(0.0)
        .gap(8.0)
        .items_center()
        .child(name)
        .children(it.is_selected.then(|| icon(Icon::Check, 14.0).color(c.text)))
        .children(it.service.as_ref().map(|service| {
            text(service.clone()).font(font::SMALL).color(c.text_faint).truncate().shrink()
        }))
        .children(new)
        .children(it.is_unavailable.then(|| {
            outline_badge(
                app,
                t_in(app, "badge on a model that cannot be selected", "Unavailable", &[]),
            )
        }));
    let shortcut = it.jump.and_then(|at| keys::label(app, &format!("modelPicker.jump.{at}")));
    let key = it.key.clone();
    let line = row()
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(4.0)
        .hover_group()
        .role("option")
        .label(format!("{}, {}", it.name, it.provider))
        .a11y_selected(it.is_selected)
        .child(it.mark.view(app, 16.0))
        .child(label)
        .child(star(app, it, is_at))
        .children(shortcut.map(|keys| {
            text(keys).font(font::TINY).color(c.text_faint).font_features([(*b"tnum", 1)])
        }))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let more = tx.mods().shift;
            picker::press(app, tx, &key, more)
        });
    el().w_full().h(PITCH).child(fill(app, line, is_at))
}

fn star(app: &App, it: &ModelRow, is_at: bool) -> El {
    let c = &app.colors;
    let is_on = it.is_favorite;
    let label = t(app, if is_on { "Remove from favorites" } else { "Add to favorites" }, &[]);
    let glyph = if is_on { filled_star(13.0) } else { icon(Icon::Star, 13.0) };
    let ink = if is_on { c.attention } else { c.text_muted };
    let (instance, slug) = (it.instance.clone(), it.slug.clone());
    let key = format!("favorite:{}", it.key);
    let button = row()
        .key(key.clone())
        .size(22.0, 22.0)
        .center()
        .radius(4.0)
        .hover_fill(c.row_hover)
        .help(label.clone())
        .label(label)
        .child(glyph.color(ink))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            picker::toggle_favorite(app, tx, &instance, &slug, !is_on);
        });
    if is_at || is_on && !it.star_on_hover {
        return button;
    }
    button.group_opacity(0.0, 1.0).group_focus_within(key)
}

fn heading(app: &App, it: &Heading, is_at: bool) -> El {
    let c = &app.colors;
    let key = it.key.clone();
    let title = row()
        .gap(8.0)
        .items_center()
        .child(text(it.title.clone()).font(font::BODY).color(c.text).truncate().shrink())
        .children(it.is_unavailable.then(|| {
            outline_badge(app, t_in(app, "backend cannot be used right now", "Unavailable", &[]))
        }));
    let detail = it.detail.as_ref().map(|detail| {
        text(detail.clone())
            .font(font::SMALL)
            .color(c.text_muted)
            .truncate()
            .help_when_truncated(detail.clone())
    });
    let is_service = it.detail.is_some();
    let words = col().grow(1.0).w(0.0).child(title).children(detail);
    let line = row()
        .w_full()
        .h(if is_service { HEADING_PITCH - 2.0 } else { 32.0 })
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(4.0)
        .child(words);
    let line = if it.is_unavailable {
        line.aria_disabled(true).opacity(0.64)
    } else {
        fill(app, line, is_at)
            .child(t3_ui::disclosure_chevron(app, it.is_open, 14.0))
            .expanded(it.is_open)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                let more = tx.mods().shift;
                picker::press(app, tx, &key, more)
            })
    };
    el().w_full().h(if is_service { HEADING_PITCH } else { PITCH }).child(line)
}

/// The accounts to set up before this tab has all its models.
fn setups<'a>(subject: &Subject<'a>, tab: &Tab, is_empty: bool) -> Vec<&'a Entry<'a>> {
    let is_shown = |entry: &&Entry| match tab {
        Tab::Favorites => is_empty,
        Tab::Provider(id) => entry.id() == id,
    };
    let subject = subject.clone();
    entries(&subject).filter(is_shown).filter(|entry| subject.needs_setup(entry)).collect()
}

fn setup(app: &App, entry: &Entry, is_one_of_many: bool) -> El {
    let c = &app.colors;
    let message = status_message(app, entry.it, &entry.name);
    let label = if is_one_of_many {
        t3_prefs::t!(app, "Set up {provider}", provider = entry.name.as_str())
    } else {
        t(app, "Open provider setup", &[])
    };
    let button = Button::new(label)
        .key(format!("setup:{}", entry.id()))
        .size(t3_ui::ButtonSize::Sm)
        .on_press(open_provider_settings);
    let message = text(message).font(font::ROW).color(c.text_muted).wrap();
    let words = if is_one_of_many {
        let name = if entry.is_default() { kind_label(entry.driver()) } else { entry.name.clone() };
        col().gap(2.0).child(text(name).font(font::ROW_MEDIUM).color(c.text)).child(message)
    } else {
        col().child(message.align(rune::Align::Center))
    };
    col().max_w(280.0).gap(10.0).items_center().child(words).child(button.build(app))
}

pub fn open_provider_settings(app: &mut App, tx: &mut Tx) {
    if let Some(key) = picker::open_key(app) {
        t3_ui::close(app, tx, &key);
    }
    app.emit(tx, intent::Navigate(Route::Settings("providers")));
}
