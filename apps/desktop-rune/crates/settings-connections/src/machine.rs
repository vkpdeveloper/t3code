//! How a machine is shown and what can be changed about it: its name, icon and pin.

use rune::{El, TextEdit, Tx, col};
use serde_json::Value;
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, EnvironmentIcon};
use t3_prefs::{t, t_in, ui_state};
use t3_ui::{Button, ButtonSize, Dialog, FieldSize, Icon, MenuItem};

use crate::access::live;

const RENAME: &str = "rename-environment";
const NAME_MAX: usize = 64;
const PINS: &str = "connections.pinned";

/// The machine whose name is being edited.
#[derive(Default)]
pub struct Rename {
    environment: Option<EnvironmentId>,
    name: TextEdit,
}

pub fn register(app: &mut App) {
    app.insert(Rename::default());
}

/// Known environments, the primary one first and the rest by name.
pub fn ordered(app: &App) -> Vec<EnvironmentId> {
    let primary = server::primary_environment(app);
    let mut ids: Vec<_> = app.environments.keys().cloned().collect();
    ids.sort_by_cached_key(|id| {
        (Some(id) != primary.as_ref(), label(app, id).to_lowercase(), id.clone())
    });
    ids
}

/// The name set on the server, which every device shows, else the one it connected with.
pub fn label<'a>(app: &'a App, environment: &str) -> &'a str {
    let name = server::settings(app, environment).environment_name.trim();
    let known = app.environments.get(environment).map_or("", |env| env.label.as_str());
    if name.is_empty() { known } else { name }
}

pub fn kind(app: &App, environment: &str) -> EnvironmentIcon {
    let chosen = server::settings(app, environment).environment_icon;
    chosen.or_else(|| detected(app, environment)).unwrap_or_default()
}

fn detected(app: &App, environment: &str) -> Option<EnvironmentIcon> {
    let machine = &server::config(app, environment)?.get("environment")?["platform"]["machine"];
    let machine = machine.as_str()?;
    EnvironmentIcon::ALL.iter().find(|kind| kind.as_str() == machine).copied()
}

pub fn version(app: &App, environment: &str) -> Option<String> {
    let version = &server::config(app, environment)?.get("environment")?["serverVersion"];
    version.as_str().map(str::to_owned)
}

pub fn icon(app: &App, kind: EnvironmentIcon, size: f32) -> El {
    static MINI: rune::Icon = rune::Icon::svg(
        "machine-mini",
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="12" x="3" y="6" rx="2.5"/><circle cx="7.5" cy="12" r="1" fill="currentColor" stroke="none"/></svg>"#,
    );
    static STUDIO: rune::Icon = rune::Icon::svg(
        "machine-studio",
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="14" x="3" y="5" rx="2"/><path d="M7 15h.01M11 15h.01M15 15h.01"/></svg>"#,
    );
    let mark = match kind {
        EnvironmentIcon::Server => t3_ui::icon(Icon::Server, size),
        EnvironmentIcon::Cloud => t3_ui::icon(Icon::Cloud, size),
        EnvironmentIcon::Linux => t3_ui::brand(app, t3_ui::Brand::Linux, size),
        EnvironmentIcon::Desktop => t3_ui::icon(Icon::Monitor, size),
        EnvironmentIcon::Laptop => t3_ui::icon(Icon::Laptop, size),
        EnvironmentIcon::MacMini => rune::icon(&MINI, size).a11y_hidden(),
        EnvironmentIcon::MacStudio => rune::icon(&STUDIO, size).a11y_hidden(),
    };
    mark.color(app.colors.text_muted)
}

fn kind_label(app: &App, kind: EnvironmentIcon) -> String {
    match kind {
        EnvironmentIcon::Server => t(app, "Server", &[]),
        EnvironmentIcon::Cloud => t(app, "Cloud VM", &[]),
        EnvironmentIcon::Linux => t(app, "Linux/WSL", &[]),
        EnvironmentIcon::Desktop => t_in(app, "machine type", "Desktop", &[]),
        EnvironmentIcon::Laptop => t(app, "Laptop", &[]),
        EnvironmentIcon::MacMini => t(app, "Mini PC", &[]),
        EnvironmentIcon::MacStudio => t(app, "Workstation", &[]),
    }
}

/// Whether this app may change the environment's settings.
pub fn can_configure(app: &App, environment: &str) -> bool {
    may(app, environment, "settings:write")
}

pub fn may(app: &App, environment: &str, scope: &str) -> bool {
    let env = live::environment(app, environment);
    env.and_then(|env| env.scopes).is_some_and(|scopes| crate::access::scopes::has(scopes, scope))
}

/// The message for something the organization's policy turns off, or `None` when it is allowed.
pub fn policy_denies(app: &App, environment: &str, capability: &str) -> Option<String> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    if policy["limits"][capability] != Value::Bool(false) {
        return None;
    }
    let words = match capability {
        "remoteClients" => "{organization}'s policy does not allow connecting from other devices.",
        "previewTunnel" => {
            "{organization}'s policy does not allow opening this machine's local servers on other devices."
        }
        "connect" => "{organization}'s policy does not allow T3 Connect.",
        _ => return Some(String::new()),
    };
    let organization = policy["organization"].as_str().unwrap_or_default();
    Some(t(app, words, &[("organization", organization.into())]))
}

/// Pin, icon and name, as both pages' machine menus offer them.
pub fn menu_items(app: &App, environment: &EnvironmentId) -> Vec<MenuItem> {
    vec![pin_item(app, environment), icon_item(app, environment), rename_item(app, environment)]
}

pub fn is_pinned(app: &App, environment: &str) -> bool {
    pins(app).iter().any(|pinned| pinned == environment)
}

fn pins(app: &App) -> Vec<String> {
    ui_state::get(app, PINS).unwrap_or_default()
}

fn pin_item(app: &App, environment: &EnvironmentId) -> MenuItem {
    let pinned = is_pinned(app, environment);
    let (label, mark) = if pinned { ("Unpin", Icon::PinOff) } else { ("Pin", Icon::Pin) };
    let environment = environment.clone();
    MenuItem::new(t(app, label, &[])).key("pin").icon(mark).on_select(move |app, tx| {
        toggle_pin(app, tx, &environment);
    })
}

pub fn toggle_pin(app: &mut App, tx: &mut Tx, environment: &str) {
    let mut pins = pins(app);
    let before = pins.len();
    pins.retain(|other| other != environment);
    if pins.len() == before {
        pins.push(environment.to_owned());
    }
    ui_state::set(app, PINS, &pins);
    tx.animated();
}

fn icon_item(app: &App, environment: &EnvironmentId) -> MenuItem {
    let current = kind(app, environment);
    let found = detected(app, environment);
    let locked = if !server::is_loaded(app, environment) {
        Some(t(app, "Connect to this environment to change its icon.", &[]))
    } else if !can_configure(app, environment) {
        Some(t(app, "Your session on this environment cannot change its settings.", &[]))
    } else {
        None
    };
    let kinds = EnvironmentIcon::ALL.iter().map(|&kind| {
        let environment = environment.clone();
        let is_default = kind == found.unwrap_or_default();
        let mut item = MenuItem::new(kind_label(app, kind))
            .key(kind.as_str())
            .lead(icon(app, kind, 14.0))
            .radio(kind == current)
            .on_select(move |app, tx| {
                let choice = (!is_default).then_some(kind);
                server::update(app, tx, &environment, |settings| {
                    settings.environment_icon = choice;
                });
            });
        if is_default {
            item = item.detail(match found {
                Some(_) => t_in(app, "machine kind detected automatically", "detected", &[]),
                None => t_in(app, "machine kind used when none is detected", "default", &[]),
            });
        }
        match &locked {
            Some(reason) => item.disabled_because(reason.clone()),
            None => item,
        }
    });
    let kinds: Vec<_> = kinds.collect();
    MenuItem::new(t(app, "Icon", &[]))
        .key("icon")
        .lead(icon(app, current, 14.0))
        .submenu(|menu| menu.items(kinds))
}

fn rename_item(app: &App, environment: &EnvironmentId) -> MenuItem {
    let environment = environment.clone();
    MenuItem::new(t(app, "Rename…", &[]))
        .key("rename")
        .icon(Icon::Pencil)
        .on_select(move |app, tx| rename(app, tx, &environment))
}

/// Opens the rename dialog, which both pages draw.
fn rename(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let name = TextEdit::new(label(app, environment));
    *app.get_mut::<Rename>() = Rename { environment: Some(environment.clone()), name };
    t3_ui::open(app, tx, RENAME);
}

pub fn rename_dialog(app: &App) {
    Dialog::new(RENAME, t(app, "Rename environment", &[])).width(448.0).build(app, |dialog| {
        let state = app.get::<Rename>();
        let environment = state.environment.clone().unwrap_or_default();
        let blocked = if !server::is_loaded(app, &environment) {
            Some("Connect to this environment to rename it.")
        } else if !server::capability(app, &environment, "environmentName") {
            Some("Update T3 Code on this environment to rename it.")
        } else if !can_configure(app, &environment) {
            Some("Your session on this environment cannot change its settings.")
        } else {
            None
        };
        let field = t3_ui::input(&state.name, t(app, "Name", &[]), FieldSize::Md)
            .placeholder(t(app, "Machine name", &[]))
            .autofocus()
            .disabled(blocked.is_some())
            .on_edit(|app: &mut App| &mut app.get_mut::<Rename>().name)
            .on_submit(save_name);
        let field = field.build(&app.kit).key("environment-name");
        let save = Button::new(t(app, "Save", &[]))
            .key("rename-save")
            .primary()
            .disabled(blocked.is_some() || new_name(app).is_none())
            .on_press(save_name);
        let why = blocked.map(|why| crate::note(app, t(app, why, &[])));
        let field = t3_ui::labelled(app, t(app, "Name", &[]), field, None);
        dialog
            .child(col().w_full().gap(8.0).child(field).children(why))
            .cancel(t(app, "Cancel", &[]))
            .action(save)
    });
}

/// The typed name when it is a change that fits. An empty one goes back to the machine's own.
fn new_name(app: &App) -> Option<(EnvironmentId, String)> {
    let state = app.get::<Rename>();
    let environment = state.environment.clone()?;
    let name = state.name.text.trim();
    let changed = name != label(app, &environment) && name.chars().count() <= NAME_MAX;
    changed.then(|| (environment, name.to_owned()))
}

fn save_name(app: &mut App, tx: &mut Tx) {
    let Some((environment, name)) = new_name(app) else { return };
    server::update(app, tx, &environment, |settings| settings.environment_name = name);
    t3_ui::close(app, tx, RENAME);
}

/// The "…" button that opens a machine's menu.
pub fn more_button(app: &App, key: &str) -> El {
    Button::icon(Icon::Ellipsis, t(app, "More actions for this machine", &[]))
        .key(format!("{key}-more"))
        .size(ButtonSize::Xs)
        .build(app)
}

/// Where another program finds the server's tools.
pub fn mcp_url(app: &App, environment: &str) -> Option<String> {
    let base = &app.environments.get(environment)?.http_base;
    Some(format!("{}/mcp", base.trim_end_matches('/')))
}
