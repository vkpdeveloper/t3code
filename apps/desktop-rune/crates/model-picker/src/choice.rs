//! Ties the rules to the store and settings: what a conversation runs on now, and the changes a
//! person makes to it.

use std::collections::HashMap;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::server::{self, AuthStatus, ProviderStatus, ServerProvider};
use t3_prefs::types::{ModelOption, ModelSelection};
use t3_prefs::{now_ms, t, ui_state};
use t3_store::{InteractionMode, RuntimeMode, Store, ThreadDetail, set_model, set_runtime_mode};
use t3_ui::{Toast, toast};

use crate::catalog::{Catalog, Keep, is_same_model};
use crate::limits::{used_up, within_limits};
use crate::options::{self, Ultrathink};
use crate::picker::Picker;
use crate::rules::{
    Draft, Given, Lock, Shown, Sticky, effective_mode, offered_modes, some, toggle_several,
};

const STICKY: &str = "model-picker.last";
const DRAFTS: &str = "model-picker.drafts";

#[derive(Default)]
pub struct State {
    pub sticky: Sticky,
    pub drafts: HashMap<ThreadRef, Draft>,
    pub prompts: HashMap<ThreadRef, Ultrathink>,
    /// Modes an account cannot run in a folder, by environment, account and folder.
    pub mode_limits: HashMap<[String; 3], Vec<ModeLimit>>,
    pub picker: Picker,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct ModeLimit {
    pub mode: RuntimeMode,
    pub reason: String,
}

/// What a conversation's next message runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Goes in `NewThread::model_selection` or `NewMessage::model_selection`.
    pub model: t3_store::ModelSelection,
    /// Two or more models to start the prompt on, each in a thread of its own. Empty for one.
    pub several: Vec<t3_store::ModelSelection>,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    /// Why nothing can be sent.
    pub blocked: Option<String>,
}

/// A level was picked while the prompt starts with "Ultrathink:", which would overrule it. The
/// composer takes the prefix out with [`crate::without_ultrathink`].
pub struct StripUltrathink(pub ThreadRef);

pub fn load(app: &mut App) {
    let saved: Vec<(String, String, Draft)> = ui_state::get(app, DRAFTS).unwrap_or_default();
    let reference = |environment: String, thread: String| ThreadRef {
        environment: environment.into(),
        thread: thread.into(),
    };
    let drafts = saved
        .into_iter()
        .map(|(environment, thread, draft)| (reference(environment, thread), draft))
        .collect();
    let sticky = ui_state::get(app, STICKY).unwrap_or_default();
    app.insert(State { sticky, drafts, ..State::default() });
}

fn save(app: &mut App) {
    let state = app.get_mut::<State>();
    state.drafts.retain(|_, draft| !draft.is_empty());
    let drafts: Vec<(String, String, Draft)> = state
        .drafts
        .iter()
        .map(|(it, draft)| (it.environment.to_string(), it.thread.to_string(), draft.clone()))
        .collect();
    let sticky = state.sticky.clone();
    ui_state::set(app, DRAFTS, &drafts);
    ui_state::set(app, STICKY, &sticky);
}

pub fn from_store(selection: &t3_store::ModelSelection) -> ModelSelection {
    // Goes through the decoder that also reads the older shape of the options.
    serde_json::to_value(selection).and_then(serde_json::from_value).unwrap_or_default()
}

pub fn to_store(selection: &ModelSelection) -> t3_store::ModelSelection {
    t3_store::ModelSelection {
        instance_id: selection.instance_id.as_str().into(),
        model: selection.model.as_str().into(),
        options: selection.options.as_ref().map_or(Value::Null, |options| json!(options)),
    }
}

/// One conversation with everything its controls need.
pub struct Situation<'a> {
    pub catalog: Catalog<'a>,
    pub thread: Option<&'a t3_store::Thread>,
    pub draft: Option<&'a Draft>,
    pub own: Option<ModelSelection>,
    pub shown: Shown,
    pub lock: Option<Lock>,
    pub ultrathink: Ultrathink,
    pub has_started: bool,
}

impl<'a> Situation<'a> {
    pub fn of(app: &'a App, thread: &ThreadRef) -> Self {
        let environment = &*thread.environment;
        let state = app.get::<State>();
        let draft = state.drafts.get(thread);
        let store = app.get::<Store>();
        let record = store.thread(thread).map(|it| &**it);
        let detail = store.detail(thread);
        let project =
            record.map(|it| &*it.project_id).or_else(|| draft.and_then(|it| it.project.as_deref()));
        let catalog = Catalog::of(app, environment, project);
        let session = detail.and_then(session);
        let own = record.map(|it| from_store(&it.model_selection));
        let given = Given {
            draft,
            thread: own.clone(),
            session: session.map(|it| (it.provider_instance_id.to_string(), it.driver.to_string())),
            project_default: configured_default(app, &catalog, environment),
            has_started: session.is_some()
                || record.is_some_and(|it| it.latest_run_id.is_some() || it.item_count > 0),
            can_switch: detail.is_some_and(can_switch),
        };
        let shown = given.shown(&catalog);
        let lock = given.lock(&catalog);
        let ultrathink = state.prompts.get(thread).copied().unwrap_or_default();
        let has_started = given.has_started;
        Self { catalog, thread: record, draft, own, shown, lock, ultrathink, has_started }
    }

    pub fn selection(&self) -> Option<ModelSelection> {
        Some(ModelSelection {
            instance_id: self.shown.instance.clone()?,
            model: self.shown.model.clone(),
            options: some(&self.shown.options),
        })
    }

    pub fn several(&self) -> &'a [ModelSelection] {
        match self.draft {
            Some(draft) if self.thread.is_none() => &draft.several,
            _ => &[],
        }
    }

    /// The modes to offer: one the chosen provider supports, or any of the several.
    pub fn modes(&self) -> Vec<RuntimeMode> {
        let supported = |instance: &str| {
            let modes = self.catalog.entry(instance)?.it.supported_runtime_modes.as_ref()?;
            Some(modes.iter().map(|mode| RuntimeMode::parse(mode.as_str())).collect::<Vec<_>>())
        };
        match self.several() {
            [] => offered_modes(&[self.shown.instance.as_deref().and_then(supported)]),
            several => {
                let all: Vec<_> = several.iter().map(|it| supported(&it.instance_id)).collect();
                offered_modes(&all)
            }
        }
    }

    pub fn mode(&self, app: &App, environment: &str) -> RuntimeMode {
        let wanted = self
            .draft
            .and_then(|draft| draft.runtime_mode)
            .or(self.thread.map(|it| it.runtime_mode))
            .unwrap_or_else(|| self.default_mode());
        effective_mode(wanted, &self.modes(), ceiling(app, environment).map(|(_, mode)| mode))
    }

    /// The mode a new conversation here gets.
    pub fn usual_mode(&self, app: &App, environment: &str) -> RuntimeMode {
        let highest = ceiling(app, environment).map(|(_, mode)| mode);
        effective_mode(self.default_mode(), &self.modes(), highest)
    }

    fn default_mode(&self) -> RuntimeMode {
        let of_project = self.project_override("defaultRuntimeMode");
        let mode = of_project
            .and_then(Value::as_str)
            .unwrap_or(self.catalog.settings.default_runtime_mode.as_str());
        RuntimeMode::parse(mode)
    }

    fn project_override(&self, key: &str) -> Option<&'a Value> {
        self.catalog.settings.project_settings_overrides.get(self.catalog.project?)?.get(key)
    }
}

/// The organization and the broadest mode its policy allows.
pub fn ceiling(app: &App, environment: &str) -> Option<(String, RuntimeMode)> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    let mode = policy.get("limits")?.get("maxRuntimeMode")?.as_str()?;
    let organization = policy.get("organization").and_then(Value::as_str).unwrap_or_default();
    Some((organization.to_owned(), RuntimeMode::parse(mode)))
}

/// The default model set for the project, else for the server.
fn configured_default(app: &App, catalog: &Catalog, environment: &str) -> Option<ModelSelection> {
    let settings = catalog.settings;
    let of_project = || {
        let project = catalog.project?;
        let overrides = settings.project_settings_overrides.get(project);
        if let Some(own) = overrides.and_then(|it| it.get("defaultModelSelection")) {
            return serde_json::from_value(own.clone()).ok();
        }
        let project = app.get::<Store>().project(environment, project)?;
        project.default_model_selection.as_ref().map(from_store)
    };
    of_project().or_else(|| settings.default_model_selection.clone())
}

/// The model a new conversation in a project starts on when nobody has picked one: the one set in
/// settings, or the best provider's own default. None while there is no provider.
pub fn default_model(
    app: &App,
    environment: &str,
    project: Option<&str>,
) -> Option<ModelSelection> {
    let catalog = Catalog::of(app, environment, project);
    let project_default = configured_default(app, &catalog, environment);
    let shown = Given { project_default, ..Given::default() }.shown(&catalog);
    let model = ModelSelection {
        instance_id: shown.instance?,
        model: shown.model,
        options: some(&shown.options),
    };
    Some(catalog.sendable(&model))
}

/// The agent process that has the conversation, if one is attached.
fn session(detail: &ThreadDetail) -> Option<&t3_store::ProviderSession> {
    let active = detail.runs.iter().rev().find(|run| run.status.is_active());
    let id = active.and_then(|run| run.provider_thread_id.as_ref());
    let id = id.or(detail.thread.active_provider_thread_id.as_ref());
    let threads = &detail.provider_threads;
    let current = id.and_then(|id| threads.iter().find(|it| it.id == *id)).or_else(|| {
        threads.iter().find(|it| {
            it.app_thread_id.as_ref() == Some(&detail.thread.id) && it.provider_session_id.is_some()
        })
    });
    let sessions = &detail.provider_sessions;
    match current.and_then(|it| it.provider_session_id.as_ref()) {
        Some(id) => sessions.iter().find(|it| it.id == *id),
        None => sessions.iter().rev().find(|it| !matches!(&*it.status, "stopped" | "error")),
    }
}

fn can_switch(detail: &ThreadDetail) -> bool {
    if let Some(session) = session(detail) {
        return session.capabilities["sessions"]["supportsProviderSwitchingViaHandoff"] == true;
    }
    if detail.runs.iter().any(|run| run.status.is_active()) {
        return false;
    }
    let thread = &detail.thread;
    thread.history_origin == "v1_import"
        || detail.runs.is_empty()
        || detail.provider_threads.iter().any(|it| {
            Some(&it.id) == thread.active_provider_thread_id.as_ref()
                && it.app_thread_id.as_ref() == Some(&thread.id)
        })
}

/// What the conversation's next message runs on. Works for a thread that does not exist yet, once
/// [`start_draft`] has named its project.
pub fn choice(app: &App, thread: &ThreadRef) -> Choice {
    let now = Situation::of(app, thread);
    let picked = now.selection();
    let blocked = match &picked {
        None => Some(t(app, "No provider available", &[])),
        Some(it) if it.model.is_empty() => Some(t(app, "Choose model", &[])),
        Some(_) => None,
    };
    let send = |it: &ModelSelection| to_store(&now.catalog.sendable(it));
    let model = match picked.as_ref().or(now.own.as_ref()) {
        Some(model) => send(model),
        None => t3_store::ModelSelection {
            instance_id: crate::provider::NO_PROVIDER.into(),
            ..Default::default()
        },
    };
    Choice {
        model,
        several: now.several().iter().map(send).collect(),
        runtime_mode: now.mode(app, &thread.environment),
        interaction_mode: InteractionMode::Default,
        blocked,
    }
}

/// Makes a thread that is not on the server yet known to the picker. It starts from the project's
/// default model, else from what `from` runs on, the conversation the user came from. A draft with
/// a model picked by hand keeps it.
pub fn start_draft(app: &mut App, thread: &ThreadRef, project: &str, from: Option<&ThreadRef>) {
    let carried = from.filter(|from| *from != thread).and_then(|from| {
        let now = Situation::of(app, from);
        now.selection().or(now.own)
    });
    let catalog = Catalog::of(app, &thread.environment, Some(project));
    let fallback = catalog.settings.fallback_model_selection.as_ref();
    let first = configured_default(app, &catalog, &thread.environment)
        .map(|default| within_limits(&catalog, default, fallback, now_ms()))
        .or(carried);
    let state = app.get_mut::<State>();
    let draft = state.drafts.entry(thread.clone()).or_default();
    draft.project = Some(project.to_owned());
    if !draft.is_explicit {
        draft.seed(&state.sticky, first);
    }
    save(app);
}

/// Settings and usage can come after a new thread was begun, or change while it waits. One nobody
/// picked a model for follows the default.
pub fn follow_default(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let changed: Vec<(ThreadRef, ModelSelection)> = app
        .get::<State>()
        .drafts
        .iter()
        .filter(|(thread, draft)| thread.environment == *environment && !draft.is_explicit)
        .filter(|(thread, _)| app.get::<Store>().thread(thread).is_none())
        .filter_map(|(thread, draft)| {
            let catalog = Catalog::of(app, environment, Some(draft.project.as_deref()?));
            let default = configured_default(app, &catalog, environment)?;
            let fallback = catalog.settings.fallback_model_selection.as_ref();
            let first = within_limits(&catalog, default, fallback, now_ms());
            (draft.picked() != Some(&first)).then(|| (thread.clone(), first))
        })
        .collect();
    if changed.is_empty() {
        return;
    }
    let State { drafts, sticky, .. } = app.get_mut::<State>();
    for (thread, first) in changed {
        if let Some(draft) = drafts.get_mut(&thread) {
            draft.seed(sticky, Some(first));
        }
    }
    save(app);
    tx.animated();
}

/// Why a new thread starts on another model than the default.
pub struct Fallback {
    /// The model it starts on.
    pub model: String,
    pub default: ModelSelection,
    pub default_model: String,
    /// The provider with nothing left.
    pub provider: String,
    pub resets_at: Option<i64>,
}

/// Set while a new thread sits on the fallback model because the default's allowance is used up.
pub fn fallback(app: &App, thread: &ThreadRef) -> Option<Fallback> {
    let now = Situation::of(app, thread);
    let draft = now.draft.filter(|it| !it.is_explicit && it.several.is_empty())?;
    if now.thread.is_some() || draft.project.is_none() {
        return None;
    }
    let spare = now.catalog.settings.fallback_model_selection.as_ref()?;
    let default = configured_default(app, &now.catalog, &thread.environment)?;
    let same = |one: &ModelSelection, other: &ModelSelection| {
        one.instance_id == other.instance_id && one.model == other.model
    };
    if same(spare, &default) || !same(&now.selection()?, spare) {
        return None;
    }
    let resets_at = used_up(&now.catalog, &default, now_ms())?.resets_at;
    let name = |it: &ModelSelection| {
        let model = now.catalog.entry(&it.instance_id);
        let model = model.and_then(|entry| now.catalog.model(entry, &it.model));
        model.map_or_else(
            || t3_prefs::server::readable_slug(&it.model),
            |model| model.it.name.clone(),
        )
    };
    Some(Fallback {
        model: name(spare),
        default_model: name(&default),
        provider: now.catalog.entry(&default.instance_id)?.name.clone(),
        resets_at,
        default,
    })
}

/// Takes what was picked for a draft along to another machine. [`start_draft`] keeps it there.
pub fn copy_draft(app: &mut App, from: &ThreadRef, to: &ThreadRef) {
    let state = app.get_mut::<State>();
    if let Some(draft) = state.drafts.get(from).cloned() {
        state.drafts.insert(to.clone(), draft);
        save(app);
    }
}

/// Whether another machine can run what is picked for a draft: it has the same accounts, turned
/// on, installed and signed in.
pub fn runs_on(app: &App, thread: &ThreadRef, environment: &str, project: &str) -> bool {
    let now = Situation::of(app, thread);
    let there = Catalog::of(app, environment, Some(project));
    let works = |instance: &str| {
        let driver = now.catalog.entry(instance).map(|entry| entry.driver());
        there.entry(instance).is_some_and(|entry| {
            entry.is_usable()
                && driver.is_none_or(|driver| driver == entry.driver())
                && entry.it.installed
                && entry.it.status != ProviderStatus::Error
                && entry.it.auth.status != AuthStatus::Unauthenticated
        })
    };
    let several = now.several();
    if !several.is_empty() {
        return several.iter().all(|it| works(&it.instance_id));
    }
    now.shown.instance.as_deref().is_none_or(works)
}

pub fn discard_draft(app: &mut App, thread: &ThreadRef) {
    let state = app.get_mut::<State>();
    state.prompts.remove(thread);
    if state.drafts.remove(thread).is_some() {
        save(app);
    }
}

/// Call just before a message goes to an existing thread. Gives it the permission mode picked
/// since the last one, and returns what to send the message with.
pub fn prepare_send(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Choice {
    let choice = choice(app, thread);
    let own = app.get::<Store>().thread(thread).map(|it| it.runtime_mode);
    if own.is_some_and(|own| own != choice.runtime_mode) {
        let mode = choice.runtime_mode;
        let released = thread.clone();
        set_runtime_mode(app, tx, thread, mode, move |app, tx, result| match result {
            Ok(()) => {
                let draft = app.get_mut::<State>().drafts.get_mut(&released);
                if let Some(draft) = draft.filter(|it| it.runtime_mode == Some(mode)) {
                    draft.runtime_mode = None;
                    save(app);
                }
            }
            Err(error) => {
                let title = t(app, "Could not change permissions", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        });
    }
    choice
}

/// Call once the server has the message or the new thread, so the pick stops standing apart from
/// the thread's own model. A pick made meanwhile stays.
pub fn sent(app: &mut App, thread: &ThreadRef, choice: &Choice) {
    let Some(draft) = app.get::<State>().drafts.get(thread) else { return };
    let catalog = Catalog::of(app, &thread.environment, draft.project.as_deref());
    let taken = draft.picked().filter(|it| to_store(&catalog.sendable(it)) == choice.model);
    let taken = taken.cloned();
    let draft = app.get_mut::<State>().drafts.get_mut(thread).expect("found above");
    if let Some(taken) = taken {
        draft.release(&taken);
    }
    draft.several.clear();
    draft.project = None;
    save(app);
}

/// Tells the picker what the prompt says, as "ultrathink" in it decides Claude's effort. Cheap
/// enough for every edit.
pub fn note_prompt(app: &mut App, thread: &ThreadRef, prompt: &str) {
    let found = Ultrathink::of(prompt);
    let prompts = &mut app.get_mut::<State>().prompts;
    if found == Ultrathink::None {
        prompts.remove(thread);
    } else {
        prompts.insert(thread.clone(), found);
    }
}

/// Picks a model by hand. `more` adds it to the ones a new prompt starts on instead.
pub fn pick_model(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    instance: &str,
    model: &str,
    more: bool,
) {
    let now = Situation::of(app, thread);
    let Some(entry) = now.catalog.entry(instance) else { return };
    if now.lock.as_ref().is_some_and(|lock| !lock.allows(entry)) {
        let title = t(app, "Start a new chat to switch providers", &[]);
        let why = "This thread does not support switching providers after it has started.";
        let why = t(app, why, &[]);
        toast(app, tx, Toast::warning(title).description(why));
        return;
    }
    let is_own = |it: &&ModelSelection| {
        it.instance_id == instance && is_same_model(entry.driver(), &it.model, model)
    };
    let keep = Keep { unavailable: true, hidden: now.own.as_ref().is_some_and(|it| is_own(&it)) };
    let Some(model) = now.catalog.resolve(entry, Some(model), keep) else { return };
    let shown = now.selection();
    let same = shown.as_ref().filter(|it| it.instance_id == instance && it.model == model);
    let options = match same {
        Some(shown) => shown.options.clone(),
        None => {
            let remembered = app.get::<State>().sticky.options(instance, &model).cloned();
            let own = now.own.as_ref().filter(is_own);
            remembered.or_else(|| own?.options.clone())
        }
    };
    let picked = ModelSelection { instance_id: instance.to_owned(), model, options };
    let picked = now.catalog.sendable(&picked);
    let mut several = Vec::new();
    let picked = if more && now.thread.is_none() {
        match toggle_several(now.several(), shown, picked.clone()) {
            Ok(list) => {
                several = list;
                several[0].clone()
            }
            Err(last) => last,
        }
    } else {
        picked
    };

    let state = app.get_mut::<State>();
    state.sticky.pick(&picked);
    let draft = state.drafts.entry(thread.clone()).or_default();
    draft.several = several;
    draft.pick_by_hand(picked.clone());
    save(app);
    apply(app, tx, thread, picked);
}

pub fn pick_options(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    changed: Vec<ModelOption>,
    is_effort: bool,
) {
    let now = Situation::of(app, thread);
    let Some(shown) = now.selection() else { return };
    let strips = is_effort && now.ultrathink == Ultrathink::Prefix;
    let picked = ModelSelection { options: some(&changed), ..shown };
    let state = app.get_mut::<State>();
    state.sticky.set_options(&picked.instance_id, &picked.model, &changed);
    let draft = state.drafts.entry(thread.clone()).or_default();
    draft.pick_by_hand(picked.clone());
    save(app);
    if strips {
        app.emit(tx, StripUltrathink(thread.clone()));
    }
    apply(app, tx, thread, picked);
}

/// A thread takes another model of its own provider at once. Another provider waits for the next
/// message, which hands the conversation over.
fn apply(app: &mut App, tx: &mut Tx, thread: &ThreadRef, picked: ModelSelection) {
    let own = app.get::<Store>().thread(thread).map(|it| &it.model_selection);
    if own.is_none_or(|own| *own.instance_id != *picked.instance_id) {
        return;
    }
    let sent = to_store(&picked);
    let of = thread.clone();
    set_model(app, tx, thread, sent, move |app, tx, result| match result {
        Ok(()) => {
            if let Some(draft) = app.get_mut::<State>().drafts.get_mut(&of) {
                draft.release(&picked);
                save(app);
            }
        }
        Err(error) => {
            let title = t(app, "Could not apply model selection", &[]);
            let detail = t3_prefs::t!(
                app,
                "This model pick was not saved. {detail}",
                detail = error.to_string()
            );
            toast(app, tx, Toast::error(title).description(detail));
        }
    });
}

pub fn pick_mode(app: &mut App, thread: &ThreadRef, mode: RuntimeMode) {
    let own = app.get::<Store>().thread(thread).map(|it| it.runtime_mode);
    let draft = app.get_mut::<State>().drafts.entry(thread.clone()).or_default();
    draft.runtime_mode = Some(mode).filter(|mode| own != Some(*mode));
    save(app);
}

/// Asks which modes the account cannot run in the thread's folder, such as Claude's automatic one.
pub fn ask_mode_limits(app: &App, thread: &ThreadRef) {
    let now = Situation::of(app, thread);
    let (Some(key), Some(instance)) = (limits_key(app, thread, &now), &now.shown.instance) else {
        return;
    };
    let input = json!({ "instanceId": instance, "cwd": key[2] });
    let method = "server.getProviderRuntimeModeLimits";
    app.call(&thread.environment, method, input, move |app, _, reply| {
        let limits = reply.ok().and_then(|it| it.get("limits")?.as_array().cloned());
        let limits = limits.into_iter().flatten();
        let limits = limits.filter_map(|it| serde_json::from_value(it).ok()).collect();
        app.get_mut::<State>().mode_limits.insert(key, limits);
    });
}

pub fn limits_key(app: &App, thread: &ThreadRef, now: &Situation) -> Option<[String; 3]> {
    let project = || app.get::<Store>().project(&thread.environment, now.catalog.project?);
    let folder = match now.thread.and_then(|it| it.worktree_path.clone()) {
        Some(folder) => folder,
        None => project()?.workspace_root.clone(),
    };
    Some([thread.environment.to_string(), now.shown.instance.clone()?, folder])
}

/// What an account last said about itself, in words for the user.
pub fn status_message(app: &App, it: &ServerProvider, name: &str) -> String {
    use t3_prefs::server::{AuthStatus, ProviderStatus};
    let is_signed_out = it.auth.status == AuthStatus::Unauthenticated;
    let advisory = it.rest.get("compatibilityAdvisory").filter(|it| it["status"] == "broken");
    if let Some(message) = advisory.and_then(|it| it.get("message")?.as_str())
        && !is_signed_out
    {
        return message.to_owned();
    }
    if let Some(message) = &it.message {
        return message.clone();
    }
    if !it.installed {
        return t3_prefs::t!(
            app,
            "Open provider setup to install {provider} on this environment.",
            provider = crate::provider::kind_label(&it.driver).as_str()
        );
    }
    if is_signed_out {
        return t(app, "Open provider setup to sign in.", &[]);
    }
    match it.status {
        ProviderStatus::Ready => t(app, "No models are available for this provider.", &[]),
        ProviderStatus::Error => {
            t3_prefs::t!(app, "{provider} provider is unavailable.", provider = name)
        }
        _ => t3_prefs::t!(app, "{provider} provider has limited availability.", provider = name),
    }
}

/// The controls of the model shown, holding its values. None for a model its agent does not list.
pub fn shown_controls(
    catalog: &Catalog,
    instance: &str,
    model: &str,
    saved: &[ModelOption],
) -> Option<Vec<server::ModelOptionDescriptor>> {
    let entry = catalog.entry(instance)?;
    match catalog.model(entry, model) {
        Some(model) => Some(options::controls(model.it.capabilities.as_ref(), saved)),
        None if crate::catalog::keeps_options(entry.driver(), model) => None,
        None => Some(Vec::new()),
    }
}
