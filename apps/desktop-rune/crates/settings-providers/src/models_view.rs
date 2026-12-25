//! The model list of one instance: favourites, order, what the picker shows, and added models.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{El, GrowthSpec, Key, ScrollSpec, TextEdit, Tx, col, el, row, text};
use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::server::{self, ProviderModel, ServerProvider};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Toggle, font, icon, input, search_input,
};

use crate::custom_model::{self, Draft};
use crate::custom_model_view;
use crate::editor::section;
use crate::fields::error_line;
use crate::instances::{self, Row, Target};
use crate::models::{
    Group, Listed, Listing, Lists, abilities, set_custom, slug_problem, takes_custom,
};

/// The star of `t3_ui`, filled in.
static STAR: rune::Icon = rune::Icon::svg(
    "star-filled",
    r#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M12.7972 2.90494C13.2554 3.57043 13.9479 4.70769 14.6514 6.04507C15.1942 7.07701 15.4657 7.59298 15.8551 7.86959C16.2444 8.14621 16.812 8.2313 17.9472 8.40149C19.5204 8.63736 20.6806 8.89214 21.3467 9.05516C21.735 9.15017 21.9976 9.50036 21.9976 9.9001C21.9976 10.1262 21.9127 10.344 21.7606 10.5113C21.0637 11.2777 20.3487 12.0836 19.4701 12.961C18.605 13.8249 18.1724 14.2569 18.0253 14.7261C17.8781 15.1954 17.9834 15.7792 18.1939 16.9469C18.3735 17.9433 18.5569 19.1306 18.6921 20.4219C18.7528 21.0024 18.2921 21.5 17.7085 21.5C17.6522 21.5 17.5967 21.4962 17.542 21.4824C17.0502 21.3578 15.919 20.7845 14.1246 19.7243C13.0722 19.1025 12.5461 18.7917 11.9993 18.7917C11.4526 18.7917 10.9265 19.1026 9.87427 19.7244C8.08025 20.7845 6.94977 21.3578 6.45797 21.4824C6.40334 21.4962 6.34784 21.5 6.29148 21.5C5.70788 21.5 5.24716 21.0024 5.30793 20.4219C5.44314 19.1306 5.6265 17.9433 5.80612 16.9469C6.01661 15.7792 6.12186 15.1954 5.97471 14.7261C5.82756 14.2569 5.395 13.8249 4.52987 12.961C3.65132 12.0836 2.93633 11.2777 2.23944 10.5113C2.08729 10.344 2.00244 10.1262 2.00244 9.9001C2.00244 9.50036 2.265 9.15017 2.65328 9.05516C3.31945 8.89214 4.4796 8.63736 6.05284 8.40149C7.18801 8.2313 7.75559 8.14621 8.14498 7.86958C8.53437 7.59295 8.80577 7.07698 9.34859 6.04505C10.0521 4.70768 10.7445 3.57044 11.2026 2.90495C11.3825 2.64364 11.6827 2.5 11.9999 2.5C12.3171 2.5 12.6173 2.64364 12.7972 2.90494Z"/></svg>"#,
);

#[derive(Default)]
pub struct Models {
    lists: HashMap<Target, State>,
    spare: TextEdit,
}

impl Models {
    pub fn spare(&mut self) -> &mut TextEdit {
        self.spare = TextEdit::default();
        &mut self.spare
    }
}

#[derive(Default)]
struct State {
    filter: TextEdit,
    /// Models switched one by one stay where they were until the list is grouped again.
    held: HashMap<String, bool>,
    adding: Option<TextEdit>,
    problem: Option<String>,
    editing: Option<Draft>,
}

fn state<'a>(app: &'a mut App, target: &Target) -> &'a mut State {
    app.get_mut::<Models>().lists.entry(target.clone()).or_default()
}

/// Puts switched models back in their groups, as opening the page again does.
pub fn regroup(app: &mut App) {
    for state in app.get_mut::<Models>().lists.values_mut() {
        state.held.clear();
    }
}

pub fn draft<'a>(app: &'a mut App, target: &Target) -> &'a mut Draft {
    state(app, target).editing.get_or_insert_default()
}

pub fn close_editor(app: &mut App, tx: &mut Tx, target: &Target) {
    state(app, target).editing = None;
    tx.animated();
}

fn lists(app: &App, target: &Target) -> Option<Lists> {
    let row = instances::row(app, target)?;
    Some(Lists::of(app, target, &row, server::provider(app, &target.env, &target.id)))
}

fn listing(app: &App, target: &Target) -> Option<Listing> {
    let lists = lists(app, target)?;
    let none = State::default();
    let state = app.get::<Models>().lists.get(target).unwrap_or(&none);
    Some(Listing::new(&lists, &state.held, &state.filter.text))
}

fn patch(app: &mut App, tx: &mut Tx, target: &Target, change: Value) {
    if let Value::Object(change) = change {
        server::patch(app, tx, &target.env, change);
    }
}

fn hide(app: &mut App, tx: &mut Tx, target: &Target, slugs: &[&str], hidden: bool) {
    let change = |slug: &&str| json!({ "provider": *target.id, "model": slug, "hidden": hidden });
    let changes: Vec<Value> = slugs.iter().map(change).collect();
    patch(app, tx, target, json!({ "setModelsHidden": changes }));
}

/// Clearing a star also clears the older names it was saved under.
fn star(target: &Target, app: &App, slug: &str, on: bool) -> Value {
    let live = server::provider(app, &target.env, &target.id);
    let live = live.map_or(&[][..], |provider| &provider.models);
    let mut names = vec![slug];
    let saved = server::favorite_models(app, &target.env).iter().filter(|favorite| {
        !on && favorite.provider == *target.id
            && favorite.model != slug
            && crate::models::resolve(live, &favorite.model) == slug
    });
    names.extend(saved.map(|favorite| favorite.model.as_str()));
    let change = |name| json!({ "provider": *target.id, "model": name, "favorite": on });
    names.into_iter().map(change).collect()
}

fn set_order(target: &Target, order: &[String]) -> Value {
    json!({ "provider": *target.id, "modelOrder": order })
}

fn add(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(lists) = lists(app, target) else { return };
    let Some(typed) = state(app, target).adding.as_ref().map(|edit| edit.text.trim().to_owned())
    else {
        return;
    };
    let problem = slug_problem(app, &typed, &lists);
    if problem.is_some() {
        state(app, target).problem = problem;
        return;
    }
    let mut custom = lists.custom;
    custom.push(crate::models::Custom {
        slug: typed.clone(),
        name: typed.clone(),
        options: Vec::new(),
    });
    instances::edit(app, tx, target, |instance| set_custom(instance, &custom));
    let state = state(app, target);
    state.adding = None;
    state.problem = None;
    state.filter = TextEdit::default();
    tx.animated();
}

fn remove(app: &mut App, tx: &mut Tx, target: &Target, slug: &str) {
    let Some(mut lists) = lists(app, target) else { return };
    lists.custom.retain(|model| model.slug != slug);
    instances::edit(app, tx, target, |instance| set_custom(instance, &lists.custom));
    let mut change = Map::new();
    if lists.order.iter().any(|known| known == slug) {
        lists.order.retain(|known| known != slug);
        change.insert("setProviderModelOrder".into(), set_order(target, &lists.order));
    }
    if lists.favorites.iter().any(|known| known == slug) {
        change.insert("setModelFavorites".into(), star(target, app, slug, false));
    }
    if !change.is_empty() {
        patch(app, tx, target, change.into());
    }
    let state = state(app, target);
    if state.editing.as_ref().is_some_and(|draft| draft.slug == slug) {
        state.editing = None;
    }
}

pub fn save_draft(app: &mut App, tx: &mut Tx, target: &Target) {
    let none = State::default();
    let now = app.get::<Models>().lists.get(target).unwrap_or(&none);
    let Some(finished) = now.editing.as_ref().map(|draft| draft.finish(app)) else { return };
    let mut lists = lists(app, target).unwrap_or_default();
    let place = |slug: &str| lists.custom.iter().position(|model| model.slug == slug);
    let saved = finished.and_then(|model| match place(&model.slug) {
        Some(at) => Ok((at, model)),
        None => Err(t!(app, "This custom model no longer exists.")),
    });
    match saved {
        Err(problem) => state(app, target).editing.get_or_insert_default().error = Some(problem),
        Ok((at, model)) => {
            lists.custom[at] = model;
            instances::edit(app, tx, target, |instance| set_custom(instance, &lists.custom));
            close_editor(app, tx, target);
        }
    }
}

pub fn view(app: &App, target: &Target, row_now: &Row, provider: Option<&ServerProvider>) -> El {
    let none = State::default();
    let now = app.get::<Models>().lists.get(target).unwrap_or(&none);
    let lists = Lists::of(app, target, row_now, provider);
    let listing = Listing::new(&lists, &now.held, &now.filter.text);
    let takes_custom = takes_custom(row_now.driver());
    let body = col()
        .key(target.key("models"))
        .w_full()
        .px(20.0)
        .py(12.0)
        .gap(8.0)
        .child(toolbar(app, target, now, &lists, &listing, takes_custom))
        .child(list(app, target, row_now.driver(), listing, &lists))
        .children(takes_custom.then(|| adding(app, target, now, row_now.driver())).flatten());
    let note = text(t!(app, "Model preferences and custom models are saved on the selected environment and shared across connected devices."))
        .font(font::SMALL)
        .color(app.colors.text_muted)
        .wrap();
    let note = col().w_full().px(20.0).py(10.0).child(note);
    section(app, None, &t!(app, "Models"), None, vec![note, body])
}

fn toolbar(
    app: &App,
    target: &Target,
    now: &State,
    lists: &Lists,
    listing: &Listing,
    takes_custom: bool,
) -> El {
    let filter = listing.filterable.then(|| {
        let (to, clear) = (target.clone(), target.clone());
        let is_empty = now.filter.text.is_empty();
        let field = search_input(&now.filter, t!(app, "Filter models"), FieldSize::Sm)
            .on_edit(move |app: &mut App| &mut state(app, &to).filter)
            .on_key(move |app: &mut App, key, _: &mut Tx| {
                let clears = key.key == Key::Escape && !is_empty;
                if clears {
                    state(app, &clear).filter = TextEdit::default();
                }
                clears
            })
            .build(&app.kit)
            .key(target.key("models-filter"));
        el().w(224.0).child(field)
    });
    let built_in: Vec<String> =
        lists.models.iter().filter(|m| !m.is_custom).map(|m| m.slug.clone()).collect();
    let all_hidden = built_in.iter().all(|slug| lists.hidden.contains(slug));
    let all = (!built_in.is_empty()).then(|| {
        let to = target.clone();
        let label = if all_hidden { t!(app, "Enable all") } else { t!(app, "Disable all") };
        Button::new(label)
            .key(target.key("models-all"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .on_press(move |app, tx| {
                state(app, &to).held.clear();
                let slugs: Vec<&str> = built_in.iter().map(String::as_str).collect();
                hide(app, tx, &to, &slugs, !all_hidden);
            })
            .build(app)
    });
    let counts = text(counts(app, lists, listing)).font(font::SMALL).color(app.colors.text_muted);
    let add = (takes_custom && now.adding.is_none()).then(|| {
        let to = target.clone();
        Button::new(t!(app, "Add custom model"))
            .key(target.key("models-add"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .lead(Icon::Plus)
            .on_press(move |app, tx| {
                state(app, &to).adding = Some(TextEdit::default());
                tx.focus(to.key("model-new"), true);
            })
            .build(app)
    });
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .children(filter)
        .children(all)
        .child(counts)
        .child(el().grow(1.0))
        .children(add)
}

/// "40 models · 3 favorites · 28 hidden"
fn counts(app: &App, lists: &Lists, listing: &Listing) -> String {
    let words = "{count, plural, one {{count} model} other {{count} models}}";
    let mut parts = vec![t!(app, words, count = lists.models.len())];
    let favorites = listing.count(Group::Favorite);
    if favorites > 0 {
        let words = "{count, plural, one {{count} favorite} other {{count} favorites}}";
        parts.push(t!(app, words, count = favorites));
    }
    if listing.hidden() > 0 {
        let words = "{count, plural, other {{count} hidden}}";
        parts.push(t!(app, words, count = listing.hidden()));
    }
    parts.join(" · ")
}

const ROW: f32 = 28.0;
const LIST: f32 = 336.0;

fn list(app: &App, target: &Target, driver: &str, listing: Listing, lists: &Lists) -> El {
    let c = &app.colors;
    if listing.shown.is_empty() {
        let words = if listing.filtering {
            t!(app, "No models match.")
        } else {
            t!(app, "No models reported for this provider yet.")
        };
        return el().py(6.0).child(text(words).font(font::SMALL).color(c.text_muted));
    }
    let listing = Rc::new(listing);
    let built_in: Vec<ProviderModel> =
        lists.models.iter().filter(|model| !model.is_custom).cloned().collect();
    let (keyed, to, driver) = (listing.clone(), target.clone(), driver.to_owned());
    let count = listing.shown.len();
    let rows =
        col().key(target.key("model-rows")).w_full().growth(GrowthSpec::default()).virtual_rows(
            count,
            ROW,
            move |_: &App, index| {
                let row = keyed.shown.get(index).map(|&at| keyed.rows[at].model.slug.clone());
                row.unwrap_or_default().into()
            },
            move |app: &App, index| entry(app, &to, &driver, &listing, index, &built_in),
        );
    col()
        .key(target.key("model-list"))
        .w_full()
        .max_h(LIST)
        .scroll(ScrollSpec::default())
        .child(rows)
}

/// A row, under the name of its group where that starts, and over its editor when that is open.
fn entry(
    app: &App,
    target: &Target,
    driver: &str,
    listing: &Listing,
    index: usize,
    built_in: &[ProviderModel],
) -> El {
    let Some(&at) = listing.shown.get(index) else { return el() };
    let listed = &listing.rows[at];
    let before = index.checked_sub(1).map(|index| listing.rows[listing.shown[index]].group);
    let has_favorites = listing.count(Group::Favorite) > 0;
    let title = match listed.group {
        _ if before == Some(listed.group) => None,
        Group::Favorite => Some(t!(app, "Favorites")),
        Group::Visible => {
            has_favorites.then(|| t_in(app, "group of all visible models", "All", &[]))
        }
        Group::Hidden => Some(t!(app, "Hidden from picker")),
    };
    let title = title.map(|title| {
        let top = if index == 0 { 4.0 } else { 20.0 };
        let title = text(title).font(font::TINY).color(app.colors.text_muted);
        el().w_full().pt(top).pb(6.0).child(title)
    });
    let editing = app.get::<Models>().lists.get(target).and_then(|state| state.editing.as_ref());
    let editor = editing.filter(|draft| listed.model.is_custom && draft.slug == listed.model.slug);
    let editor = editor.map(|draft| {
        let built_in: Vec<&ProviderModel> = built_in.iter().collect();
        custom_model_view::view(app, target, driver, draft, &built_in)
    });
    let is_editing = editor.is_some();
    col()
        .w_full()
        .children(title)
        .child(line(app, target, listing, at, listed, is_editing))
        .children(editor)
}

fn line(
    app: &App,
    target: &Target,
    listing: &Listing,
    at: usize,
    listed: &Listed,
    is_editing: bool,
) -> El {
    let c = &app.colors;
    let model = &listed.model;
    let is_favorite = listed.group == Group::Favorite;
    let (star_label, star_tip) = if is_favorite {
        ("Remove {name} from favorites", t!(app, "Remove from favorites"))
    } else {
        ("Add {name} to favorites", t!(app, "Add to favorites"))
    };
    let tool = |mark: Icon, part: &str, label: String, tip: String| {
        Button::icon(mark, label)
            .key(target.key(&format!("model-{}-{part}", model.slug)))
            .size(ButtonSize::Micro)
            .kind(ButtonKind::GhostMuted)
            .tooltip(tip)
    };
    let (to, slug) = (target.clone(), model.slug.clone());
    let star_color = if is_favorite { c.attention } else { c.text_muted };
    let glyph =
        if is_favorite { rune::icon(&STAR, 12.0).a11y_hidden() } else { icon(Icon::Star, 12.0) };
    let favorite = tool(Icon::Star, "star", t!(app, star_label, name = &model.name), star_tip)
        .lead_el(glyph.color(star_color))
        .on_press(move |app, tx| {
            let change = json!({ "setModelFavorites": star(&to, app, &slug, !is_favorite) });
            patch(app, tx, &to, change);
        });

    let named = model.name != model.slug;
    let tip = if named { format!("{}\n{}", model.name, model.slug) } else { model.name.clone() };
    let color = if listed.hidden { c.text_muted } else { c.text };
    let names = row()
        .grow(1.0)
        .w(0.0)
        .gap(8.0)
        .items_center()
        .help(tip)
        .child(text(model.name.as_str()).font(font::SMALL).color(color).truncate().shrink())
        .children(named.then(|| {
            text(model.slug.as_str()).font(font::MONO).color(c.text_faint).truncate().shrink()
        }))
        .children(model.is_custom.then(|| {
            let words = t_in(app, "badge, user-added model", "custom", &[]);
            text(words).font(font::TINY).color(c.text_faint)
        }));
    let abilities = abilities(app, model, listing.names_missing_reasoning).join(" · ");
    let abilities =
        (!abilities.is_empty()).then(|| text(abilities).font(font::TINY).color(c.text_faint));

    let mut tools = row().gap(2.0).items_center().justify_end();
    if !listed.hidden && !listing.filtering {
        let step = |mark, part, label: &str, tip, by: isize| {
            let to = target.clone();
            tool(mark, part, t!(app, label, name = &model.name), tip)
                .disabled(!listing.can_move(at, by))
                .on_press(move |app, tx| move_model(app, tx, &to, at, by))
                .build(app)
        };
        tools = tools
            .child(step(Icon::ArrowUp, "up", "Move {name} up", t!(app, "Move up"), -1))
            .child(step(Icon::ArrowDown, "down", "Move {name} down", t!(app, "Move down"), 1));
    }
    if model.is_custom {
        let (to, slug) = (target.clone(), model.slug.clone());
        let label = t!(app, "Edit {name}", name = &model.slug);
        let edit = tool(Icon::Pencil, "edit", label, t!(app, "Edit name and options"))
            .pressed(is_editing)
            .on_press(move |app, tx| {
                let model = lists(app, &to).and_then(|lists| {
                    lists.custom.into_iter().find(|model| model.slug == slug && !is_editing)
                });
                state(app, &to).editing = model.as_ref().map(Draft::of);
                tx.animated();
            });
        let (to, slug) = (target.clone(), model.slug.clone());
        let label = t!(app, "Remove {name}", name = &model.slug);
        let take = tool(Icon::X, "remove", label, t!(app, "Remove custom model"))
            .on_press(move |app, tx| remove(app, tx, &to, &slug));
        tools = tools.child(edit.build(app)).child(take.build(app));
    }
    let tip = if model.is_custom {
        t!(app, "Custom models are always shown in the picker")
    } else if listed.hidden {
        t!(app, "Hidden from picker")
    } else {
        t!(app, "Shown in picker")
    };
    let (to, slug, was_hidden) = (target.clone(), model.slug.clone(), listed.hidden);
    let label = t!(app, "Show {name} in the model picker", name = &model.name);
    let key = target.key(&format!("model-{}-shown", model.slug));
    let shown = Toggle::new(key, label, !listed.hidden)
        .hide_label()
        .disabled(model.is_custom)
        .on_change(move |app, on, tx| {
            state(app, &to).held.entry(slug.clone()).or_insert(was_hidden);
            hide(app, tx, &to, &[&slug], !on);
        });
    row()
        .key(target.key(&format!("model-{}", model.slug)))
        .w_full()
        .h(ROW)
        .px(4.0)
        .gap(8.0)
        .radius(6.0)
        .items_center()
        .hover_fill(c.row_hover)
        .opacity(if listed.hidden { 0.5 } else { 1.0 })
        .child(favorite.build(app))
        .child(names)
        .children(abilities)
        .child(tools)
        .child(el().help(tip).child(shown.switch(app)))
}

fn move_model(app: &mut App, tx: &mut Tx, target: &Target, at: usize, by: isize) {
    let Some(order) = listing(app, target).and_then(|listing| listing.moved(at, by)) else {
        return;
    };
    patch(app, tx, target, json!({ "setProviderModelOrder": set_order(target, &order) }));
    tx.animated();
}

fn adding(app: &App, target: &Target, now: &State, driver: &str) -> Option<El> {
    let edit = now.adding.as_ref()?;
    let (to, on_return, on_escape) = (target.clone(), target.clone(), target.clone());
    let cancel = |app: &mut App, tx: &mut Tx, target: &Target| {
        let state = state(app, target);
        state.adding = None;
        state.problem = None;
        tx.animated();
    };
    let field = input(edit, t!(app, "Model ID"), FieldSize::Sm)
        .placeholder(custom_model::placeholder(driver))
        .invalid(now.problem.is_some())
        .on_edit(move |app: &mut App| state(app, &to).adding.get_or_insert_default())
        .on_submit(move |app: &mut App, tx: &mut Tx| add(app, tx, &on_return))
        .on_key(move |app: &mut App, key, tx: &mut Tx| {
            let leaves = key.key == Key::Escape;
            if leaves {
                cancel(app, tx, &on_escape);
            }
            leaves
        })
        .build(&app.kit)
        .key(target.key("model-new"));
    let to = target.clone();
    let save = Button::new(t_in(app, "verb, adds a custom model", "Add", &[]))
        .key(target.key("model-new-add"))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::Outline)
        .on_press(move |app, tx| add(app, tx, &to));
    let to = target.clone();
    let leave = Button::new(t!(app, "Cancel"))
        .key(target.key("model-new-cancel"))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::Ghost)
        .on_press(move |app, tx| cancel(app, tx, &to));
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0).w(0.0).child(field))
        .child(save.build(app))
        .child(leave.build(app));
    let problem = now.problem.clone().map(|problem| error_line(app, problem));
    Some(col().w_full().gap(6.0).child(line).children(problem))
}
