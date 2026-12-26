//! Runs Set up for the welcome page's agents. Set up queues agents and installs each one at once;
//! the page opens the first queued agent that still needs work, and its sign-in starts by itself
//! when that step comes up. Everything here moves on when the server reports something new, so a
//! step can end minutes after the click that asked for it.

use std::collections::HashMap;
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::server::{self, ProviderInstance, ServerProvider};
use t3_prefs::t;
use t3_ui::{Toast, after, toast};

use crate::agents;
use crate::steps::{Auth, AuthPhase, Install, Marks, Phase, phase};
use crate::welcome::Welcome;

/// How long an agent's status may take to show that a step worked.
const SETTLE: Duration = Duration::from_secs(45);
const MAX_PASSES: u8 = 4;

#[derive(Default)]
pub struct Setup {
    /// The agents Set up and Set up all asked for, in order.
    pub queue: Vec<String>,
    pub agents: HashMap<String, Agent>,
}

#[derive(Default)]
pub struct Agent {
    pub preparing: bool,
    /// Counts Set up runs, so a reply to a cancelled one is not taken for the current one.
    run: u32,
    passes: u8,
    /// The phase the agent's status has to leave before the next step.
    leaving: Option<Phase>,
    waiting: bool,
    /// The install this page's latest start began. Every account of an agent shares one stream,
    /// which can still hold the previous install right after a start.
    pub install: Option<Install>,
    install_seen: bool,
    pub install_error: Option<String>,
    install_feed: Option<Subscription>,
    latest_install: Option<Install>,

    pub auth: Option<Auth>,
    pub auth_error: Option<String>,
    auth_feed: Option<Subscription>,
    /// Counts stopped sign-ins, so work that resumes after one does not go on.
    attempt: u32,
    begun: bool,
    pub starting: bool,
    pub sign_in_error: Option<String>,
    /// The way to sign in picked under Other ways to sign in.
    pub method: Option<String>,

    /// What belongs to one sign-in and never carries to the next.
    pub form: Form,
    pub show_command: bool,
}

#[derive(Default)]
pub struct Form {
    flow: Option<String>,
    pub marks: Marks,
    pub fields: Vec<TextEdit>,
    pub pending: bool,
    pub error: Option<String>,
    /// A sign-in page that could not be opened, for the person to copy instead.
    pub unopened: Option<String>,
    pub other_ways: bool,
}

fn environment(app: &App) -> Option<EnvironmentId> {
    app.get::<Welcome>().environment.clone()
}

pub fn agent<'a>(app: &'a mut App, id: &str) -> &'a mut Agent {
    app.get_mut::<Welcome>().setup.agents.entry(id.to_owned()).or_default()
}

/// What Set up does next for an agent. With no sign-in command to show, such as Antigravity on an
/// older server, Settings signs in.
pub fn phase_of(app: &App, environment: &str, provider: &ServerProvider) -> Phase {
    let settings = agents::loaded_settings(app, environment);
    let locked = agents::mode_is_locked(app, environment, &provider.driver);
    match phase(provider, settings, locked) {
        Phase::TerminalSignIn if command_for(app, environment, provider).is_none() => Phase::Done,
        phase => phase,
    }
}

/// What to run in a terminal for this agent: the vendor's installer, or the CLI's own sign-in.
pub fn command_for(app: &App, environment: &str, provider: &ServerProvider) -> Option<String> {
    let settings = agents::loaded_settings(app, environment)?;
    let os = agents::platform(app, environment);
    if provider.installed {
        agents::login_command(provider, settings, os)
    } else {
        agents::install_command(&provider.driver, os).map(str::to_owned)
    }
}

fn first_class(app: &App, environment: &str) -> Vec<ServerProvider> {
    let settings = agents::loaded_settings(app, environment);
    let groups = agents::group(agents::allowed(app, environment), settings);
    groups.first_class.into_iter().cloned().collect()
}

/// The agent open on the page: the first one queued that still needs work.
pub fn open_agent(app: &App) -> Option<String> {
    let welcome = app.get::<Welcome>();
    let environment = welcome.environment.as_ref()?;
    let needs_work = |id: &&String| {
        let provider = server::provider(app, environment, id);
        provider.is_some_and(|it| phase_of(app, environment, it) != Phase::Done)
    };
    welcome.setup.queue.iter().find(needs_work).cloned()
}

/// Takes every step the latest status allows.
pub fn advance(app: &mut App, tx: &mut Tx) {
    let Some(home) = environment(app) else { return };
    let providers = first_class(app, &home);
    for provider in &providers {
        follow(app, &home, provider);
    }
    let finished: Vec<String> = providers
        .iter()
        .filter(|provider| phase_of(app, &home, provider) == Phase::Done)
        .map(|provider| provider.instance_id.clone())
        .collect();
    app.get_mut::<Welcome>().setup.queue.retain(|id| !finished.contains(id));
    for provider in &providers {
        prepare(app, tx, &home, provider);
    }
    let Some(open) = open_agent(app) else { return };
    let Some(provider) = providers.iter().find(|it| it.instance_id == open) else { return };
    let ready = phase_of(app, &home, provider) == Phase::SignIn;
    let agent = agent(app, &open);
    let idle = agent.auth.as_ref().is_some_and(|auth| !auth.is_running());
    if ready && idle && !agent.begun {
        agent.begun = true;
        start_sign_in(app, &open);
    }
}

/// Queues agents in the order given and starts their installs at once.
pub fn start(app: &mut App, tx: &mut Tx, ids: &[String]) {
    for id in ids {
        let setup = &mut app.get_mut::<Welcome>().setup;
        if !setup.queue.contains(id) {
            setup.queue.push(id.clone());
            agent(app, id).begun = false;
        }
        run(app, id);
    }
    advance(app, tx);
}

pub fn retry_install(app: &mut App, tx: &mut Tx, id: &str) {
    run(app, id);
    advance(app, tx);
}

fn run(app: &mut App, id: &str) {
    let agent = agent(app, id);
    if !agent.preparing {
        agent.preparing = true;
        agent.run += 1;
        agent.passes = 0;
        agent.leaving = None;
        agent.waiting = true;
    }
}

/// Stops the agent's install or sign-in and closes it, which opens the next queued agent.
pub fn cancel(app: &mut App, tx: &mut Tx, id: &str) {
    app.get_mut::<Welcome>().setup.queue.retain(|queued| queued != id);
    let agent = agent(app, id);
    agent.run += 1;
    agent.preparing = false;
    agent.waiting = false;
    let running = agent.install.take().filter(Install::is_running);
    if let Some(operation) = running.and_then(|install| install.operation_id) {
        cancel_install(app, id, &operation);
    }
    stop_sign_in(app, id, |_, _, _| {});
    advance(app, tx);
}

/// Turns the agent on and installs it, one step for each status that arrives.
fn prepare(app: &mut App, tx: &mut Tx, home: &EnvironmentId, provider: &ServerProvider) {
    let id = &provider.instance_id;
    let next = phase_of(app, home, provider);
    let agent = agent(app, id);
    // The first status after a step can still be the old one.
    if !agent.waiting || next == Phase::Wait || agent.leaving == Some(next) {
        return;
    }
    agent.waiting = false;
    agent.passes += 1;
    let over = agent.passes > MAX_PASSES;
    let run = agent.run;
    match next {
        Phase::TurnOn if !over => {
            let leave_chatgpt = !agents::mode_is_locked(app, home, &provider.driver);
            let id = id.clone();
            turn_on(app, tx, home, provider, leave_chatgpt, move |app, tx, saved| {
                if self::agent(app, &id).run == run {
                    settle(app, tx, &id, Phase::TurnOn, saved);
                }
            });
        }
        Phase::Install if !over => install(app, home, id, run),
        _ => agent.preparing = false,
    }
}

/// A step ended. Waits for the agent's status to show it, or ends the run.
fn settle(app: &mut App, tx: &mut Tx, id: &str, step: Phase, worked: bool) {
    let agent = agent(app, id);
    agent.preparing = worked;
    agent.waiting = worked;
    agent.leaving = Some(step);
    if worked {
        let (run, pass, id) = (agent.run, agent.passes, id.to_owned());
        after(app, SETTLE, move |app, _| {
            let agent = self::agent(app, &id);
            if agent.waiting && (agent.run, agent.passes) == (run, pass) {
                agent.waiting = false;
                agent.preparing = false;
            }
        });
    }
    advance(app, tx);
}

/// Saves the account as on, then has the server look at it again. `then` hears whether it saved.
pub fn turn_on(
    app: &mut App,
    tx: &mut Tx,
    home: &EnvironmentId,
    provider: &ServerProvider,
    leave_chatgpt: bool,
    then: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    let saved = server::settings(app, home).provider_instances.get(&provider.instance_id).cloned();
    let fresh = || ProviderInstance { driver: provider.driver.clone(), ..Default::default() };
    let instance = agents::turned_on(saved.unwrap_or_else(fresh), leave_chatgpt);
    let id = provider.instance_id.clone();
    let mutation = json!({"operation": "upsert", "instanceId": id, "instance": instance});
    // Not `server::set_provider_instance`: the check below has to wait until this one is saved.
    let payload = json!({"patch": {}, "providerInstanceMutation": mutation});
    let (home, name) = (home.clone(), agents::name(provider));
    let imports = agents::is_import_source(&provider.driver);
    app.call(&home.clone(), "server.updateSettings", payload, move |app, tx, result| {
        let worked = result.is_ok();
        match result {
            Ok(_) => {
                refresh(app, &home, Some(&id));
                // The project scan reads only agents that are on, so this can find more history.
                if imports {
                    crate::import::scan(app);
                }
            }
            Err(RpcError::Interrupted) => {}
            Err(error) => {
                let title = t(app, "Could not turn on {agent}", &[("agent", name.as_str().into())]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        }
        then(app, tx, worked);
    });
    tx.animated();
}

/// Has the server check one agent again, or all of them.
pub fn refresh(app: &App, environment: &str, id: Option<&str>) {
    let payload = id.map_or(json!({}), |id| json!({"instanceId": id}));
    app.call(environment, "server.refreshProviders", payload, |_, _, _| {});
}

fn install(app: &mut App, home: &EnvironmentId, id: &str, run: u32) {
    let agent = agent(app, id);
    agent.install = None;
    agent.install_error = None;
    agent.install_seen = false;
    // The server picks an install stream when it is subscribed, and Set up can have moved Codex to
    // the CLI's installer since then.
    agent.install_feed = None;
    agent.latest_install = None;
    follow_install(app, home, id);
    let (home, id) = (home.clone(), id.to_owned());
    let payload = json!({"instanceId": id});
    app.call(&home.clone(), "provider.install.start", payload, move |app, tx, result| {
        let current = self::agent(app, &id).run == run;
        let started = result.and_then(|value| {
            serde_json::from_value::<Install>(value.clone()).map_err(|_| RpcError::Defect(value))
        });
        match started {
            // Set up was cancelled while this was starting, so the cancel could not see it.
            Ok(install) if !current => {
                let taken_over = self::agent(app, &id).preparing;
                let operation = install.is_running().then_some(install.operation_id).flatten();
                if let Some(operation) = operation.filter(|_| !taken_over) {
                    cancel_install(app, &id, &operation);
                }
            }
            Ok(install) => {
                let agent = self::agent(app, &id);
                agent.install = Some(install);
                tx.animated();
                watch_install(app, tx, &id);
            }
            Err(_) if !current => {}
            Err(error) => {
                let failure = match error {
                    RpcError::Interrupted => None,
                    error => Some(reason(app, &error, "Could not install.")),
                };
                self::agent(app, &id).install_error = failure;
                tx.animated();
                settle(app, tx, &id, Phase::Install, false);
            }
        }
    });
}

/// Moves on once the install this page started has ended.
fn watch_install(app: &mut App, tx: &mut Tx, id: &str) {
    let agent = agent(app, id);
    let Some(started) = &agent.install else { return };
    let latest = agent.latest_install.as_ref();
    let outcome = match latest {
        Some(latest) if latest.operation_id == started.operation_id => {
            agent.install_seen = true;
            agent.install = Some(latest.clone());
            latest.outcome()
        }
        // The stream can go back to another install once this one ends, so its end can be missed.
        // The agent's status then says whether it is there.
        Some(_) if agent.install_seen => Some(true),
        _ => started.outcome(),
    };
    let Some(worked) = outcome.filter(|_| agent.preparing && !agent.waiting) else { return };
    // A finished install leaves the row to the agent's status; a failed one keeps its message.
    if worked {
        agent.install = None;
        if let Some(home) = environment(app) {
            refresh(app, &home, Some(id));
        }
    }
    settle(app, tx, id, Phase::Install, worked);
}

fn cancel_install(app: &App, id: &str, operation: &str) {
    let Some(home) = environment(app) else { return };
    let payload = json!({"instanceId": id, "operationId": operation});
    app.call(&home, "provider.install.cancel", payload, |_, _, _| {});
}

/// Keeps the agent's install and sign-in live while the page is open.
fn follow(app: &mut App, home: &EnvironmentId, provider: &ServerProvider) {
    let id = &provider.instance_id;
    if agents::can(provider, "canInstall") == Some(true) {
        follow_install(app, home, id);
    }
    if agents::can(provider, "canAuthenticate") == Some(true) {
        follow_auth(app, home, id);
    }
}

fn follow_install(app: &mut App, home: &EnvironmentId, id: &str) {
    if agent(app, id).install_feed.is_some() {
        return;
    }
    let (owned, payload) = (id.to_owned(), json!({"instanceId": id}));
    let feed = app.subscribe(home, "provider.install.subscribe", payload, move |app, tx, event| {
        let StreamEvent::Values(values) = event else { return };
        let Some(state) = values.into_iter().rev().find_map(read) else { return };
        agent(app, &owned).latest_install = Some(state);
        watch_install(app, tx, &owned);
    });
    agent(app, id).install_feed = feed;
}

fn follow_auth(app: &mut App, home: &EnvironmentId, id: &str) {
    if agent(app, id).auth_feed.is_some() {
        return;
    }
    let (owned, payload) = (id.to_owned(), json!({"instanceId": id}));
    let feed =
        app.subscribe(
            home,
            "provider.auth.subscribe",
            payload,
            move |app, tx, event| match event {
                StreamEvent::Values(values) => {
                    if let Some(state) = values.into_iter().rev().find_map(read) {
                        show_auth(app, tx, &owned, state);
                    }
                }
                StreamEvent::End(Err(error)) => {
                    agent(app, &owned).auth_error = Some(reason(app, &error, "Could not sign in."));
                }
                StreamEvent::End(Ok(())) => {}
            },
        );
    agent(app, id).auth_feed = feed;
}

fn read<T: serde::de::DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

fn show_auth(app: &mut App, tx: &mut Tx, id: &str, state: Auth) {
    let agent = agent(app, id);
    if agent.form.flow != state.flow_id {
        agent.form = Form { flow: state.flow_id.clone(), ..Form::default() };
    }
    if agent.auth.as_ref() != Some(&state) {
        tx.animated();
    }
    agent.auth = Some(state);
    agent.auth_error = None;
    advance(app, tx);
}

/// Loads the sign-in state again after it failed to.
pub fn retry_auth(app: &mut App, tx: &mut Tx, id: &str) {
    let agent = agent(app, id);
    agent.auth_feed = None;
    agent.auth_error = None;
    advance(app, tx);
}

pub fn start_sign_in(app: &mut App, id: &str) {
    let Some(home) = environment(app) else { return };
    let local = app.environments.get(&home).is_some_and(|it| is_local(&it.http_base));
    let agent = agent(app, id);
    agent.starting = true;
    agent.sign_in_error = None;
    let attempt = agent.attempt;
    let mode = if local { "server" } else { "client" };
    let mut payload = json!({"instanceId": id, "callbackMode": mode});
    if let Some(method) = &agent.method {
        payload["methodId"] = method.as_str().into();
    }
    let id = id.to_owned();
    app.call(&home, "provider.auth.start", payload, move |app, tx, result| {
        tx.animated();
        let agent = self::agent(app, &id);
        if agent.attempt != attempt {
            // It was stopped while it was starting, so the stop could not see its flow.
            let started = result.ok().and_then(read::<Auth>).filter(Auth::is_running);
            let flow = started.and_then(|state| state.flow_id);
            if let Some(flow) = flow.filter(|_| !agent.starting) {
                cancel_auth(app, &id, &flow, |_, _, _| {});
            }
            return;
        }
        agent.starting = false;
        match result {
            Ok(state) => {
                if let Some(state) = read::<Auth>(state) {
                    // The subscription may have already delivered this flow's question.
                    let stale = state.phase == AuthPhase::Starting
                        && agent.auth.as_ref().is_some_and(|auth| {
                            auth.flow_id == state.flow_id && auth.interaction.is_some()
                        });
                    if !stale {
                        show_auth(app, tx, &id, state);
                    }
                }
            }
            Err(RpcError::Interrupted) => {}
            Err(error) => {
                let name = environment(app)
                    .and_then(|home| server::provider(app, &home, &id).map(agents::name))
                    .unwrap_or_default();
                let fallback = t(
                    app,
                    "Could not start sign-in to {agent}.",
                    &[("agent", name.as_str().into())],
                );
                self::agent(app, &id).sign_in_error = Some(detail(&error).unwrap_or(fallback));
            }
        }
    });
}

/// Whether a sign-in page on this computer can call back to the server directly.
fn is_local(http_base: &str) -> bool {
    let url = url::Url::parse(http_base).ok();
    match url.as_ref().and_then(url::Url::host) {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

fn cancel_auth(
    app: &App,
    id: &str,
    flow: &str,
    then: impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + Send + 'static,
) {
    let Some(home) = environment(app) else { return };
    let payload = json!({"instanceId": id, "flowId": flow});
    app.call(&home, "provider.auth.cancel", payload, move |app, tx, result| {
        then(app, tx, result.map(|_| ()));
    });
}

/// `then` hears why the running sign-in did not stop, or `None` once nothing runs.
fn stop_sign_in(
    app: &mut App,
    id: &str,
    then: impl FnOnce(&mut App, &mut Tx, Option<String>) + Send + 'static,
) {
    let agent = agent(app, id);
    agent.attempt += 1;
    agent.starting = false;
    let running = agent.auth.as_ref().filter(|auth| auth.is_running());
    let Some(flow) = running.and_then(|auth| auth.flow_id.clone()) else {
        if let Some(handle) = app.handle.clone() {
            handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, None));
        }
        return;
    };
    cancel_auth(app, id, &flow, move |app, tx, result| {
        let failure = match result {
            Ok(()) | Err(RpcError::Interrupted) => None,
            Err(error) => Some(reason(app, &error, "Could not sign in. Try again.")),
        };
        then(app, tx, failure);
    });
}

/// Restarts the sign-in another way, such as with an API key instead of the browser.
pub fn switch_method(app: &mut App, id: &str, method: String) {
    let owned = id.to_owned();
    stop_sign_in(app, id, move |app, tx, failure| {
        tx.animated();
        let agent = agent(app, &owned);
        match failure {
            Some(failure) => agent.sign_in_error = Some(failure),
            None => {
                agent.method = Some(method);
                start_sign_in(app, &owned);
            }
        }
    });
}

/// Answers the running sign-in: a pasted code, credentials or a consent.
pub fn answer(app: &mut App, tx: &mut Tx, id: &str, method: &'static str, mut payload: Value) {
    let Some(home) = environment(app) else { return };
    let form = &mut agent(app, id).form;
    let Some(flow) = form.flow.clone().filter(|_| !form.pending) else { return };
    form.pending = true;
    form.error = None;
    tx.animated();
    payload["instanceId"] = id.into();
    payload["flowId"] = flow.as_str().into();
    let id = id.to_owned();
    app.call(&home, method, payload, move |app, tx, result| {
        let failure = match &result {
            Ok(_) | Err(RpcError::Interrupted) => None,
            Err(error) => Some(reason(app, error, "Could not sign in. Try again.")),
        };
        let form = &mut agent(app, &id).form;
        if form.flow.as_ref() != Some(&flow) {
            return;
        }
        form.pending = false;
        form.error = failure;
        if result.is_ok() {
            form.fields.clear();
        }
        tx.animated();
    });
}

/// The server dropped, taking the feeds with it. They start again once it is back.
pub fn disconnected(app: &mut App) {
    for agent in app.get_mut::<Welcome>().setup.agents.values_mut() {
        agent.install_feed = None;
        agent.auth_feed = None;
    }
}

fn detail(error: &RpcError) -> Option<String> {
    match error {
        RpcError::Failed(value) => {
            let text = value["message"].as_str().or_else(|| value["detail"].as_str());
            text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
        }
        RpcError::Disconnected(_) => Some(error.to_string()),
        RpcError::Defect(_) | RpcError::Interrupted => None,
    }
}

/// What the server said went wrong, or `fallback`.
pub fn reason(app: &App, error: &RpcError, fallback: &str) -> String {
    detail(error).unwrap_or_else(|| t(app, fallback, &[]))
}
