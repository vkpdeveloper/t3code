//! Adding a provider instance: what has been chosen so far, and saving it.

use std::collections::HashMap;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_ui::{Toast, close, toast};

use crate::catalog::{ACP_REGISTRY, COPILOT, DRIVERS, Driver, find};
use crate::form::Config;
use crate::instances::{IdProblem, Target, id_problem, new_id, taken_ids};
use crate::page;
use crate::policy;
use crate::registry::{self, Agent, Search, text_of};
use crate::variables;

pub const DIALOG: &str = "add-provider";

#[derive(Default)]
pub struct Adding {
    pub draft: Option<Draft>,
    opened: u64,
}

pub struct Draft {
    /// Tells one opening of the dialog from the next.
    pub number: u64,
    pub env: EnvironmentId,
    pub step: usize,
    pub driver: &'static Driver,
    pub identities: HashMap<&'static str, Identity>,
    pub configs: HashMap<&'static str, Config>,
    pub agent: Option<Agent>,
    /// The agent is typed in instead of picked from the registry.
    pub manual: bool,
    pub advanced: bool,
    /// Problems are shown once someone has tried to go on.
    pub tried: bool,
    pub saving: bool,
    /// The instance is saved and its sign-in is showing.
    pub created: Option<Target>,
    pub search: Search,
}

#[derive(Clone, Default)]
pub struct Identity {
    pub label: TextEdit,
    /// `None` follows the label.
    pub id: Option<TextEdit>,
    pub colour: Option<String>,
}

/// What the environment can run and an administrator's policy lets it add.
pub fn drivers(app: &App, env: &str) -> Vec<&'static Driver> {
    let knows = |id: &str| server::providers(app, env).iter().any(|it| it.driver == id);
    let mut offered: Vec<_> = DRIVERS
        .iter()
        .filter(|driver| driver.id != COPILOT || knows(COPILOT))
        .filter(|driver| policy::enable_denial(app, env, driver.id).is_none())
        .collect();
    offered.sort_by_key(|driver| !driver.featured);
    offered
}

pub fn open(app: &mut App, tx: &mut Tx, env: &EnvironmentId) {
    let all = drivers(app, env);
    let rows = crate::instances::rows(app, env);
    let mut named = all.iter().copied().filter(|driver| driver.id != ACP_REGISTRY);
    let first = named
        .clone()
        .find(|d| !rows.iter().any(|row| row.driver() == d.id))
        .or_else(|| named.next())
        .or_else(|| all.first().copied());
    let Some(driver) = first else { return };
    let state = app.get_mut::<Adding>();
    state.opened += 1;
    state.draft = Some(Draft {
        number: state.opened,
        env: env.clone(),
        step: 0,
        driver,
        identities: HashMap::new(),
        configs: HashMap::new(),
        agent: None,
        manual: false,
        advanced: false,
        tried: false,
        saving: false,
        created: None,
        search: Search::default(),
    });
    let number = state.opened;
    t3_ui::open(app, tx, DIALOG);
    if all.iter().any(|driver| driver.id == ACP_REGISTRY) {
        registry::search(app, env, number, false);
    }
}

/// The draft of one opening of the dialog, or nothing once another has replaced it.
pub fn draft_mut(app: &mut App, number: u64) -> Option<&mut Draft> {
    app.get_mut::<Adding>().draft.as_mut().filter(|draft| draft.number == number)
}

/// The instance whose sign-in the dialog shows, which has to be followed too.
pub fn created(app: &App, env: &EnvironmentId) -> Option<Target> {
    let created = app.get::<Adding>().draft.as_ref()?.created.clone();
    created.filter(|target| target.env == *env)
}

impl Draft {
    pub fn is_acp(&self) -> bool {
        self.driver.id == ACP_REGISTRY
    }

    pub fn config(&self) -> Option<&Config> {
        self.configs.get(self.driver.id)
    }

    pub fn is_local(&self) -> bool {
        self.is_acp() && self.manual && text_of(self.config(), "source") == "local"
    }

    pub fn identity(&self) -> Identity {
        let own = self.identities.get(self.driver.id).cloned();
        own.unwrap_or_else(|| Identity {
            label: TextEdit::new(self.driver.label),
            ..Identity::default()
        })
    }

    pub fn identity_mut(&mut self) -> &mut Identity {
        let start = self.identity();
        self.identities.entry(self.driver.id).or_insert(start)
    }

    fn suggestion(&self, app: &App) -> (String, String) {
        let driver = self.driver;
        let id = new_id(driver.id, driver.label, &taken_ids(app, &self.env));
        let name = format!("{}{}", driver.label, id[driver.id.len()..].replace('_', " "));
        (name, id)
    }

    /// The id as typed, or made from the label.
    pub fn id(&self, app: &App) -> String {
        let identity = self.identity();
        match identity.id {
            Some(id) => id.text.trim().to_owned(),
            None => {
                let (name, id) = self.suggestion(app);
                if !self.is_acp() && identity.label.text == name {
                    return id;
                }
                new_id(self.driver.id, &identity.label.text, &taken_ids(app, &self.env))
            }
        }
    }

    pub fn name_problem(&self, app: &App) -> Option<String> {
        let identity = self.identity();
        let name = identity.label.text.trim();
        if name.is_empty() {
            return Some(t!(app, "Enter a name."));
        }
        (name == self.driver.label && self.id(app) != self.driver.id).then(|| {
            t!(app, "T3 Code uses the name {name} for the provider itself. Choose another one for this account.", name = name)
        })
    }

    pub fn id_problem(&self, app: &App) -> Option<String> {
        let id = self.id(app);
        Some(match id_problem(&id, &taken_ids(app, &self.env))? {
            IdProblem::Missing => t!(app, "Enter an ID."),
            IdProblem::TooLong => t!(app, "Use 64 characters or fewer for the ID."),
            IdProblem::Characters => {
                t!(app, "Start the ID with a letter, then use only letters, digits, '-', or '_'.")
            }
            IdProblem::Taken => t!(
                app,
                "Another provider already uses the ID {id}. Choose a different one.",
                id = id
            ),
        })
    }

    pub fn agent_problem(&self, app: &App) -> Option<String> {
        if !self.is_acp() {
            return None;
        }
        if self.is_local() {
            let none = text_of(self.config(), "commandPath").is_empty();
            return none.then(|| t!(app, "Enter the command that starts the agent."));
        }
        let typed = self.manual && !text_of(self.config(), "agentId").is_empty();
        let none = self.agent.is_none() && !typed;
        none.then(|| t!(app, "Select an ACP or configure one manually."))
    }

    pub fn is_busy(&self) -> bool {
        self.saving || self.search.preparing.is_some()
    }

    /// Unsaved variables of a local command, kept under an id no instance can have.
    pub fn variables(&self) -> Target {
        Target::new(&self.env, &format!("new {}", self.number))
    }
}

pub fn choose(app: &mut App, tx: &mut Tx, number: u64, driver: &'static Driver) {
    let Some(draft) = draft_mut(app, number).filter(|draft| !draft.is_busy()) else { return };
    draft.driver = driver;
    draft.manual = false;
    draft.tried = false;
    tx.animated();
}

/// Takes the agent the registry prepared and moves on to its name.
pub fn use_agent(app: &mut App, tx: &mut Tx, number: u64, agent: Agent) {
    let Some(draft) = draft_mut(app, number) else { return };
    let Some(driver) = find(ACP_REGISTRY) else { return };
    draft.driver = driver;
    draft.manual = false;
    draft.tried = false;
    draft.configs.insert(driver.id, registry::config(&agent));
    let identity = draft.identity_mut();
    identity.label = TextEdit::new(agent.name.as_str());
    identity.id = None;
    draft.agent = Some(agent);
    draft.step = 1;
    tx.animated();
}

pub fn type_agent(app: &mut App, tx: &mut Tx, number: u64, local: bool) {
    let label = if local { t!(app, "Local ACP") } else { String::new() };
    let Some(draft) = draft_mut(app, number) else { return };
    let Some(driver) = find(ACP_REGISTRY) else { return };
    draft.driver = driver;
    draft.agent = None;
    draft.manual = true;
    draft.tried = false;
    draft.configs.remove(driver.id);
    if local {
        let start = Config::from_iter([
            ("source".to_owned(), "local".into()),
            ("commandArgs".to_owned(), json!([])),
        ]);
        draft.configs.insert(driver.id, start);
    }
    let identity = draft.identity_mut();
    identity.label = TextEdit::new(label);
    identity.id = None;
    let unsaved = draft.variables();
    variables::clear(app, &unsaved);
    tx.animated();
}

/// Moves to a step, unless something before it is still missing.
pub fn go_to(app: &mut App, tx: &mut Tx, number: u64, step: usize) {
    let Some(draft) = app.get::<Adding>().draft.as_ref().filter(|it| it.number == number) else {
        return;
    };
    if draft.is_busy() || draft.created.is_some() {
        return;
    }
    let missing = step > 0 && draft.agent_problem(app).is_some();
    let driver = draft.driver;
    let suggested = if step == 1 && !draft.is_acp() && !draft.identities.contains_key(driver.id) {
        Some(draft.suggestion(app).0)
    } else {
        None
    };
    if let Some(draft) = draft_mut(app, number) {
        if let Some(name) = suggested {
            draft.identity_mut().label = TextEdit::new(name);
        }
        draft.tried = missing;
        draft.step = if missing { 0 } else { step };
    }
    tx.animated();
}

pub fn save(app: &mut App, tx: &mut Tx, number: u64) {
    if let Some(draft) = draft_mut(app, number) {
        draft.tried = true;
    }
    tx.animated();
    let Some(draft) = app.get::<Adding>().draft.as_ref().filter(|it| it.number == number) else {
        return;
    };
    let is_wrong = draft.id_problem(app).is_some()
        || draft.agent_problem(app).is_some()
        || draft.name_problem(app).is_some();
    if is_wrong || draft.is_busy() || draft.created.is_some() {
        return;
    }
    let id = draft.id(app);
    let env = draft.env.clone();
    let signs_in = draft.driver.id == "codex" || (draft.is_acp() && !draft.is_local());
    let provider = draft.identity().label.text.trim().to_owned();
    let unsaved =
        if draft.is_local() { variables::unsaved(app, &draft.variables()) } else { Vec::new() };
    let instance = instance(draft, unsaved);
    if let Some(draft) = draft_mut(app, number) {
        draft.saving = true;
    }
    create(app, &env.clone(), id.clone(), instance, move |app, tx, result| {
        let target = Target::new(&env, &id);
        if let Some(draft) = draft_mut(app, number) {
            draft.saving = false;
        }
        if let Err(why) = result {
            let title = t!(app, "Could not add {provider}", provider = &provider);
            toast(app, tx, Toast::error(title).description(why));
            return;
        }
        page::select(app, tx, &target);
        tx.animated();
        if signs_in && let Some(draft) = draft_mut(app, number) {
            draft.created = Some(target);
            draft.step = 2;
            page::sync(app);
            return;
        }
        toast(app, tx, Toast::success(t!(app, "{provider} added", provider = &provider)));
        if draft_mut(app, number).is_some() {
            close(app, tx, DIALOG);
        }
    });
}

fn instance(draft: &Draft, variables: Vec<Value>) -> Value {
    let identity = draft.identity();
    let mut instance = json!({ "driver": draft.driver.id, "enabled": true });
    let label = identity.label.text.trim();
    if !label.is_empty() {
        instance["displayName"] = label.into();
    }
    if let Some(colour) = identity.colour {
        instance["accentColor"] = colour.into();
    }
    let mut config = draft.config().cloned().unwrap_or_default();
    if draft.driver.id == "codex" {
        config.insert("setupMode".into(), "existing".into());
    }
    if !config.is_empty() {
        instance["config"] = config.into();
    }
    if !variables.is_empty() {
        instance["environment"] = variables.into();
    }
    instance
}

/// Saves a new instance and says how that went, unlike a changed setting, which shows at once.
pub fn create(
    app: &mut App,
    env: &EnvironmentId,
    id: String,
    instance: Value,
    then: impl FnOnce(&mut App, &mut Tx, Result<(), String>) + Send + 'static,
) {
    let mutation = json!({ "operation": "create", "instanceId": id, "instance": instance });
    let payload = json!({ "patch": {}, "providerInstanceMutation": mutation });
    app.call(env, "server.updateSettings", payload, |app, tx, reply| {
        then(app, tx, reply.map(|_| ()).map_err(|why| why.to_string()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(driver: &str) -> Draft {
        Draft {
            number: 1,
            env: EnvironmentId::from("local"),
            step: 0,
            driver: find(driver).unwrap(),
            identities: HashMap::new(),
            configs: HashMap::new(),
            agent: None,
            manual: false,
            advanced: false,
            tried: false,
            saving: false,
            created: None,
            search: Search::default(),
        }
    }

    #[test]
    fn a_new_instance_holds_only_what_was_filled_in() {
        let codex = instance(&draft("codex"), Vec::new());
        let expected = json!({
            "driver": "codex", "enabled": true, "displayName": "Codex",
            "config": { "setupMode": "existing" },
        });
        assert_eq!(codex, expected);

        let mut claude = draft("claudeAgent");
        claude.identity_mut().label = TextEdit::new("  ");
        claude.identity_mut().colour = Some("#ff0000".into());
        let expected =
            json!({ "driver": "claudeAgent", "enabled": true, "accentColor": "#ff0000" });
        assert_eq!(instance(&claude, Vec::new()), expected);
    }
}
