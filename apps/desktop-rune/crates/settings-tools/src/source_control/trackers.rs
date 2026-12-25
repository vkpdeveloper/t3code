//! Issue trackers beside the repository's own: their credentials, and which projects read them.

use std::collections::HashMap;

use rune::{El, TextEdit, Tx, col, row};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::server;
use t3_store::Store;
use t3_ui::{
    Brand, Button, ButtonKind, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, MenuItem, SettingsRow,
    SettingsSection, Tone, badge, brand, icon, input, link, menu, motion, settings_line,
};

use super::{details_toggle, state};
use crate::common::{Item, Load, muted, problem, t};

/// More scopes than this beside the first are refused.
const MAX_MORE_SCOPES: usize = 250;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Trackers {
    trackers: Vec<Tracker>,
    accounts: Vec<Tracker>,
    bindings: HashMap<String, Binding>,
    account_bindings: HashMap<String, Binding>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Tracker {
    tracker: String,
    display_name: String,
    scope_noun: String,
    credential: Credential,
    connected: bool,
    account: Option<String>,
    workspace: Option<String>,
    detail: Option<String>,
    scopes: Vec<Scope>,
    fields: HashMap<String, String>,
    account_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Credential {
    label: String,
    help_url: Option<String>,
    fields: Vec<CredentialField>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CredentialField {
    key: String,
    label: String,
    placeholder: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Scope {
    key: String,
    name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Binding {
    tracker: String,
    account_id: Option<String>,
    scope: String,
    additional_scopes: Vec<String>,
}

/// What is typed into one credential form. A secret stays only until it is sent.
#[derive(Default)]
pub struct Form {
    fields: HashMap<String, TextEdit>,
    secret: TextEdit,
    failure: Option<String>,
    busy: bool,
    /// The form for another account is open.
    shown: bool,
}

impl Tracker {
    fn id(&self) -> String {
        format!("{}-{}", self.tracker, self.account_id.as_deref().unwrap_or_default())
    }

    fn is_usable(&self) -> bool {
        self.connected && self.account.is_some()
    }

    fn holds(&self, binding: &Binding) -> bool {
        binding.tracker == self.tracker && binding.account_id == self.account_id
    }

    fn bound(&self, binding: Option<&Binding>) -> Vec<String> {
        let Some(binding) = binding.filter(|binding| self.holds(binding)) else {
            return Vec::new();
        };
        std::iter::once(&binding.scope).chain(&binding.additional_scopes).cloned().collect()
    }
}

impl Trackers {
    fn binding(&self, project: &str) -> Option<&Binding> {
        self.account_bindings.get(project).or_else(|| self.bindings.get(project))
    }

    fn linked(&self, tracker: &Tracker) -> usize {
        let earlier = self.bindings.keys().filter(|id| !self.account_bindings.contains_key(*id));
        let projects = self.account_bindings.keys().chain(earlier);
        projects.filter(|id| self.binding(id).is_some_and(|it| tracker.holds(it))).count()
    }
}

/// Which scopes a project reads after a pick, in the order they were picked.
fn after_pick(bound: &[String], scope: &str) -> Vec<String> {
    let mut next: Vec<_> = bound.iter().filter(|key| *key != scope).cloned().collect();
    if next.len() == bound.len() {
        next.push(scope.to_owned());
    }
    next
}

fn bind_input(tracker: &Tracker, project: &str, scopes: &[String]) -> Value {
    let mut input = json!({"projectId": project, "binding": null});
    let account = tracker.account_id.as_ref().map(|id| json!(id));
    let Some((first, more)) = scopes.split_first() else {
        // Unbinding names the account it leaves.
        if let Some(account) = account {
            input["accountId"] = account;
        }
        return input;
    };
    let mut binding = json!({"tracker": tracker.tracker, "scope": first});
    if let Some(account) = account {
        binding["accountId"] = account;
    }
    if !more.is_empty() {
        binding["additionalScopes"] = json!(more);
    }
    input["binding"] = binding;
    input
}

pub fn ask(app: &mut App) {
    let Some(environment) = app.get::<super::SourceControl>().environment.clone() else { return };
    let sent = environment.clone();
    app.call(&environment, "issueTrackers.list", json!({}), move |app, tx, answer| {
        let source_control = state(app);
        if source_control.environment.as_ref() == Some(&sent) {
            let read = |value| serde_json::from_value(value).unwrap_or_default();
            source_control.trackers.settle(answer.map(read));
            source_control.picks.clear();
            tx.animated();
        }
    });
}

fn form<'a>(app: &'a mut App, id: &str) -> &'a mut Form {
    state(app).forms.entry(id.to_owned()).or_default()
}

/// Sends a credential, or with `None` removes the stored one. `form_id` says which form it is from.
fn connect(app: &mut App, tx: &mut Tx, tracker: &Tracker, form_id: &str, remove: bool, add: bool) {
    let Some(environment) = app.get::<super::SourceControl>().environment.clone() else { return };
    if form(app, form_id).busy {
        return;
    }
    let mut input = json!({"tracker": tracker.tracker, "token": null});
    if add {
        input["addAccount"] = json!(true);
    } else if let Some(account) = &tracker.account_id {
        input["accountId"] = json!(account);
    }
    let mut typed = String::new();
    if !remove {
        let mut fields = Map::new();
        for field in &tracker.credential.fields {
            let form = form(app, form_id);
            let edit = form.fields.get(&field.key).map(|edit| edit.text.trim());
            let saved = tracker.fields.get(&field.key).filter(|_| !add).map(String::as_str);
            let value = edit.or(saved).unwrap_or_default().to_owned();
            if value.is_empty() {
                let name = field.label.to_lowercase();
                let line = t(app, "Enter the {field} first.", &[("field", &name)]);
                self::form(app, form_id).failure = Some(line);
                tx.animated();
                return;
            }
            fields.insert(field.key.clone(), json!(value));
        }
        typed = std::mem::take(&mut form(app, form_id).secret).text.trim().to_owned();
        if typed.is_empty() {
            return;
        }
        input["token"] = json!(typed);
        if !fields.is_empty() {
            input["fields"] = Value::Object(fields);
        }
    }
    let form = form(app, form_id);
    form.busy = true;
    form.failure = None;
    tx.animated();
    let form_id = form_id.to_owned();
    app.call(&environment, "issueTrackers.connect", input, move |app, tx, answer| {
        let form = self::form(app, &form_id);
        form.busy = false;
        match answer {
            Ok(_) => *form = Form::default(),
            Err(why) => {
                form.failure = Some(crate::common::without(&why.to_string(), &[typed]));
            }
        }
        tx.animated();
        ask(app);
    });
}

fn pick(app: &mut App, tx: &mut Tx, tracker: &Tracker, project: &str, scope: &str) {
    let source_control = app.get::<super::SourceControl>();
    let Some(environment) = source_control.environment.clone() else { return };
    // One change at a time: the next one builds on what the server answers.
    if !source_control.picks.is_empty() {
        return;
    }
    let Some(trackers) = source_control.trackers.ready() else { return };
    let next = after_pick(&tracker.bound(trackers.binding(project)), scope);
    let input = bind_input(tracker, project, &next);
    state(app).picks.insert((tracker.id(), project.to_owned()), next);
    tx.animated();
    app.call(&environment, "issueTrackers.bindProject", input, move |app, tx, answer| {
        if let Err(why) = answer {
            let title = t(app, "Could not save settings", &[]);
            state(app).picks.clear();
            crate::common::failed(app, tx, title, why.to_string());
        }
        ask(app);
    });
}

/// "Personal API key" as "personal API key".
fn mid_sentence(label: &str) -> String {
    let words = label.split(' ').map(|word| {
        if word == word.to_uppercase() { word.to_owned() } else { word.to_lowercase() }
    });
    words.collect::<Vec<_>>().join(" ")
}

fn summary(app: &App, tracker: &Tracker, linked: usize) -> String {
    if !tracker.connected {
        let line = "Not connected. Add your {credential} to list its issues.";
        return t(app, line, &[("credential", &mid_sentence(&tracker.credential.label))]);
    }
    let Some(account) = &tracker.account else {
        let refused = || t(app, "The saved credential was rejected.", &[]);
        return tracker.detail.clone().unwrap_or_else(refused);
    };
    match linked {
        0 => t(
            app,
            "Connected as {account} \u{b7} no projects linked yet. Link one to a {tracker} \
             {scope} to list its issues.",
            &[
                ("account", account),
                ("tracker", &tracker.display_name),
                ("scope", &tracker.scope_noun),
            ],
        ),
        1 => t(app, "Connected as {account} \u{b7} 1 project linked", &[("account", account)]),
        many => {
            let many = many.to_string();
            let named = [("account", &**account), ("count", &*many)];
            t(app, "Connected as {account} \u{b7} {count} projects linked", &named)
        }
    }
}

pub fn section(app: &App) -> Option<El> {
    let title = t(app, "Issue trackers", &[]);
    let source_control = app.get::<super::SourceControl>();
    let trackers = match &source_control.trackers {
        Load::Loading => return None,
        Load::Failed(why) => {
            let retry = Button::new(t(app, "Retry", &[]))
                .key("retry-trackers")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Xs)
                .on_press(|app, _| ask(app));
            let line =
                SettingsRow::new("trackers-failed", t(app, "Could not load issue trackers", &[]))
                    .description(why)
                    .control(retry.build(app));
            return Some(SettingsSection::new(title).row(line.build(app)).build(app));
        }
        Load::Ready(trackers) => trackers,
    };
    if trackers.trackers.is_empty() {
        return None;
    }
    let environment = source_control.environment.as_deref()?;
    let can_add = server::capability(app, environment, "issueTrackerAccounts");
    let rows = trackers.trackers.iter().flat_map(|tracker| {
        let added: Vec<_> =
            trackers.accounts.iter().filter(|it| it.tracker == tracker.tracker).collect();
        // Another account is added from the first one's row, which stays while any is connected.
        let can_add = can_add && (tracker.connected || !added.is_empty());
        std::iter::once(tracker)
            .chain(added)
            .map(move |it| tracker_row(app, trackers, it, can_add && it.account_id.is_none()))
            .collect::<Vec<_>>()
    });
    Some(SettingsSection::new(title).rows(rows).build(app))
}

fn tracker_row(app: &App, trackers: &Trackers, tracker: &Tracker, can_add: bool) -> El {
    let c = &app.colors;
    let id = tracker.id();
    let mark = match &*tracker.tracker {
        "linear" => brand(app, Brand::Linear, 16.0),
        "jira" => brand(app, Brand::Jira, 16.0),
        "plane" => brand(app, Brand::Plane, 16.0),
        _ => icon(Icon::Ticket, 16.0).color(c.text_muted),
    };
    let rejected = (tracker.connected && tracker.account.is_none())
        .then(|| badge(app, t(app, "Credential rejected", &[]), Tone::Error));
    let workspace = tracker.workspace.as_ref().map(|workspace| muted(app, workspace));
    let key = format!("tracker-{id}");
    let open = super::is_open(app, &key);
    let owned = id.clone();
    let toggle = details_toggle(app, &key, &tracker.display_name, move |app, open| {
        if !open {
            state(app).forms.retain(|form, _| !form.starts_with(&*owned));
        }
    });
    let head = Item {
        key: format!("{key}-row"),
        mark,
        dot: Some(if tracker.is_usable() { c.success } else { c.text_faint }),
        title: tracker.display_name.clone(),
        after: workspace.into_iter().chain(rejected).collect(),
        about: muted(app, summary(app, tracker, trackers.linked(tracker))),
        control: Some(toggle),
    };
    let content = details(app, trackers, tracker, &id, can_add);
    let content = motion::expand(format!("{key}-details"), open, content);
    col().key(key).w_full().child(head.build(app)).child(content)
}

/// Text rows for what a tracker needs beside its secret, and the secret itself.
fn credential(app: &App, tracker: &Tracker, form_id: &str, add: bool, about: El) -> Vec<El> {
    let blank = Form::default();
    let form_now = app.get::<super::SourceControl>().forms.get(form_id).unwrap_or(&blank);
    let mut rows: Vec<_> = tracker
        .credential
        .fields
        .iter()
        .map(|field| {
            let saved =
                tracker.fields.get(&field.key).filter(|_| !add).cloned().unwrap_or_default();
            let shown = form_now.fields.get(&field.key).cloned();
            let shown = shown.unwrap_or_else(|| TextEdit::new(&*saved));
            let (owned, key) = (form_id.to_owned(), field.key.clone());
            let edit = input(&shown, field.label.clone(), FieldSize::Md)
                .placeholder(field.placeholder.clone().unwrap_or_default())
                .max_len(512)
                .disabled(form_now.busy)
                .on_edit(move |app: &mut App| {
                    let fields = &mut form(app, &owned).fields;
                    fields.entry(key.clone()).or_insert_with(|| TextEdit::new(&*saved))
                })
                .build(&app.kit)
                .key(format!("{form_id}-{}", field.key));
            SettingsRow::new(format!("{form_id}-{}-row", field.key), &field.label)
                .control(row().w(CONTROL_WIDTH).child(edit))
                .build(app)
        })
        .collect();

    let commit = {
        let (tracker, form_id) = (tracker.clone(), form_id.to_owned());
        move |app: &mut App, tx: &mut Tx| {
            if !form(app, &form_id).secret.text.trim().is_empty() {
                connect(app, tx, &tracker, &form_id, false, add);
            }
        }
    };
    let leave = commit.clone();
    let owned = form_id.to_owned();
    let stored = tracker.connected && !add;
    let hint = if stored { "Stored secret, enter a new value to replace" } else { "Not set" };
    let secret = input(&form_now.secret, tracker.credential.label.clone(), FieldSize::Md)
        .secure()
        .placeholder(t(app, hint, &[]))
        .max_len(4096)
        .disabled(form_now.busy)
        .on_edit(move |app: &mut App| &mut form(app, &owned).secret)
        .on_submit(commit)
        .build(&app.kit)
        .key(format!("{form_id}-secret"));
    let disconnect = stored.then(|| {
        let (owned, form_id) = (tracker.clone(), form_id.to_owned());
        let named = [("tracker", &*tracker.display_name)];
        Button::icon(Icon::X, t(app, "Disconnect {tracker}", &named))
            .key(format!("{form_id}-disconnect"))
            .kind(ButtonKind::GhostDanger)
            .size(ButtonSize::Sm)
            .disabled(form_now.busy)
            .on_press(move |app, tx| connect(app, tx, &owned, &form_id, true, false))
            .build(app)
    });
    let control = row()
        .w(CONTROL_WIDTH)
        .gap(8.0)
        .items_center()
        .child(row().grow(1.0).w(0.0).child(secret))
        .children(disconnect)
        .on_focus_within_change(move |app: &mut App, inside: bool, tx: &mut Tx| {
            if !inside {
                leave(app, tx);
            }
        });
    let failure = form_now.failure.as_ref().map(|why| problem(app, why));
    let line = SettingsRow::new(format!("{form_id}-secret-row"), &tracker.credential.label)
        .status(col().gap(4.0).items_start().child(about).children(failure))
        .control(control);
    rows.push(line.build(app));
    rows
}

fn details(app: &App, trackers: &Trackers, tracker: &Tracker, id: &str, can_add: bool) -> El {
    let help = tracker.credential.help_url.as_ref();
    let about = row()
        .gap(6.0)
        .items_center()
        .child(muted(app, t(app, "Stored on the server.", &[])))
        .children(help.map(|url| link(app, &t(app, "Create one", &[]), url)));
    let mut rows = credential(app, tracker, id, false, about);
    if tracker.is_usable() {
        rows.extend(projects(app, trackers, tracker));
    }
    if can_add {
        rows.extend(another_account(app, tracker, &format!("{id}-add")));
    }
    let lines = rows.into_iter().enumerate().flat_map(|(index, line)| {
        let key = format!("{id}-line-{index}");
        [(index > 0).then(|| settings_line(app).key(key)), Some(line)]
    });
    col().w_full().pb(8.0).children(lines.flatten())
}

fn projects(app: &App, trackers: &Trackers, tracker: &Tracker) -> Vec<El> {
    let source_control = app.get::<super::SourceControl>();
    let Some(environment) = &source_control.environment else { return Vec::new() };
    if tracker.scopes.is_empty() && trackers.linked(tracker) == 0 {
        return Vec::new();
    }
    let projects = app.get::<Store>().projects().filter(|(id, _)| *id == environment);
    let mut projects: Vec<_> = projects.map(|(_, project)| project).collect();
    if projects.is_empty() {
        return Vec::new();
    }
    projects.sort_by_key(|project| project.title.to_lowercase());
    let line = "Pick one or more {tracker} {scope}s for each project. Their issues list beside the \
                repository's own, and agents file new issues in the first one unless asked for \
                another.";
    let named = [("tracker", &*tracker.display_name), ("scope", &*tracker.scope_noun)];
    let id = tracker.id();
    let head = SettingsRow::new(format!("{id}-projects"), t(app, "Projects", &[]))
        .description(t(app, line, &named))
        .build(app);
    let rows = projects.into_iter().map(|project| {
        let held = source_control.picks.get(&(id.clone(), project.id.to_string())).cloned();
        let bound = held.unwrap_or_else(|| tracker.bound(trackers.binding(&project.id)));
        let name = |key: &String| {
            let known = tracker.scopes.iter().find(|scope| scope.key == *key);
            known.map_or_else(|| key.clone(), |scope| scope.name.clone())
        };
        let shown = match bound.as_slice() {
            [] => t(app, "Not bound", &[]),
            bound => bound.iter().map(name).collect::<Vec<_>>().join(", "),
        };
        let named = [
            ("tracker", &*tracker.display_name),
            ("scope", &*tracker.scope_noun),
            ("project", &*project.title),
        ];
        let trigger = Button::new(shown)
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .chevron()
            .fill_width()
            .disabled(!source_control.picks.is_empty())
            .build(app)
            .label(t(app, "{tracker} {scope} for {project}", &named));
        let gone = bound.iter().filter(|key| !tracker.scopes.iter().any(|it| it.key == **key));
        let gone = gone.map(|key| Scope { key: key.clone(), name: key.clone() });
        let options: Vec<_> = tracker.scopes.iter().cloned().chain(gone).collect();
        let full = bound.len() > MAX_MORE_SCOPES;
        let picker = menu(app, &format!("{id}-scopes-{}", project.id), trigger, |menu| {
            options.iter().fold(menu, |menu, scope| {
                let on = bound.contains(&scope.key);
                let (tracker, project) = (tracker.clone(), project.id.to_string());
                let key = scope.key.clone();
                let item = MenuItem::new(format!("{} ({})", scope.name, scope.key))
                    .key(&*scope.key)
                    .checked(on)
                    .disabled(full && !on)
                    .keep_open()
                    .on_select(move |app, tx| pick(app, tx, &tracker, &project, &key));
                menu.item(item)
            })
        });
        SettingsRow::new(format!("{id}-project-{}", project.id), project.title.to_string())
            .control(row().w(CONTROL_WIDTH).child(picker))
            .build(app)
    });
    std::iter::once(head).chain(rows).collect()
}

fn another_account(app: &App, tracker: &Tracker, form_id: &str) -> Vec<El> {
    let named = [("tracker", &*tracker.display_name)];
    let shown = app.get::<super::SourceControl>().forms.get(form_id).is_some_and(|it| it.shown);
    if shown {
        let about = muted(app, t(app, "For the new {tracker} account.", &named));
        return credential(app, tracker, form_id, true, about);
    }
    let owned = form_id.to_owned();
    let add = Button::new(t(app, "Add account", &[]))
        .key(format!("{form_id}-open"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .lead(Icon::Plus)
        .on_press(move |app, tx| {
            form(app, &owned).shown = true;
            tx.animated();
        });
    let line = t(app, "Connect a second {tracker} workspace or user.", &named);
    let row = SettingsRow::new(format!("{form_id}-row"), t(app, "Another account", &[]))
        .description(line)
        .control(add.build(app));
    vec![row.build(app)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_keep_their_order_and_name_the_account() {
        let bound = after_pick(&["ENG".into(), "OPS".into()], "WEB");
        assert_eq!(bound, ["ENG", "OPS", "WEB"]);
        assert_eq!(after_pick(&bound, "ENG"), ["OPS", "WEB"]);
        let mut tracker = Tracker { tracker: "linear".into(), ..Tracker::default() };
        assert_eq!(
            bind_input(&tracker, "p", &bound),
            json!({"projectId": "p", "binding":
                {"tracker": "linear", "scope": "ENG", "additionalScopes": ["OPS", "WEB"]}})
        );
        tracker.account_id = Some("a".into());
        assert_eq!(
            bind_input(&tracker, "p", &[]),
            json!({"projectId": "p", "binding": null, "accountId": "a"})
        );
    }
}
