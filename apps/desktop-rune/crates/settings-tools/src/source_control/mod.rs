//! Settings, Source control: Git and code hosts on the server, their accounts, issue trackers, and
//! how agents write commits and pull requests.

mod accounts;
mod app_sign_in;
mod credentials;
mod forges;
mod logins;
mod trackers;
mod writing;

use std::collections::{HashMap, HashSet};

use rune::{Cx, El, Tx, col, el, row, text};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, Route, Slot, intent};
use t3_prefs::server::{self, ServerSettingsChanged};
use t3_ui::{
    Brand, Button, ButtonKind, ButtonSize, Empty, Icon, SettingsSection, Tone, badge, brand, font,
    host_icon, icon, motion, switch,
};

use crate::common::{
    Item, Load, failed, hidden, list, muted, optional, page, save_settings, string, t,
};
use crate::scope;
pub use forges::forge_label;
use forges::{Setup, setup};

const PAGE: &str = "source-control";

#[derive(Default)]
struct SourceControl {
    environment: Option<EnvironmentId>,
    /// What the server found: Git tools and code hosts, with their logins.
    discovery: Load<Value>,
    scanning: bool,
    /// Rows whose details show.
    open: HashSet<String>,
    drafts: HashMap<String, credentials::Draft>,
    /// Hosts with a save under way.
    saving: HashSet<String>,
    sign_in: app_sign_in::SignIn,
    /// Counts sign-ins, so an answer that lands after a cancel changes nothing.
    sign_in_count: u64,
    trackers: Load<trackers::Trackers>,
    forms: HashMap<String, trackers::Form>,
    /// Scopes picked for a project, by tracker account, until the server answers.
    picks: HashMap<(String, String), Vec<String>>,
    writing: writing::Drafts,
}

fn state(app: &mut App) -> &mut SourceControl {
    app.get_mut::<SourceControl>()
}

pub fn register(app: &mut App) {
    app.insert(SourceControl::default());
    app.fill(Slot::Settings(PAGE), view);
    app.on::<ServerSettingsChanged>(|app, tx, changed| {
        if state(app).environment.as_ref() == Some(&changed.environment) {
            credentials::refresh(app, &changed.environment);
            tx.animated();
        }
    });
    app.on::<scope::ScopeChanged>(|app, tx, _| {
        if app.shows(&Route::Settings(PAGE)) {
            load(app, tx);
        }
    });
    app.on::<intent::ModalChanged>(|_, tx, to| {
        if to.0 != Some(Route::Settings(PAGE)) {
            // The field with the keyboard saves as it leaves the screen, on the next frame.
            tx.after_presented(|app: &mut App, _, _| {
                if !app.shows(&Route::Settings(PAGE)) {
                    forget_typed(app);
                }
            });
        }
    });
}

/// Drops everything typed, secrets above all.
fn forget_typed(app: &mut App) {
    let state = state(app);
    state.open.clear();
    state.drafts.clear();
    state.forms.clear();
    state.writing = writing::Drafts::default();
}

fn load(app: &mut App, _: &mut Tx) {
    let environment = scope::environment(app);
    if app.get::<SourceControl>().environment != environment {
        let count = app.get::<SourceControl>().sign_in_count + 1;
        *state(app) =
            SourceControl { environment, sign_in_count: count, ..SourceControl::default() };
    } else {
        state(app).writing = writing::Drafts::default();
    }
    scan(app);
    trackers::ask(app);
}

/// Looks for Git tools and code hosts again. It runs every host's command line tool, so only an
/// opened page, a press and a saved change ask for it.
fn scan(app: &mut App) {
    let Some(environment) = app.get::<SourceControl>().environment.clone() else { return };
    state(app).scanning = true;
    let sent = environment.clone();
    app.call(&environment, "server.discoverSourceControl", json!({}), move |app, tx, answer| {
        let source_control = state(app);
        if source_control.environment.as_ref() == Some(&sent) {
            source_control.scanning = false;
            source_control.discovery.settle(answer);
            tx.animated();
        }
    });
}

fn is_saving(app: &App, kind: &str) -> bool {
    app.get::<SourceControl>().saving.contains(kind)
}

fn is_open(app: &App, key: &str) -> bool {
    app.get::<SourceControl>().open.contains(key)
}

/// Saves a host's settings, then scans again since they change what the server can reach.
fn save(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    kind: &str,
    patch: Value,
    secrets: Vec<String>,
    then: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    state(app).saving.insert(kind.to_owned());
    tx.animated();
    let kind = kind.to_owned();
    save_settings(app, environment, patch, secrets, move |app, tx, done| {
        state(app).saving.remove(&kind);
        tx.animated();
        let saved = done.is_ok();
        match done {
            Ok(()) => scan(app),
            Err(why) => {
                let title = t(app, "Could not save settings", &[]);
                failed(app, tx, title, why);
            }
        }
        then(app, tx, saved);
    });
}

fn provider<'a>(scan: &'a Value, kind: &str) -> Option<&'a Value> {
    list(scan, "sourceControlProviders").iter().find(|provider| provider["kind"] == kind)
}

fn details_toggle(
    app: &App,
    key: &str,
    label: &str,
    changed: impl Fn(&mut App, bool) + 'static,
) -> El {
    let open = is_open(app, key);
    let mark = if open { Icon::ChevronUp } else { Icon::ChevronDown };
    let owned = key.to_owned();
    Button::icon(mark, t(app, "Toggle {label} details", &[("label", label)]))
        .key(format!("{key}-toggle"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .expanded(open)
        .on_press(move |app, tx| {
            let rows = &mut state(app).open;
            let open = !rows.remove(&owned) && rows.insert(owned.clone());
            changed(app, open);
            tx.animated();
        })
        .build(app)
}

fn hint(item: &Value) -> String {
    string(item, "installHint")
}

/// One sentence on whether the server can use a code host.
fn provider_about(app: &App, item: &Value) -> El {
    let label = string(item, "label");
    let auth = &item["auth"];
    let detail = optional(&auth["detail"]);
    let available = item["status"] == "available";
    let signed_in_somewhere =
        || list(auth, "accounts").iter().any(|account| account["authenticated"] == true);
    let line = match auth["status"].as_str() {
        _ if !available => t(app, "Not available on this server: {hint}", &[("hint", &hint(item))]),
        Some("authenticated") => {
            let detail = detail.map(|detail| muted(app, format!("\u{b7} {detail}")).shrink());
            let Some(account) = optional(&auth["account"]) else {
                let said = muted(app, t(app, "Authenticated", &[]));
                return row().gap(4.0).items_center().child(said).children(detail);
            };
            let key = format!("account-{}", string(item, "kind"));
            let (show, hide) = ("Click to reveal account", "Click to hide account");
            return row()
                .gap(4.0)
                .items_center()
                .flex_wrap()
                .child(muted(app, t(app, "Authenticated as", &[])))
                .child(hidden(app, &key, &account, show, hide))
                .children(detail);
        }
        Some("unauthenticated") => match optional(&item["executable"]) {
            None => t(app, "Available. {hint}", &[("hint", &hint(item))]),
            Some(_) if signed_in_somewhere() => detail.unwrap_or_else(|| {
                t(app, "Every {label} host is turned off.", &[("label", &label)])
            }),
            Some(tool) => t(
                app,
                "{label} is not authenticated on this server. Sign in or configure credentials \
                 using the {tool} tool on the server host to enable change request features.",
                &[("label", &label), ("tool", &tool)],
            ),
        },
        _ => {
            let why = detail.unwrap_or_else(|| hint(item));
            t(app, "Could not verify {label}. {why}", &[("label", &label), ("why", &why)])
        }
    };
    muted(app, line)
}

fn vcs_row(app: &App, item: &Value) -> El {
    let c = &app.colors;
    let kind = string(item, "kind");
    let available = item["status"] == "available";
    let about = if available {
        t(app, "Available", &[])
    } else {
        t(app, "Not available on this server: {hint}", &[("hint", &hint(item))])
    };
    let mark = match &*kind {
        "git" => brand(app, Brand::Git, 18.0),
        "jj" => brand(app, Brand::Jujutsu, 18.0),
        _ => icon(Icon::GitBranch, 16.0).color(c.text_muted),
    };
    let version = optional(&item["version"])
        .map(|version| text(version).font(font::MONO).color(c.text_muted));
    let row = Item {
        key: format!("vcs-{kind}"),
        mark,
        dot: Some(if available { c.success } else { c.attention }),
        title: string(item, "label"),
        after: version.into_iter().collect(),
        about: muted(app, about),
        control: None,
    };
    row.build(app)
}

fn provider_row(app: &App, environment: &EnvironmentId, item: &Value) -> El {
    let c = &app.colors;
    let kind = string(item, "kind");
    let label = string(item, "label");
    let status = item["auth"]["status"].as_str();
    let ready = item["status"] == "available" && status == Some("authenticated");
    let version = optional(&item["version"])
        .map(|version| text(version).font(font::MONO).color(c.text_muted));
    let signed_out = (status == Some("unauthenticated"))
        .then(|| badge(app, t(app, "Not authenticated", &[]), Tone::Neutral));
    let offered = &server::settings(app, environment).offered_source_control_providers;
    let offered = offered.get(&kind).and_then(Value::as_bool).unwrap_or(kind == "github");
    let named = [("label", &*label)];
    let offer = {
        let (environment, kind) = (environment.clone(), kind.clone());
        let name = t(app, "Offer {label} when adding or publishing a project", &named);
        let control = switch(
            app,
            &format!("offer-{kind}"),
            &name,
            offered,
            move |app: &mut App, on, tx: &mut Tx| {
                let patch = json!({&*kind: on});
                let patch = Map::from_iter([("offeredSourceControlProviders".to_owned(), patch)]);
                server::patch(app, tx, &environment, patch);
            },
        );
        row().help(t(app, "Offer when adding or publishing a project", &[])).child(control)
    };
    let key = format!("source-control-host-{kind}");
    let details = details(app, environment, item, &kind);
    let toggle = details.is_some().then(|| {
        let (environment, kind) = (environment.clone(), kind.clone());
        details_toggle(app, &key, &label, move |app, _| {
            credentials::start(app, &environment, &kind);
        })
    });
    let head = Item {
        key: format!("{key}-row"),
        mark: host_icon(app, &kind, 18.0),
        dot: Some(if ready { c.success } else { c.text_faint }),
        title: label,
        after: version.into_iter().chain(signed_out).collect(),
        about: provider_about(app, item),
        control: Some(row().gap(8.0).items_center().children(toggle).child(offer)),
    };
    let content = details.map(|content| {
        let content = col().w_full().px(16.0).pt(4.0).pb(16.0).child(content);
        motion::expand(format!("{key}-details"), is_open(app, &key), content)
    });
    col().key(key).w_full().child(head.build(app)).children(content)
}

/// Sign-in, tokens and accounts of a code host that has any.
fn details(app: &App, environment: &EnvironmentId, item: &Value, kind: &str) -> Option<El> {
    let kind = forges::known(kind)?;
    match setup(kind) {
        Setup::None => None,
        Setup::Fields(fields) => Some(credentials::fields(app, environment, kind, fields)),
        Setup::Logins(logins) => {
            let sign_in = logins.app.filter(|_| item["appSignIn"] == true).map(|target| {
                let account = app_sign_in::account(item);
                let line = || el().h(1.0).grow(1.0).fill(app.colors.hairline);
                let or = row()
                    .w_full()
                    .gap(12.0)
                    .items_center()
                    .child(line())
                    .child(muted(app, t(app, "Or use your own credentials", &[])))
                    .child(line());
                col()
                    .w_full()
                    .gap(24.0)
                    .child(app_sign_in::build(app, environment, kind, target, account))
                    .child(or)
            });
            let accounts = (item["status"] == "available")
                .then(|| accounts::build(app, environment, kind, logins, &item["auth"]));
            let content = col()
                .w_full()
                .gap(24.0)
                .children(sign_in)
                .child(credentials::token(app, environment, kind, logins))
                .children(accounts);
            Some(content)
        }
    }
}

fn rescan(app: &App) -> El {
    Button::icon(Icon::RefreshCw, t(app, "Rescan server environment", &[]))
        .key("rescan")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .tooltip(t(app, "Rescan Git and hosting integrations", &[]))
        .disabled(app.get::<SourceControl>().scanning)
        .on_press(|app, _| scan(app))
        .build(app)
}

fn nothing_found(app: &App, why: Option<&str>) -> El {
    let (title, about) = match why {
        Some(why) => (t(app, "Could not scan the server environment", &[]), why.to_owned()),
        None => {
            let line = "Install Git on the server, add optional hosting integrations or \
                        credentials your workspace needs, then rescan.";
            (t(app, "Nothing detected yet", &[]), t(app, line, &[]))
        }
    };
    let button = Button::new(t(app, "Scan", &[]))
        .key("scan")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .lead(Icon::RefreshCw)
        .disabled(app.get::<SourceControl>().scanning)
        .on_press(|app, _| scan(app));
    let empty = Empty::new(title).description(about).icon(Icon::GitBranch).compact().action(button);
    SettingsSection::new(t(app, "Server environment", &[])).row(empty.build(app)).build(app)
}

fn found(app: &App, environment: &EnvironmentId) -> Vec<(&'static str, El)> {
    let title = t(app, "Version Control", &[]);
    let scan = match &app.get::<SourceControl>().discovery {
        Load::Ready(scan) => scan,
        Load::Failed(why) => return vec![("nothing", nothing_found(app, Some(why)))],
        Load::Loading => {
            let line = muted(app, t(app, "Scanning\u{2026}", &[]));
            let line = row().w_full().px(16.0).py(12.0).child(line);
            return vec![("vcs", SettingsSection::new(title).row(line).build(app))];
        }
    };
    let systems = list(scan, "versionControlSystems").iter();
    let mut systems = systems.filter(|item| item["implemented"] != false).peekable();
    let hosts = list(scan, "sourceControlProviders");
    if systems.peek().is_none() && hosts.is_empty() {
        return vec![("nothing", nothing_found(app, None))];
    }
    let mut sections = Vec::new();
    let has_systems = systems.peek().is_some();
    if has_systems {
        let rows = systems.map(|item| vcs_row(app, item));
        let section = SettingsSection::new(title).action(rescan(app)).rows(rows);
        sections.push(("vcs", section.build(app)));
    }
    if !hosts.is_empty() {
        let mut section = SettingsSection::new(t(app, "Source control providers", &[]));
        if !has_systems {
            section = section.action(rescan(app));
        }
        let rows = hosts.iter().map(|item| provider_row(app, environment, item));
        sections.push(("source-control", section.rows(rows).build(app)));
    }
    sections
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let mut sections = Vec::new();
    match scope::environment(app) {
        None => {
            let line = "Connect an environment to inspect its version control tools and hosting \
                        integrations.";
            let line = row().w_full().px(16.0).py(12.0).child(muted(app, t(app, line, &[])));
            let section = SettingsSection::new(t(app, "Server environment", &[])).row(line);
            sections.push(("nothing", section.build(app)));
        }
        Some(environment) => {
            sections.push(("repositories", writing::repositories(app)));
            sections.extend(found(app, &environment));
            sections.extend(trackers::section(app).map(|section| ("issue-trackers", section)));
            sections.push(("writing", writing::section(app, &environment)));
        }
    }
    page("source-control-page", sections, load)
}
