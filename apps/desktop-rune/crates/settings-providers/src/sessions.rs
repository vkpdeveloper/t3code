//! Conversations an ACP agent keeps itself, and where the agent sends its model requests.

use std::collections::HashMap;

use rune::{El, TextEdit, Tx, col, el, row, text};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::server::ServerProvider;
use t3_prefs::{t, t_in};
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, FieldSize, Select, SelectOption, SettingsRow, Toast,
    confirm, font, input, settings_line, toast,
};

use crate::catalog::ACP_REGISTRY;
use crate::instances::Target;

#[derive(Default)]
pub struct Sessions(HashMap<Target, Agent>);

pub fn forget(app: &mut App, env: &EnvironmentId) {
    app.get_mut::<Sessions>().0.retain(|target, _| target.env != *env);
}

#[derive(Default)]
struct Agent {
    project: Option<String>,
    sessions: Vec<Session>,
    next: Option<String>,
    routes: Vec<Route>,
    /// The call that is on its way, one at a time.
    busy: Option<Busy>,
    leaving: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Busy {
    Sessions,
    Import(String),
    Delete(String),
    Routes,
    Route(String),
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    title: Option<String>,
    updated_at: Option<String>,
    imported_thread_id: Option<String>,
    #[serde(default)]
    native_history_pending: bool,
}

impl Session {
    /// One whose history was not copied in full is imported again to finish it.
    fn needs_import(&self) -> bool {
        self.imported_thread_id.is_none() || self.native_history_pending
    }

    fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.session_id)
    }
}

/// A model provider the agent can be pointed at.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Route {
    provider_id: String,
    supported: Vec<String>,
    required: bool,
    current: Option<Current>,
    #[serde(skip)]
    draft: Draft,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Current {
    api_type: String,
    base_url: String,
}

#[derive(Clone, Default)]
struct Draft {
    api_type: String,
    base_url: TextEdit,
    headers: TextEdit,
}

fn agent<'a>(app: &'a mut App, target: &Target) -> &'a mut Agent {
    app.get_mut::<Sessions>().0.entry(target.clone()).or_default()
}

fn flag(provider: &ServerProvider, name: &str) -> bool {
    provider.rest.get("nativeSessions").is_some_and(|native| native[name] == true)
}

fn projects(app: &App, env: &str) -> Vec<(String, String)> {
    let store = app.get::<Store>();
    let here = store.projects().filter(|(id, _)| ***id == *env);
    here.map(|(_, project)| (project.id.to_string(), project.title.clone())).collect()
}

/// The chosen project, or the first.
fn project(app: &App, target: &Target) -> Option<String> {
    let projects = projects(app, &target.env);
    let chosen = app.get::<Sessions>().0.get(target).and_then(|agent| agent.project.as_ref());
    let chosen = chosen.filter(|id| projects.iter().any(|(known, _)| known == *id)).cloned();
    chosen.or_else(|| projects.into_iter().next().map(|(id, _)| id))
}

pub fn view(app: &App, target: &Target, provider: &ServerProvider) -> Vec<El> {
    let can_list = flag(provider, "canList");
    let signs_out = provider.auth.rest.get("canLogout") == Some(&Value::Bool(true))
        && crate::sign_in::setup_flag(provider, "canAuthenticate") != Some(true);
    let routes = provider.rest.get("configurableProviders") == Some(&Value::Bool(true));
    if provider.driver != ACP_REGISTRY || !(can_list || signs_out || routes) {
        return Vec::new();
    }
    let none = Agent::default();
    let agent = app.get::<Sessions>().0.get(target).unwrap_or(&none);
    let mut rows = vec![native(app, target, provider, agent, can_list, signs_out)];
    if routes {
        rows.push(routing(app, target, agent, can_list));
    }
    rows
}

fn project_select(app: &App, target: &Target, agent: &Agent, label: &str) -> El {
    let current = project(app, target).unwrap_or_default();
    let to = target.clone();
    Select::new(target.key("acp-project"), t!(app, label))
        .items(projects(app, &target.env).into_iter().map(|(id, name)| SelectOption::new(id, name)))
        .current(current)
        .width(160.0)
        .disabled(agent.busy.is_some())
        .on_change(move |app, picked, _| {
            let agent = self::agent(app, &to);
            *agent = Agent {
                project: Some(picked.to_owned()),
                leaving: agent.leaving,
                ..Agent::default()
            };
        })
        .build(app)
}

fn native(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    agent: &Agent,
    can_list: bool,
    signs_out: bool,
) -> El {
    let has_project = project(app, target).is_some();
    let mut controls = Vec::new();
    if signs_out {
        let label = if agent.leaving { "Logging out" } else { "Log out" };
        let to = target.clone();
        let leave = Button::new(t!(app, label))
            .key(target.key("acp-log-out"))
            .size(ButtonSize::Sm)
            .disabled(agent.leaving)
            .on_press(move |app, _| log_out(app, &to));
        controls.push(leave.build(app));
    }
    let loading = agent.busy == Some(Busy::Sessions);
    if can_list && has_project {
        controls.push(project_select(app, target, agent, "Project for ACP sessions"));
        let label = match (loading, agent.sessions.is_empty()) {
            (true, _) => "Loading",
            (_, true) => "List sessions",
            _ => "Refresh",
        };
        let to = target.clone();
        let list = Button::new(t!(app, label))
            .key(target.key("acp-list"))
            .size(ButtonSize::Sm)
            .disabled(agent.busy.is_some())
            .on_press(move |app, _| list_sessions(app, &to, None));
        controls.push(list.build(app));
    }
    let mut setting = SettingsRow::new(target.key("acp-sessions"), t!(app, "Native sessions"))
        .description(t!(app, "Resume agent-owned conversations as T3 threads."))
        .control(row().gap(8.0).items_center().flex_wrap().children(controls));
    if can_list && !has_project {
        let words = text(t!(app, "Add a project before importing sessions."));
        setting = setting.status(words.font(font::SMALL).color(app.colors.text_muted).wrap());
    }
    if !can_list || (agent.sessions.is_empty() && agent.next.is_none()) {
        return setting.build(app);
    }
    let lines = agent.sessions.iter().map(|session| line(app, target, provider, agent, session));
    let mut list = col().w_full();
    for line in lines {
        list = list.child(settings_line(app)).child(line);
    }
    let more = agent.next.clone().map(|cursor| {
        let to = target.clone();
        Button::new(t!(app, if loading { "Loading" } else { "Load more" }))
            .key(target.key("acp-more"))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .disabled(agent.busy.is_some())
            .on_press(move |app, _| list_sessions(app, &to, Some(&cursor)))
            .build(app)
    });
    setting.below(col().w_full().gap(6.0).items_start().child(list).children(more)).build(app)
}

fn line(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    agent: &Agent,
    session: &Session,
) -> El {
    let c = &app.colors;
    let id = &session.session_id;
    let can_import = flag(provider, "canLoad") || flag(provider, "canResume");
    let importing = agent.busy == Some(Busy::Import(id.clone()));
    let label = if !session.needs_import() {
        t!(app, "Imported")
    } else if importing {
        t!(app, "Importing")
    } else {
        t_in(app, "verb", "Import", &[])
    };
    let (to, wanted) = (target.clone(), session.clone());
    let import = Button::new(label)
        .key(target.key(&format!("import-{id}")))
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .disabled(!can_import || !session.needs_import() || agent.busy.is_some())
        .on_press(move |app, _| import(app, &to, &wanted));
    let delete = flag(provider, "canDelete").then(|| {
        let deleting = agent.busy == Some(Busy::Delete(id.clone()));
        let label = if deleting {
            t!(app, "Deleting")
        } else {
            t_in(app, "verb, deletes a session", "Delete", &[])
        };
        let (to, wanted) = (target.clone(), session.clone());
        Button::new(label)
            .key(target.key(&format!("delete-{id}")))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .disabled(session.imported_thread_id.is_some() || agent.busy.is_some())
            .on_press(move |app, tx| ask_delete(app, tx, &to, &wanted))
            .build(app)
    });
    let words = col()
        .grow(1.0)
        .w(0.0)
        .child(text(session.name()).font(font::SMALL).color(c.text).truncate())
        .child(text(id.as_str()).font(font::MONO).color(c.text_muted).truncate());
    row()
        .key(target.key(&format!("session-{id}")))
        .w_full()
        .py(8.0)
        .gap(12.0)
        .items_center()
        .child(words)
        .child(row().gap(4.0).items_center().child(import.build(app)).children(delete))
}

/// Runs one call for the chosen project, with everything else on hold until it answers. An answer
/// for a project that is no longer chosen is dropped.
fn call(
    app: &mut App,
    target: &Target,
    busy: Busy,
    method: &str,
    fields: Value,
    failed: &'static str,
    done: impl FnOnce(&mut App, &mut Tx, &Target, Value) + Send + 'static,
) {
    let Some(project) = project(app, target) else { return };
    let agent = agent(app, target);
    if agent.busy.is_some() {
        return;
    }
    agent.busy = Some(busy.clone());
    let mut payload = json!({ "instanceId": *target.id, "projectId": project });
    if let (Some(payload), Value::Object(fields)) = (payload.as_object_mut(), fields) {
        payload.extend(fields);
    }
    let to = target.clone();
    app.call(&target.env, method, payload, move |app, tx, reply| {
        let agent = self::agent(app, &to);
        if agent.busy.as_ref() != Some(&busy) {
            return;
        }
        agent.busy = None;
        match reply {
            Ok(value) => done(app, tx, &to, value),
            Err(why) => fail(app, tx, failed, &why),
        }
    });
}

fn fail(app: &mut App, tx: &mut Tx, title: &str, why: &RpcError) {
    toast(app, tx, Toast::error(t!(app, title)).description(why.to_string()));
}

fn log_out(app: &mut App, target: &Target) {
    agent(app, target).leaving = true;
    let to = target.clone();
    let payload = json!({ "instanceId": *target.id });
    app.call(&target.env, "server.logoutAcpRegistry", payload, move |app, tx, reply| {
        let agent = agent(app, &to);
        agent.leaving = false;
        match reply {
            Ok(_) => {
                agent.sessions.clear();
                agent.next = None;
            }
            Err(why) => fail(app, tx, "Could not log out of ACP agent", &why),
        }
    });
}

fn list_sessions(app: &mut App, target: &Target, cursor: Option<&str>) {
    let more = cursor.is_some();
    let fields = cursor.map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
    let method = "server.listAcpRegistrySessions";
    let failed = "Could not list ACP sessions";
    call(app, target, Busy::Sessions, method, fields, failed, move |app, tx, to, mut value| {
        let found: Vec<Session> =
            serde_json::from_value(value["sessions"].take()).unwrap_or_default();
        let agent = agent(app, to);
        if !more {
            agent.sessions.clear();
        }
        let known =
            |new: &Session, old: &[Session]| old.iter().any(|s| s.session_id == new.session_id);
        for session in found {
            if !known(&session, &agent.sessions) {
                agent.sessions.push(session);
            }
        }
        agent.next = value["nextCursor"].as_str().map(str::to_owned);
        tx.animated();
    });
}

fn import(app: &mut App, target: &Target, session: &Session) {
    let id = session.session_id.clone();
    let mut fields = json!({ "sessionId": id });
    if let Some(title) = &session.title {
        fields["title"] = title.as_str().into();
    }
    if let Some(at) = &session.updated_at {
        fields["updatedAt"] = at.as_str().into();
    }
    let method = "server.importAcpRegistrySession";
    let failed = "Could not import ACP session";
    call(
        app,
        target,
        Busy::Import(id.clone()),
        method,
        fields,
        failed,
        move |app, tx, to, value| {
            let mut sessions = agent(app, to).sessions.iter_mut();
            if let Some(session) = sessions.find(|session| session.session_id == id) {
                session.imported_thread_id = value["threadId"].as_str().map(str::to_owned);
                session.native_history_pending = false;
            }
            let title = if value["imported"] == true {
                t!(app, "ACP session imported")
            } else {
                t!(app, "ACP session already imported")
            };
            toast(app, tx, Toast::success(title));
        },
    );
}

fn ask_delete(app: &mut App, tx: &mut Tx, target: &Target, session: &Session) {
    let words = "Permanently delete native ACP session \"{session}\"?";
    let title = t!(app, words, session = session.name());
    let (to, id) = (target.clone(), session.session_id.clone());
    let question =
        Confirm::new(title).action(t!(app, "Delete")).danger().on_confirm(move |app, _| {
            let fields = json!({ "sessionId": id });
            let method = "server.deleteAcpRegistrySession";
            let failed = "Could not delete ACP session";
            let gone = id.clone();
            call(
                app,
                &to,
                Busy::Delete(id.clone()),
                method,
                fields,
                failed,
                move |app, tx, to, _| {
                    agent(app, to).sessions.retain(|session| session.session_id != gone);
                    tx.animated();
                },
            );
        });
    confirm(app, tx, question);
}

fn routing(app: &App, target: &Target, agent: &Agent, can_list: bool) -> El {
    let to = target.clone();
    let label = match (&agent.busy, agent.routes.is_empty()) {
        (Some(Busy::Routes), _) => "Loading",
        (_, true) => "List providers",
        _ => "Refresh",
    };
    let list = Button::new(t!(app, label))
        .key(target.key("acp-routes"))
        .size(ButtonSize::Sm)
        .disabled(agent.busy.is_some() || project(app, target).is_none())
        .on_press(move |app, _| list_routes(app, &to, None));
    let choose = (!can_list && projects(app, &target.env).len() > 1)
        .then(|| project_select(app, target, agent, "Project for ACP providers"));
    let setting = SettingsRow::new(target.key("acp-routing"), t!(app, "Agent providers"))
        .description(t!(app, "Configure non-secret routing. Headers are write-only."))
        .control(row().gap(8.0).items_center().children(choose).child(list.build(app)));
    if agent.routes.is_empty() {
        return setting.build(app);
    }
    let mut lines = col().w_full();
    for (index, route) in agent.routes.iter().enumerate() {
        lines = lines.child(settings_line(app)).child(route_form(app, target, agent, index, route));
    }
    setting.below(lines).build(app)
}

fn draft<'a>(app: &'a mut App, target: &Target, index: usize) -> &'a mut Draft {
    let agent = agent(app, target);
    if agent.routes.len() <= index {
        let blank = Route {
            provider_id: String::new(),
            supported: Vec::new(),
            required: false,
            current: None,
            draft: Draft::default(),
        };
        agent.routes.resize(index + 1, blank);
    }
    &mut agent.routes[index].draft
}

fn route_form(app: &App, target: &Target, agent: &Agent, index: usize, route: &Route) -> El {
    let c = &app.colors;
    let id = &route.provider_id;
    let busy = agent.busy.is_some();
    let state = match &route.current {
        None => t_in(app, "ACP provider status", "Disabled", &[]),
        Some(_) => t!(app, "Configured"),
    };
    let state = if route.required { format!("{state} · {}", t!(app, "Required")) } else { state };
    let saving = agent.busy == Some(Busy::Route(id.clone()));
    let label = if saving { t!(app, "Saving") } else { t_in(app, "verb", "Save", &[]) };
    let incomplete = route.draft.api_type.is_empty() || route.draft.base_url.text.is_empty();
    let to = target.clone();
    let save = Button::new(label)
        .key(target.key(&format!("route-{id}-save")))
        .size(ButtonSize::Xs)
        .disabled(busy || incomplete)
        .on_press(move |app, tx| save_route(app, tx, &to, index));
    let disable = (!route.required && route.current.is_some()).then(|| {
        let (to, id) = (target.clone(), id.clone());
        Button::new(t!(app, "Disable"))
            .key(target.key(&format!("route-{id}-disable")))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .disabled(busy)
            .on_press(move |app, tx| ask_disable(app, tx, &to, &id))
            .build(app)
    });
    let name = col()
        .grow(1.0)
        .w(0.0)
        .child(text(id.as_str()).font(font::SMALL_MEDIUM).color(c.text).truncate())
        .child(text(state).font(font::TINY).color(c.text_muted));
    let head =
        row().w_full().gap(8.0).items_center().child(name).child(save.build(app)).children(disable);

    let to = target.clone();
    let supported = route.supported.iter().map(|protocol| SelectOption::new(protocol, protocol));
    let protocol = Select::new(
        target.key(&format!("route-{id}-protocol")),
        t!(app, "{provider} protocol", provider = id),
    )
    .items(supported)
    .current(route.draft.api_type.as_str())
    .size(FieldSize::Sm)
    .width(144.0)
    .disabled(busy)
    .on_change(move |app, picked, _| draft(app, &to, index).api_type = picked.to_owned());
    let to = target.clone();
    let url =
        input(&route.draft.base_url, t!(app, "{provider} base URL", provider = id), FieldSize::Sm)
            .placeholder("https://api.example.com")
            .disabled(busy)
            .on_edit(move |app: &mut App| &mut draft(app, &to, index).base_url)
            .build(&app.kit)
            .key(target.key(&format!("route-{id}-url")));
    let to = target.clone();
    let example = "{\"Authorization\":\"Bearer …\"}";
    let headers = input(
        &route.draft.headers,
        t!(app, "{provider} write-only headers JSON", provider = id),
        FieldSize::Sm,
    )
    .placeholder(t!(app, "Write-only headers JSON, e.g. {example}", example = example))
    .secure()
    .disabled(busy)
    .on_edit(move |app: &mut App| &mut draft(app, &to, index).headers)
    .build(&app.kit)
    .key(target.key(&format!("route-{id}-headers")));
    let line =
        row().w_full().gap(8.0).child(protocol.build(app)).child(el().grow(1.0).w(0.0).child(url));
    col()
        .key(target.key(&format!("route-{id}")))
        .w_full()
        .py(12.0)
        .gap(8.0)
        .child(head)
        .child(line)
        .child(headers)
}

/// `saved` is the route that was just written; what is typed into the others stays.
fn list_routes(app: &mut App, target: &Target, saved: Option<String>) {
    let method = "server.listAcpRegistryProviders";
    let failed = "Could not list ACP providers";
    call(app, target, Busy::Routes, method, json!({}), failed, move |app, tx, to, mut value| {
        let found: Vec<Route> =
            serde_json::from_value(value["providers"].take()).unwrap_or_default();
        let agent = agent(app, to);
        let before = std::mem::take(&mut agent.routes);
        let fresh = |route: &Route| Draft {
            api_type: match &route.current {
                Some(current) => current.api_type.clone(),
                None => route.supported.first().cloned().unwrap_or_default(),
            },
            base_url: TextEdit::new(route.current.as_ref().map_or("", |it| it.base_url.as_str())),
            headers: TextEdit::default(),
        };
        let kept = |route: &Route| {
            let keeps = saved.as_ref().is_some_and(|saved| *saved != route.provider_id);
            let old = before.iter().find(|old| keeps && old.provider_id == route.provider_id);
            old.map_or_else(|| fresh(route), |old| old.draft.clone())
        };
        agent.routes =
            found.into_iter().map(|route| Route { draft: kept(&route), ..route }).collect();
        tx.animated();
    });
}

/// The headers typed as JSON; `None` leaves the saved ones alone.
fn headers(typed: &str) -> Result<Option<Map<String, Value>>, String> {
    if typed.trim().is_empty() {
        return Ok(None);
    }
    match serde_json::from_str(typed) {
        Err(why) => Err(why.to_string()),
        Ok(Value::Object(headers)) if headers.values().all(Value::is_string) => Ok(Some(headers)),
        Ok(_) => Err("Headers must be a JSON object with string values.".into()),
    }
}

fn save_route(app: &mut App, tx: &mut Tx, target: &Target, index: usize) {
    let Some(route) = agent(app, target).routes.get(index).cloned() else { return };
    let headers = match headers(&route.draft.headers.text) {
        Ok(headers) => headers,
        Err(why) => {
            let title = t!(app, "Invalid provider headers");
            let why = t!(app, &why);
            return toast(app, tx, Toast::error(title).description(why));
        }
    };
    let mut fields = json!({
        "providerId": route.provider_id,
        "apiType": route.draft.api_type,
        "baseUrl": route.draft.base_url.text.trim(),
    });
    if let Some(headers) = headers {
        fields["headers"] = headers.into();
    }
    let id = route.provider_id;
    let method = "server.setAcpRegistryProvider";
    let failed = "Could not configure ACP provider";
    call(app, target, Busy::Route(id.clone()), method, fields, failed, move |app, _, to, _| {
        list_routes(app, to, Some(id));
    });
}

fn ask_disable(app: &mut App, tx: &mut Tx, target: &Target, id: &str) {
    let title = t!(app, "Disable ACP provider \"{provider}\"?", provider = id);
    let (to, id) = (target.clone(), id.to_owned());
    let question =
        Confirm::new(title).action(t!(app, "Disable")).danger().on_confirm(move |app, _| {
            let fields = json!({ "providerId": id });
            let method = "server.disableAcpRegistryProvider";
            let failed = "Could not disable ACP provider";
            let route = id.clone();
            call(
                app,
                &to,
                Busy::Route(id.clone()),
                method,
                fields,
                failed,
                move |app, _, to, _| {
                    list_routes(app, to, Some(route));
                },
            );
        });
    confirm(app, tx, question);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_are_an_object_of_strings() {
        assert_eq!(headers("  "), Ok(None));
        assert!(headers(r#"{"Authorization":"Bearer x"}"#).unwrap().is_some());
        assert!(headers(r#"{"Retries":3}"#).is_err());
        assert!(headers("[").is_err());
    }
}
