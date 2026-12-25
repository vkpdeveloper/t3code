//! "Applying settings for this project on that environment", with a menu for each part.

use rune::{El, Tx, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, t_in};
use t3_sidebar_chrome as chrome;
use t3_ui::{Button, ButtonKind, ButtonSize, ComboboxOption, Icon, SearchSelect, font, icon};

use crate::scope::{self, Selection};
use crate::sections;

/// The sentence above a page, or nothing when there is only one possible target.
pub fn sentence(app: &App, section: &str) -> Option<El> {
    let c = &app.colors;
    let environments = chrome::environments(app);
    let single = sections::is_single_environment(section);
    let groups = scope::projects(app);
    let chosen = scope::selection(app);
    if environments.len() < 2 && groups.is_empty() && *chosen == Selection::default() {
        return None;
    }
    let checkout = checkout_menu(app);
    let on = single || chosen.environment.is_some() || chosen.checkout.is_some();
    // Without spaces, as the catalog has it: each piece is its own element there.
    let words = match (on, checkout.is_some()) {
        (true, true) => "Applying settings for{project}on{environment}in{checkout}",
        (true, false) => "Applying settings for{project}on{environment}",
        (false, true) => "Applying settings for{project}across{environment}in{checkout}",
        (false, false) => "Applying settings for{project}across{environment}",
    };
    // The menus go where the language puts their names.
    let marks = [
        ("project", "\u{1}".into()),
        ("environment", "\u{2}".into()),
        ("checkout", "\u{3}".into()),
    ];
    let context = "settings scope sentence; each variable is a menu";
    let words = t_in(app, context, words, &marks[..if checkout.is_some() { 3 } else { 2 }]);
    let mut menus = [Some(project_menu(app)), Some(environment_menu(app, single)), checkout];
    let mut line = row().w_full().px(16.0).gap(8.0).flex_wrap().items_center();
    for part in words.split_inclusive(['\u{1}', '\u{2}', '\u{3}']) {
        let said = part.trim_end_matches(['\u{1}', '\u{2}', '\u{3}']);
        let menu = part[said.len()..].bytes().next().map(|mark| usize::from(mark) - 1);
        let said = said.trim();
        let said =
            (!said.is_empty()).then(|| text(said.to_owned()).font(font::BODY).color(c.text_muted));
        // A menu wraps to the next line with the words before it.
        let piece = row().gap(8.0).items_center().children(said);
        line = line.child(piece.children(menu.and_then(|at| menus[at].take())));
    }
    Some(line)
}

fn trigger(app: &App, key: &str, mark: El, label: &str) -> El {
    Button::new(label)
        .key(format!("{key}-trigger"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .lead_el(mark)
        .chevron()
        .build(app)
        .max_w(288.0)
}

fn menu(
    app: &App,
    key: &str,
    name: String,
    trigger: El,
    options: Vec<ComboboxOption>,
) -> SearchSelect {
    SearchSelect::new(key, name.clone())
        .options(options)
        .search_placeholder(name)
        .empty(t(app, "No matches found.", &[]))
        .list_width(288.0)
        .trigger(trigger)
}

fn project_menu(app: &App) -> El {
    let chosen = scope::selection(app);
    let groups = scope::projects(app);
    let all = t(app, "All projects", &[]);
    let current = groups.iter().find(|group| Some(&group.key) == chosen.project.as_ref());
    let label = match (current, &chosen.project) {
        (Some(group), _) => group.title.clone(),
        (None, Some(_)) => t(app, "Unavailable project", &[]),
        (None, None) => all.clone(),
    };
    let mark = match current {
        Some(group) => chrome::group_icon(app, group, 16.0),
        None => icon(Icon::Layers, 14.0).color(app.colors.text),
    };
    let name = t(app, "Search projects", &[]);
    let options = std::iter::once(ComboboxOption::new("", all))
        .chain(groups.iter().map(|group| {
            let option = ComboboxOption::new(&group.key, &group.title);
            let details = scope::project_details(app, group, &groups, false);
            if details.is_empty() { option } else { option.detail(details) }
        }))
        .collect();
    let trigger = trigger(app, "settings-project", mark, &label);
    menu(app, "settings-project", name, trigger, options)
        .current(chosen.project.clone().unwrap_or_default())
        .on_change(|app, key, tx| {
            let project = (!key.is_empty()).then(|| key.to_owned());
            let next = scope::selection(app).with_project(project);
            choose(app, tx, next);
        })
        .build(app)
}

fn environment_menu(app: &App, single: bool) -> El {
    let current =
        if single { scope::environment(app) } else { scope::selection(app).environment.clone() };
    let known = chrome::environments(app);
    let all = t(app, "All environments", &[]);
    let label = match &current {
        Some(id) => scope::environment_label(app, id),
        None => all.clone(),
    };
    let mark = icon(if current.is_some() { Icon::Server } else { Icon::Layers }, 14.0)
        .color(app.colors.text);
    let repeated = |label: &str| known.iter().filter(|other| other.label == label).count() > 1;
    let each = known.iter().map(|environment| {
        let mut label = environment.label.clone();
        if repeated(&label) {
            let address = app.environments.get(&environment.id).map(|e| e.http_base.as_ref());
            label = format!("{label} · {}", address.unwrap_or(&*environment.id));
        }
        let option = ComboboxOption::new(&*environment.id, label);
        if app.environments.contains_key(&environment.id) {
            option
        } else {
            option.detail(t(app, "Offline", &[]))
        }
    });
    let every = (!single).then(|| ComboboxOption::new("", all));
    let options = every.into_iter().chain(each).collect();
    let name = t(app, "Search environments", &[]);
    let trigger = trigger(app, "settings-environment", mark, &label);
    menu(app, "settings-environment", name, trigger, options)
        .current(current.as_deref().unwrap_or_default())
        .on_change(|app, id, tx| {
            let id = (!id.is_empty()).then(|| EnvironmentId::from(id));
            let next = scope::selection(app).with_environment(id);
            choose(app, tx, next);
        })
        .build(app)
}

fn checkout_menu(app: &App) -> Option<El> {
    let members = scope::checkouts(app);
    if members.is_empty() {
        return None;
    }
    let chosen = scope::selection(app).checkout.clone();
    let all = t(app, "All checkouts", &[]);
    let current = members.iter().find(|member| Some(&member.key) == chosen.as_ref());
    let label = current.map_or_else(|| all.clone(), |m| scope::checkout_label(m, &members));
    let mark = icon(if current.is_some() { Icon::Folder } else { Icon::Layers }, 14.0)
        .color(app.colors.text);
    let each = members
        .iter()
        .map(|member| ComboboxOption::new(&member.key, scope::checkout_label(member, &members)));
    let options = std::iter::once(ComboboxOption::new("", all)).chain(each).collect();
    let name = t(app, "Search checkouts", &[]);
    let trigger = trigger(app, "settings-checkout", mark, &label);
    let menu = menu(app, "settings-checkout", name, trigger, options)
        .current(chosen.unwrap_or_default())
        .on_change(move |app, key, tx| {
            let member = members.iter().find(|member| member.key == key);
            let next = scope::selection(app).with_checkout(member);
            choose(app, tx, next);
        });
    Some(menu.build(app))
}

/// A setting that waited for a fitting target opens once there is one.
pub fn choose(app: &mut App, tx: &mut Tx, selection: Selection) {
    scope::select(app, tx, selection);
    crate::jump::land(app, tx);
}
