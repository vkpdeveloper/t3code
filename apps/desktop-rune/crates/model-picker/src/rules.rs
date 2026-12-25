//! What a conversation runs on: the user's pick, the thread's own model, the project's default or
//! the best there is, and which providers a thread that has started can still move to.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use t3_prefs::types::{ModelOption, ModelSelection};
use t3_store::RuntimeMode;

use crate::catalog::{Catalog, Keep, is_same_model};
use crate::provider::{Entry, NO_PROVIDER};

/// The last picks anywhere, which the next new thread starts from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sticky {
    pub by_provider: BTreeMap<String, ModelSelection>,
    /// Options by provider, then model: going back to a model brings its effort back.
    pub by_model: BTreeMap<String, BTreeMap<String, Vec<ModelOption>>>,
    pub active: Option<String>,
}

impl Sticky {
    pub fn pick(&mut self, picked: &ModelSelection) {
        let mut kept = picked.clone();
        if kept.options.is_none() {
            let before = self.by_provider.get(&picked.instance_id);
            kept.options = before.and_then(|it| it.options.clone());
        }
        self.by_provider.insert(picked.instance_id.clone(), kept);
        self.active = Some(picked.instance_id.clone());
    }

    pub fn set_options(&mut self, instance: &str, model: &str, options: &[ModelOption]) {
        let of_provider = self.by_model.entry(instance.to_owned()).or_default();
        if options.is_empty() {
            of_provider.remove(model);
        } else {
            of_provider.insert(model.to_owned(), options.to_vec());
        }
        if let Some(own) = self.by_provider.get_mut(instance).filter(|it| it.model == model) {
            own.options = some(options);
        }
        self.active = Some(instance.to_owned());
    }

    pub fn options(&self, instance: &str, model: &str) -> Option<&Vec<ModelOption>> {
        self.by_model.get(instance)?.get(model)
    }
}

/// What was picked for one conversation and is not part of it yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    /// Set for a thread that does not exist yet.
    pub project: Option<String>,
    pub by_provider: BTreeMap<String, ModelSelection>,
    pub active: Option<String>,
    /// Picked by hand. A thread that has started ignores anything less.
    pub is_explicit: bool,
    pub runtime_mode: Option<RuntimeMode>,
    /// Two or more models to start the same prompt on.
    pub several: Vec<ModelSelection>,
}

impl Draft {
    pub fn picked(&self) -> Option<&ModelSelection> {
        self.by_provider.get(self.active.as_deref()?)
    }

    pub fn pick(&mut self, picked: ModelSelection) {
        self.active = Some(picked.instance_id.clone());
        self.by_provider.insert(picked.instance_id.clone(), picked);
    }

    pub fn pick_by_hand(&mut self, picked: ModelSelection) {
        self.pick(picked);
        self.is_explicit = true;
    }

    /// A new thread starts from the last picks, then from what its project or the thread before
    /// it uses. That alone never counts as picked by hand.
    pub fn seed(&mut self, sticky: &Sticky, first: Option<ModelSelection>) {
        self.by_provider.clone_from(&sticky.by_provider);
        self.active.clone_from(&sticky.active);
        self.is_explicit = false;
        if let Some(first) = first {
            self.pick(first);
        }
    }

    /// Forgets a pick the thread has taken over, unless another was made meanwhile.
    pub fn release(&mut self, taken: &ModelSelection) {
        if self.picked() == Some(taken) {
            self.by_provider.remove(&taken.instance_id);
            self.active = None;
            self.is_explicit = false;
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A started thread's provider, which others cannot take over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    driver: String,
    group: Option<String>,
    /// Another account of the same provider would not have the conversation.
    only: Option<String>,
}

impl Lock {
    /// `driver` is what the running agent says it is, for an account that is no longer listed.
    pub fn new(catalog: &Catalog, instance: &str, driver: Option<&str>) -> Self {
        let entry = catalog.entry(instance);
        let listed = entry.map(|entry| entry.driver());
        let driver = listed.or(driver).unwrap_or(instance).to_owned();
        let group = entry.and_then(|entry| entry.group()).map(str::to_owned);
        let only = (driver == "antigravity" && group.is_none()).then(|| instance.to_owned());
        Self { driver, group, only }
    }

    pub fn allows(&self, entry: &Entry) -> bool {
        entry.driver() == self.driver
            && self.group.as_deref().is_none_or(|group| entry.group() == Some(group))
            && self.only.as_deref().is_none_or(|only| entry.id() == only)
    }
}

/// What is known of a conversation when its model is worked out.
#[derive(Clone, Default)]
pub struct Given<'g> {
    pub draft: Option<&'g Draft>,
    pub thread: Option<ModelSelection>,
    /// The account and driver its agent runs on right now.
    pub session: Option<(String, String)>,
    pub project_default: Option<ModelSelection>,
    pub has_started: bool,
    /// The thread can be handed to another provider.
    pub can_switch: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// None when no provider can take the conversation.
    pub instance: Option<String>,
    /// The provider it should run on and cannot.
    pub missing: Option<String>,
    pub model: String,
    pub options: Vec<ModelOption>,
}

impl Given<'_> {
    pub fn lock(&self, catalog: &Catalog) -> Option<Lock> {
        if !self.has_started || self.can_switch {
            return None;
        }
        match &self.session {
            Some((instance, driver)) => Some(Lock::new(catalog, instance, Some(driver))),
            None => Some(Lock::new(catalog, &self.thread.as_ref()?.instance_id, None)),
        }
    }

    fn draft(&self) -> Option<&Draft> {
        self.draft.filter(|draft| !self.has_started || draft.is_explicit)
    }

    pub fn shown(&self, catalog: &Catalog) -> Shown {
        let draft = self.draft();
        let lock = self.lock(catalog);
        let fits = |entry: &Entry| lock.as_ref().is_none_or(|lock| lock.allows(entry));
        let instance = |it: &ModelSelection| it.instance_id.clone();
        let wanted: Vec<String> = [
            draft.and_then(|draft| draft.active.clone()),
            self.thread.as_ref().map(instance),
            self.session.as_ref().map(|(instance, _)| instance.clone()),
            self.project_default.as_ref().map(instance),
        ]
        .into_iter()
        .flatten()
        .filter(|it| it != NO_PROVIDER)
        .collect();
        let requested = wanted.first();
        let driver = lock
            .as_ref()
            .map(|lock| lock.driver.as_str())
            .or_else(|| Some(catalog.entry(requested?)?.driver()))
            .or_else(|| Some(catalog.entries.first()?.driver()));

        let usable = |id: &String| catalog.entry(id).filter(|it| it.is_usable() && fits(it));
        let entry = wanted
            .iter()
            .find_map(usable)
            .or_else(|| catalog.selectable(None, |it| fits(it) && Some(it.driver()) == driver))
            .or_else(|| catalog.selectable(None, fits));
        let base = self.thread.as_ref().or(self.project_default.as_ref());
        let Some(entry) = entry else {
            let session = self.session.as_ref().map(|(instance, _)| instance.clone());
            let locked = session.or_else(|| self.thread.as_ref().map(instance));
            let missing = locked.filter(|_| lock.is_some()).or_else(|| requested.cloned());
            return Shown {
                instance: None,
                missing,
                model: base.map(|it| it.model.clone()).unwrap_or_default(),
                options: base.and_then(|it| it.options.clone()).unwrap_or_default(),
            };
        };

        let or_default = |model: Option<String>| {
            model.unwrap_or_else(|| match entry.driver() {
                "antigravity" => String::new(),
                _ => catalog.default_model(entry),
            })
        };
        let own_base = base.filter(|it| it.instance_id == entry.id());
        let pick = draft.and_then(|draft| draft.by_provider.get(entry.id()));
        if let Some(pick) = pick {
            let keep = Keep { unavailable: true, hidden: false };
            let model = or_default(catalog.resolve(entry, Some(&pick.model), keep));
            let of_thread = own_base
                .filter(|it| is_same_model(entry.driver(), &it.model, &model))
                .and_then(|it| it.options.clone());
            let options = pick.options.clone().or(of_thread).unwrap_or_default();
            return Shown { instance: Some(entry.id().into()), missing: None, model, options };
        }

        // The account asked for is gone; its model may be on another account of the provider.
        let moved = requested.filter(|it| *it != entry.id()).and_then(|id| {
            let same = catalog.entry(id).is_some_and(|it| it.driver() == entry.driver());
            draft?.by_provider.get(id).filter(|_| same)
        });
        let from = moved.or(base);
        let keep = Keep {
            unavailable: own_base.is_some() && moved.is_none(),
            hidden: own_base.is_some() && moved.is_none() && self.has_started,
        };
        let model = or_default(catalog.resolve(entry, from.map(|it| it.model.as_str()), keep));
        let kept = from.filter(|it| {
            own_base.is_some() && moved.is_none()
                || is_same_model(entry.driver(), &it.model, &model)
        });
        let options = kept.and_then(|it| it.options.clone()).unwrap_or_default();
        Shown { instance: Some(entry.id().into()), missing: None, model, options }
    }
}

/// Adds a model to the ones a prompt starts on, or takes it out. The first is the one shown
/// before. With one left there is nothing to choose between.
pub fn toggle_several(
    several: &[ModelSelection],
    shown: Option<ModelSelection>,
    toggled: ModelSelection,
) -> Result<Vec<ModelSelection>, ModelSelection> {
    let mut list = if several.is_empty() { shown.into_iter().collect() } else { several.to_vec() };
    let is_it =
        |it: &ModelSelection| it.instance_id == toggled.instance_id && it.model == toggled.model;
    match list.iter().position(is_it) {
        Some(_) if list.len() == 1 => {}
        Some(at) => drop(list.remove(at)),
        None => list.push(toggled),
    }
    if list.len() > 1 { Ok(list) } else { Err(list.remove(0)) }
}

pub fn some(options: &[ModelOption]) -> Option<Vec<ModelOption>> {
    (!options.is_empty()).then(|| options.to_vec())
}

const MODES: [RuntimeMode; 4] = [
    RuntimeMode::ApprovalRequired,
    RuntimeMode::AutoAcceptEdits,
    RuntimeMode::Auto,
    RuntimeMode::FullAccess,
];

pub fn is_above(mode: RuntimeMode, ceiling: RuntimeMode) -> bool {
    let rank = |mode| MODES.iter().position(|it| *it == mode);
    rank(mode) > rank(ceiling)
}

/// The modes to offer, from the most careful. `supported` has one list per chosen model.
pub fn offered_modes(supported: &[Option<Vec<RuntimeMode>>]) -> Vec<RuntimeMode> {
    let Some(known) = supported.iter().map(|it| it.as_ref()).collect::<Option<Vec<_>>>() else {
        return MODES.to_vec();
    };
    let offered: Vec<_> =
        MODES.into_iter().filter(|mode| known.iter().any(|it| it.contains(mode))).collect();
    if offered.is_empty() { MODES.to_vec() } else { offered }
}

/// The wanted mode, or the nearest one that is offered and within what the organization allows.
pub fn effective_mode(
    wanted: RuntimeMode,
    offered: &[RuntimeMode],
    ceiling: Option<RuntimeMode>,
) -> RuntimeMode {
    let mode = if offered.contains(&wanted) { wanted } else { offered[0] };
    let Some(ceiling) = ceiling.filter(|ceiling| is_above(mode, *ceiling)) else {
        return mode;
    };
    let allowed = offered.iter().rev().find(|mode| !is_above(**mode, ceiling));
    allowed.copied().unwrap_or(mode)
}
