//! The menu that narrows the sidebar to some projects or environments.

use rune::{Color, El, Key, KeyEvent, PointerPress, ScrollSpec, TextEdit, Tx, col, el, row, text};
use serde_json::json;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{keys, server, t, ui_state};
use t3_store::{ProjectChange, quiet, update_project};
use t3_ui::{
    Button, ButtonSize, FieldSize, Icon, Popover, Toggle, close, disclosure_chevron, font, icon,
    is_open, machine_icon, motion, open, search_input,
};

use crate::groups::ProjectGroup;
use crate::scope::{self, EnvironmentName, Scope};

const MENU: &str = "sidebar-scope";
const BUTTON: &str = "sidebar-scope-button";
const FIELD: &str = "sidebar-scope-search";

#[derive(Default)]
struct Menu {
    search: TextEdit,
    /// Group keys as they stood when it opened, so pinning one does not move it under the pointer.
    order: Vec<String>,
    /// The highlighted row, and the search it was chosen under. Another search starts at the top.
    at: (String, usize),
    environments: bool,
}

impl Menu {
    fn at(&self, count: usize) -> usize {
        let at = if self.at.0 == self.search.text { self.at.1 } else { 0 };
        at.min(count.saturating_sub(1))
    }

    fn move_to(&mut self, row: usize) {
        self.at = (self.search.text.clone(), row);
    }
}

pub fn register(app: &mut App) {
    app.insert(Menu::default());
}

/// The icon of a project's main checkout, else of the first other one that has one.
pub fn group_icon(app: &App, group: &ProjectGroup, size: f32) -> El {
    let checkouts = group.members.iter().map(|member| (&member.environment, &*member.project));
    t3_images::group(app, &group.title, checkouts, size)
}

#[derive(Clone, PartialEq)]
enum Item {
    Add,
    All,
    Group(String),
}

fn items(app: &App, scope: &Scope) -> Vec<Item> {
    let menu = app.get::<Menu>();
    let query = menu.search.text.trim().to_lowercase();
    let named = |key: &&String| {
        scope.groups.iter().any(|g| g.key == **key && g.title.to_lowercase().contains(&query))
    };
    let groups = menu.order.iter().filter(named).cloned().map(Item::Group);
    let fixed = if query.is_empty() { vec![Item::Add, Item::All] } else { Vec::new() };
    fixed.into_iter().chain(groups).collect()
}

fn show(app: &mut App, tx: &mut Tx) {
    if is_open(app, MENU) {
        return close(app, tx, MENU);
    }
    let scope = scope::scope(app);
    // Projects found only on hidden environments cannot be shown, so they are not offered.
    let reachable = |g: &&ProjectGroup| {
        g.members.iter().any(|m| !scope.hidden_environments.contains(&m.environment))
    };
    let order: Vec<String> = scope.pickable().filter(reachable).map(|g| g.key.clone()).collect();
    let chosen = scope.selected.first().and_then(|key| order.iter().position(|k| k == key));
    app.insert(Menu {
        search: TextEdit::new(""),
        at: (String::new(), chosen.map_or(1, |at| at + 2)),
        order,
        environments: !scope.hidden_environments.is_empty(),
    });
    open(app, tx, MENU);
    tx.focus(FIELD, false);
}

/// `None` while there is nothing to choose between.
pub fn button(app: &App) -> Option<El> {
    let c = &app.colors;
    let scope = scope::scope(app);
    if scope.groups.is_empty() && scope.hidden_environments.is_empty() {
        return None;
    }
    let environments = scope::environments(app);
    let hidden = |e: &&EnvironmentName| scope.hidden_environments.contains(&e.id);
    let filtered = environments.iter().any(|e| hidden(&e));
    let selected: Vec<&ProjectGroup> = scope.selected_groups().collect();

    let mut label = t(app, "Projects", &[]);
    if !selected.is_empty() {
        let names: Vec<&str> = selected.iter().map(|group| group.title.as_str()).collect();
        label = t(app, "Projects: {projects}", &[("projects", names.join(", ").into())]);
    }
    if filtered {
        let environments = environments_label(app, &environments, &scope.hidden_environments);
        label = format!("{label} · {environments}");
    }
    let mark = match selected[..] {
        [] => icon(Icon::ListFilter, 16.0).color(c.text_muted).group_color(c.text),
        [one] => group_icon(app, one, 16.0),
        [first, second, ..] => {
            let both = [first, second].map(|group| group_icon(app, group, 12.0));
            row().gap(2.0).children(both)
        }
    };
    let dot = filtered.then(|| {
        el().absolute(18.0, 4.0)
            .size(6.0, 6.0)
            .radius(3.0)
            .fill(c.attention)
            .outline(2.0, 0.0, c.canvas)
    });
    let on = is_open(app, MENU);
    let button = row()
        .key(BUTTON)
        .size(28.0, 28.0)
        .center()
        .radius(6.0)
        .fill(if on { c.row_highlight } else { Color::TRANSPARENT })
        .hover_fill(c.row_highlight)
        .hover_group()
        .role("button")
        .label(label.clone())
        .help(label)
        .expanded(on)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(show)
        .child(mark)
        .children(dot);
    Popover::new(MENU).label(t(app, "Projects", &[])).padding(0.0).width(288.0).build_beside(
        app,
        BUTTON,
        || content(app, &scope, &environments),
    );
    Some(button)
}

fn content(app: &App, scope: &Scope, environments: &[EnvironmentName]) -> El {
    let c = &app.colors;
    let menu = app.get::<Menu>();
    let items = items(app, scope);
    let field = search_input(&menu.search, t(app, "Search projects...", &[]), FieldSize::Md)
        .label(t(app, "Search projects", &[]))
        .plain()
        .autofocus()
        .on_edit(|app: &mut App| &mut app.get_mut::<Menu>().search)
        .on_key_preview(on_key)
        .build(&app.kit)
        .key(FIELD);
    let list = if items.is_empty() {
        let none = t(app, "No matching projects.", &[]);
        row().w_full().h(64.0).center().child(text(none).font(font::ROW).color(c.text_muted))
    } else {
        let at = menu.at(items.len());
        let rows = items
            .iter()
            .enumerate()
            .map(|(index, item)| line(app, scope, environments, item, index, index == at));
        col()
            .w_full()
            .key("sidebar-scope-list")
            .max_h(320.0)
            .padding(4.0)
            .role("listbox")
            .label(t(app, "Projects", &[]))
            .scroll(ScrollSpec::default())
            .children(rows)
    };
    let filter = environments.len() > 1 || !scope.hidden_environments.is_empty();
    col()
        .w_full()
        .child(
            row()
                .w_full()
                .px(4.0)
                .py(2.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
                .child(field.w_full()),
        )
        .child(list)
        .children(filter.then(|| environment_filter(app, scope, environments)))
}

fn line(
    app: &App,
    scope: &Scope,
    environments: &[EnvironmentName],
    item: &Item,
    index: usize,
    at: bool,
) -> El {
    let c = &app.colors;
    let group = match item {
        Item::Group(key) => scope.groups.iter().find(|group| group.key == *key),
        _ => None,
    };
    let (mark, label, on) = match (item, group) {
        (Item::Add, _) => {
            (icon(Icon::FolderPlus, 16.0).color(c.text_muted), t(app, "Add project", &[]), false)
        }
        (_, Some(group)) => {
            (group_icon(app, group, 16.0), group.title.clone(), scope.selected.contains(&group.key))
        }
        _ => {
            let mark = icon(Icon::Folder, 16.0).color(c.text_muted);
            (mark, t(app, "All projects", &[]), scope.selected.is_empty())
        }
    };
    let check = on.then(|| {
        el().key("check")
            .absolute(8.0, 8.0)
            .size(11.0, 11.0)
            .radius(5.5)
            .center()
            .fill(c.accent)
            .outline(1.5, 0.0, c.overlay)
            .transition(motion::pop())
            .child(icon(Icon::Check, 8.0).color(Color::WHITE))
    });
    let press = item.clone();
    let mut line = row()
        .key(line_key(item))
        .w_full()
        .h(32.0)
        .pl(8.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover_group()
        .role("option")
        .label(label.clone())
        .a11y_selected(on)
        .on_hover_change(move |app: &mut App, over, _: &mut Tx| {
            if over {
                app.get_mut::<Menu>().move_to(index);
            }
        })
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let several = tx.mods().shift;
            choose(app, tx, &press, several);
        })
        .child(el().size(16.0, 16.0).child(mark).children(check))
        .child(text(label).font(font::ROW).color(c.text).truncate().shrink());
    if at {
        line = line.fill(c.row_highlight);
    }
    let Some(group) = group else { return line };
    let settings = group.clone();
    line.children(environment_mark(app, group, environments))
        .child(el().grow(1.0))
        .child(actions(app, group, at))
        .on_secondary_press(move |app: &mut App, _: PointerPress, tx: &mut Tx| {
            open_settings(app, tx, &settings);
        })
}

fn line_key(item: &Item) -> String {
    match item {
        Item::Add => "scope-add".into(),
        Item::All => "scope-all".into(),
        Item::Group(key) => format!("scope-{key}"),
    }
}

/// Pin and settings. The pin stays in view while the project is pinned.
fn actions(app: &App, group: &ProjectGroup, at: bool) -> El {
    let hint = |source: &str| t(app, source, &[("project", group.title.as_str().into())]);
    let (pin_icon, pin_label) = if group.pinned {
        (Icon::PinOff, hint("Unpin {project}"))
    } else {
        (Icon::Pin, hint("Pin {project}"))
    };
    let (to_pin, to_open) = (group.clone(), group.clone());
    let mut pin = Button::icon(if at { pin_icon } else { Icon::Pin }, pin_label)
        .key(format!("scope-pin-{}", group.key))
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| toggle_pin(app, tx, &to_pin));
    if let Some(keys) = crate::keys(app, "thread.pin") {
        pin = pin.shortcut(keys);
    }
    let settings = Button::icon(Icon::Settings, hint("Project settings for {project}"))
        .key(format!("scope-settings-{}", group.key))
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| open_settings(app, tx, &to_open));
    let shown = |button: El, always: bool| {
        button.keyboard_focus_only().opacity(if at || always { 1.0 } else { 0.0 })
    };
    row().child(shown(pin.build(app), group.pinned)).child(shown(settings.build(app), false))
}

/// Which other machines a project is on. Nothing for one that is only on this machine.
fn environment_mark(app: &App, group: &ProjectGroup, all: &[EnvironmentName]) -> Option<El> {
    if all.len() < 2 {
        return None;
    }
    let primary = server::primary_environment(app);
    let is_primary = |id: &EnvironmentId| Some(id) == primary.as_ref();
    let elsewhere: Vec<&EnvironmentName> = all
        .iter()
        .filter(|e| !is_primary(&e.id) && group.members.iter().any(|m| m.environment == e.id))
        .collect();
    let first = elsewhere.first()?;
    let here = group.members.iter().any(|m| is_primary(&m.environment));
    let labels: Vec<&str> = elsewhere.iter().map(|e| e.label.as_str()).collect();
    let source = if here { "Also on {labels}" } else { "On {labels}" };
    let label = t(app, source, &[("labels", labels.join(", ").into())]);
    Some(
        el().child(
            machine_icon(app, &machine_kind(app, &first.id), 14.0).color(app.colors.text_faint),
        )
        .label(label.clone())
        .help(label),
    )
}

fn machine_kind(app: &App, environment: &str) -> String {
    let known = server::config(app, environment)
        .and_then(|config| config.get("environment")?["platform"]["machine"].as_str());
    known.unwrap_or("server").to_owned()
}

fn environments_label(app: &App, all: &[EnvironmentName], hidden: &[EnvironmentId]) -> String {
    let shown: Vec<&EnvironmentName> = all.iter().filter(|e| !hidden.contains(&e.id)).collect();
    match shown[..] {
        _ if shown.len() == all.len() => t(app, "All environments", &[]),
        [] => t(app, "No environments", &[]),
        [one] => one.label.clone(),
        _ => {
            let source = "{count, plural, one {{count} environment} other {{count} environments}}";
            t(app, source, &[("count", (shown.len() as i64).into())])
        }
    }
}

fn environment_filter(app: &App, scope: &Scope, all: &[EnvironmentName]) -> El {
    let c = &app.colors;
    let hidden = &scope.hidden_environments;
    let open = app.get::<Menu>().environments;
    let label = environments_label(app, all, hidden);
    let head = row()
        .key("sidebar-environments")
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover_fill(c.row_highlight)
        .role("button")
        .label(label.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let menu = app.get_mut::<Menu>();
            menu.environments = !menu.environments;
            tx.animated();
        })
        .child(icon(Icon::Server, 16.0).color(c.text_muted))
        .child(text(label).font(font::ROW).color(c.text).truncate().grow(1.0).w(0.0))
        .child(disclosure_chevron(app, open, 14.0));

    let shown = all.iter().filter(|e| !hidden.contains(&e.id)).count();
    let every: Vec<EnvironmentId> = all.iter().map(|e| e.id.clone()).collect();
    let everything = t(app, "All environments", &[]);
    let all_line = check_line(app, "all", everything, shown == all.len(), shown > 0, None, {
        move |app, on, tx| {
            let hidden = if on { Vec::new() } else { every.clone() };
            scope::set_environments_hidden(app, tx, hidden);
        }
    });
    let primary = server::primary_environment(app);
    let lines = all.iter().map(|environment| {
        let on = !hidden.contains(&environment.id);
        let mark = machine_icon(app, &machine_kind(app, &environment.id), 14.0).color(c.text_muted);
        let (id, before) = (environment.id.clone(), hidden.clone());
        let line = check_line(
            app,
            &environment.id,
            environment.label.clone(),
            on,
            false,
            Some(mark),
            move |app, on, tx| {
                let mut hidden = before.clone();
                hidden.retain(|known| *known != id);
                if !on {
                    hidden.push(id.clone());
                }
                scope::set_environments_hidden(app, tx, hidden);
            },
        );
        let here = (primary.as_ref() == Some(&environment.id))
            .then(|| text(t(app, "This machine", &[])).font(font::SMALL).color(c.text_faint));
        line.children(here)
    });
    let list = col()
        .key("sidebar-environment-list")
        .w_full()
        .max_h(224.0)
        .role("group")
        .label(t(app, "Filter environments", &[]))
        .scroll(ScrollSpec::default())
        .child(all_line)
        .children(lines);
    col()
        .w_full()
        .padding(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .child(head)
        .child(motion::expand("sidebar-environments-open", open, list))
}

/// A checkbox whose whole line can be pressed.
fn check_line(
    app: &App,
    id: &str,
    label: String,
    on: bool,
    some: bool,
    mark: Option<El>,
    change: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let change = std::rc::Rc::new(change);
    let whole = change.clone();
    let check = Toggle::new(format!("environment-{id}"), label.clone(), on)
        .mixed(some && !on)
        .hide_label()
        .on_change(move |app, on, tx| change(app, on, tx))
        .checkbox(app);
    row()
        .key(format!("environment-line-{id}"))
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover_fill(c.row_highlight)
        .on_press(move |app: &mut App, tx: &mut Tx| whole(app, !on, tx))
        .child(check)
        .children(mark)
        .child(text(label).font(font::ROW).color(c.text).truncate().grow(1.0).w(0.0))
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let scope = scope::scope(app);
    let items = items(app, &scope);
    let at = app.get::<Menu>().at(items.len());
    let group = match items.get(at) {
        Some(Item::Group(key)) => scope.groups.iter().find(|group| group.key == *key),
        _ => None,
    };
    if let Some(group) = group
        && keys::command_for(app, event, tx).as_deref() == Some("thread.pin")
    {
        toggle_pin(app, tx, group);
        return true;
    }
    match event.key {
        Key::Up | Key::Down if !items.is_empty() => {
            let count = items.len();
            let next = if event.key == Key::Down { at + 1 } else { at + count - 1 } % count;
            app.get_mut::<Menu>().move_to(next);
            tx.scroll_into_view(line_key(&items[next]));
            true
        }
        Key::Enter if !items.is_empty() => {
            choose(app, tx, &items[at], event.mods.shift);
            true
        }
        Key::Function(10) if event.mods.shift && group.is_some() => {
            group.inspect(|group| open_settings(app, tx, group));
            true
        }
        _ => false,
    }
}

/// Shift adds to what is chosen and keeps the menu open.
fn choose(app: &mut App, tx: &mut Tx, item: &Item, several: bool) {
    match item {
        Item::Group(key) if several => return scope::toggle_scope(app, tx, key),
        Item::Group(key) => scope::set_scope(app, tx, vec![key.clone()]),
        Item::All => scope::clear_scope(app, tx),
        Item::Add => {}
    }
    close(app, tx, MENU);
    // The palette adds projects; its own command opens it at that step.
    if *item == Item::Add && !app.run_command("project.add", tx) {
        app.run_command("commandPalette.toggle", tx);
    }
}

/// Pins every checkout together, so they agree.
fn toggle_pin(app: &mut App, tx: &mut Tx, group: &ProjectGroup) {
    let change = ProjectChange { pinned: Some(!group.pinned), ..ProjectChange::default() };
    for member in &group.members {
        update_project(app, tx, &member.environment, &member.project.id, &change, quiet);
    }
}

/// The projects page reads which project to open on from this key.
fn open_settings(app: &mut App, tx: &mut Tx, group: &ProjectGroup) {
    let member = group.representative();
    let project = json!({ "environment": &*member.environment, "project": &*member.project.id });
    ui_state::set(app, "settings.project", &project);
    close(app, tx, MENU);
    app.emit(tx, Navigate(Route::Settings("projects")));
}
