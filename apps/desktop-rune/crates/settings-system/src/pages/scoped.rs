//! Rows over one field of the settings on every server or project the settings window names.

use std::rc::Rc;

use rune::{El, Tx, text};
use serde_json::Value;
use t3_core::{App, EnvironmentId};
use t3_prefs::client::{self, ClientSettings};
use t3_prefs::server::{self, PROJECT_SETTINGS, ServerSettings};
use t3_prefs::{t, t_in};
use t3_settings_general::scope::{self, Kind, Target};
use t3_ui::{CONTROL_WIDTH, FieldSize, Select, SettingsRow, Toggle, font};

use super::Pages;

/// How to read and change one setting. Made by [`field!`].
pub struct Field<T> {
    pub get: fn(&ServerSettings) -> T,
    pub set: fn(&mut ServerSettings, T),
}

impl<T> Clone for Field<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Field<T> {}

macro_rules! field {
    ($($name:ident).+) => {
        $crate::pages::scoped::Field {
            get: |settings| settings.$($name).+.clone(),
            set: |settings, value| settings.$($name).+ = value,
        }
    };
}
pub(crate) use field;

/// The connected servers and projects a change goes to.
#[derive(Clone)]
pub struct Scoped {
    pub kind: Kind,
    pub targets: Rc<[Target]>,
    /// Chosen targets that cannot be reached now.
    pub offline: usize,
    blocked: Option<String>,
}

pub struct Shown<T> {
    /// The first target's value, or the default without one.
    pub value: T,
    pub mixed: bool,
}

impl Scoped {
    pub fn new(app: &App) -> Self {
        let found = scope::scope(app);
        let ready = |target: &&Target| scope::is_ready(app, &target.environment);
        let targets: Rc<[Target]> = found.targets.iter().filter(ready).cloned().collect();
        let loading = found.targets.iter().any(|t| app.environments.contains_key(&t.environment));
        let blocked = targets.is_empty().then(|| match loading {
            true => t_in(app, "status while content loads", "Loading…", &[]),
            false => t(app, "Reconnect the selected environment to change this setting.", &[]),
        });
        let offline = found.targets.len() - targets.len();
        Self { kind: found.kind, targets, offline, blocked }
    }

    pub fn in_project(&self) -> bool {
        matches!(self.kind, Kind::Project | Kind::Checkout)
    }

    /// The connected servers, each once.
    pub fn environments(&self) -> Vec<EnvironmentId> {
        let mut found: Vec<EnvironmentId> = Vec::new();
        for target in &*self.targets {
            if !found.contains(&target.environment) {
                found.push(target.environment.clone());
            }
        }
        found
    }

    /// Only the targets whose server has a setting. None when no server does.
    pub fn having(&self, app: &App, key: &str) -> Option<Self> {
        let has = |target: &&Target| server::has_setting(app, &target.environment, key);
        let targets: Rc<[Target]> = self.targets.iter().filter(has).cloned().collect();
        (!targets.is_empty()).then(|| Self { targets, ..self.clone() })
    }

    /// Whether every connected server has `capability`. True without any.
    pub fn all_can(&self, app: &App, capability: &str) -> bool {
        self.targets.iter().all(|t| server::capability(app, &t.environment, capability))
    }

    /// The one server these settings belong to.
    pub fn only_environment(&self) -> Option<EnvironmentId> {
        match &self.environments()[..] {
            [one] if self.offline == 0 => Some(one.clone()),
            _ => None,
        }
    }

    pub fn read<T>(&self, app: &App, get: impl Fn(&ServerSettings) -> T) -> Vec<T> {
        let read = |target: &Target| match &target.project {
            Some(project) => get(&server::project_settings(app, &target.environment, project)),
            None => get(server::settings(app, &target.environment)),
        };
        self.targets.iter().map(read).collect()
    }

    pub fn shown<T: PartialEq>(&self, app: &App, get: impl Fn(&ServerSettings) -> T) -> Shown<T> {
        let mut values = self.read(app, &get).into_iter();
        let value = values.next();
        let mixed = value.as_ref().is_some_and(|first| values.any(|other| other != *first));
        Shown { value: value.unwrap_or_else(|| get(&ServerSettings::default())), mixed }
    }

    pub fn update(&self, app: &mut App, tx: &mut Tx, change: impl Fn(&mut ServerSettings)) {
        for target in &*self.targets {
            match &target.project {
                Some(project) => {
                    server::update_project(app, tx, &target.environment, project, &change);
                }
                None => server::update(app, tx, &target.environment, &change),
            }
        }
    }

    pub fn set<T: Clone + 'static>(&self, app: &mut App, tx: &mut Tx, field: Field<T>, value: T) {
        self.update(app, tx, |settings| (field.set)(settings, value.clone()));
    }

    pub fn clear_overrides(&self, app: &mut App, tx: &mut Tx, wire: &str) {
        for target in &*self.targets {
            if let Some(project) = &target.project {
                server::clear_project_override(app, tx, &target.environment, project, wire);
            }
        }
    }

    pub fn overrides(&self, app: &App, wire: &str) -> bool {
        self.targets.iter().any(|target| overridden(app, target, wire).is_some())
    }

    /// Why this one setting cannot change here. `wire` is its path on the server.
    pub fn locked(&self, app: &App, wire: &str) -> Option<String> {
        let managed =
            self.targets.iter().find_map(|target| managed(app, &target.environment, wire));
        if managed.is_some() || self.blocked.is_some() {
            return managed.or_else(|| self.blocked.clone());
        }
        let top = wire.split('.').next().unwrap_or(wire);
        (self.in_project() && !PROJECT_SETTINGS.contains(&top))
            .then(|| t(app, "Environment-wide setting. Select All projects to change it.", &[]))
    }

    /// The row of a server setting: where its value comes from, a lock, and a reset that puts the
    /// default back, or in a project follows the environment again.
    pub fn row<T: PartialEq + 'static>(
        &self,
        app: &App,
        id: &str,
        title: &str,
        wire: &'static str,
        field: Field<T>,
    ) -> SettingsRow {
        let shown = self.shown(app, field.get);
        let overrides = self.in_project() && self.overrides(app, wire);
        let source = if shown.mixed {
            Some("Mixed across selected environments")
        } else if overrides {
            Some("Overridden for this project")
        } else if self.in_project() && PROJECT_SETTINGS.contains(&wire) {
            Some("Inherited from environment")
        } else {
            None
        };
        let locked = self.locked(app, wire);
        let changed = if self.in_project() {
            overrides
        } else {
            shown.mixed || shown.value != (field.get)(&ServerSettings::default())
        };
        let mut row = SettingsRow::new(id, title).locked(locked.clone());
        if let Some(source) = source {
            row = row.after_title(faint(app, t(app, source, &[])));
        }
        if !changed || locked.is_some() {
            return row;
        }
        let scoped = self.clone();
        row.on_reset(move |app, tx| {
            app.get_mut::<Pages>().drafts.clear();
            if scoped.in_project() {
                scoped.clear_overrides(app, tx, wire);
            } else {
                scoped.update(app, tx, |s| (field.set)(s, (field.get)(&ServerSettings::default())));
            }
        })
    }

    pub fn switch_row(
        &self,
        app: &App,
        id: &str,
        title: &str,
        wire: &'static str,
        about: &str,
        field: Field<bool>,
    ) -> El {
        let title = t(app, title, &[]);
        let shown = self.shown(app, field.get);
        let scoped = self.clone();
        let control = Toggle::new(format!("{id}-switch"), title.clone(), shown.value)
            .mixed(shown.mixed)
            .hide_label()
            .on_change(move |app, on, tx| scoped.set(app, tx, field, on))
            .switch(app);
        let row = self.row(app, id, &title, wire, field);
        row.description(t(app, about, &[])).control(control).build(app)
    }
}

/// The project's own value of a setting, if it has one.
pub fn overridden<'a>(app: &'a App, target: &Target, wire: &str) -> Option<&'a Value> {
    let all = &server::settings(app, &target.environment).project_settings_overrides;
    all.get(&**target.project.as_ref()?)?.get(wire)
}

pub fn faint(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_faint).wrap().shrink()
}

/// A select over typed values. `None` shows as mixed.
pub fn choice<T: Clone + PartialEq + 'static>(
    app: &App,
    id: &str,
    label: &str,
    options: Vec<(T, String)>,
    current: Option<&T>,
    change: impl Fn(&mut App, T, &mut Tx) + 'static,
) -> El {
    let chosen = options.iter().position(|(value, _)| Some(value) == current);
    let mut select = Select::new(format!("{id}-select"), label)
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .placeholder(t_in(app, "setting has different values across targets", "Mixed", &[]));
    for (at, (_, label)) in options.iter().enumerate() {
        select = select.option(at.to_string(), label);
    }
    if let Some(at) = chosen {
        select = select.current(at.to_string());
    }
    select
        .on_change(move |app, at, tx| {
            if let Some((value, _)) = at.parse::<usize>().ok().and_then(|at| options.get(at)) {
                change(app, value.clone(), tx);
            }
        })
        .build(app)
}

/// Who manages a setting, when an organization's policy locks it.
fn managed(app: &App, environment: &str, path: &str) -> Option<String> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    let inside = |outer: &str, inner: &str| {
        inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let mut locked = policy["lockedSettings"].as_array()?.iter().filter_map(Value::as_str);
    let organization = policy["organization"].as_str()?;
    locked
        .any(|locked| inside(locked, path) || inside(path, locked))
        .then(|| t(app, "Managed by {organization}.", &[("organization", organization.into())]))
}

/// Why a setting kept on this device cannot change here.
pub fn device_locked(app: &App) -> Option<String> {
    matches!(scope::scope(app).kind, Kind::Project | Kind::Checkout)
        .then(|| t(app, "Saved on this device. Select All projects to change it.", &[]))
}

/// The row of a setting kept on this device. `changed` shows a reset that runs `reset`.
pub fn device_row(
    app: &App,
    id: &str,
    title: &str,
    about: &str,
    changed: bool,
    reset: fn(&mut ClientSettings),
) -> SettingsRow {
    let locked = device_locked(app);
    let row = SettingsRow::new(id, t(app, title, &[]))
        .description(t(app, about, &[]))
        .locked(locked.clone());
    if !changed || locked.is_some() {
        return row;
    }
    row.on_reset(move |app, tx| {
        app.get_mut::<Pages>().drafts.clear();
        client::update(app, tx, reset);
    })
}

pub fn device_switch(
    app: &App,
    id: &str,
    label: &str,
    on: bool,
    set: fn(&mut ClientSettings, bool),
) -> El {
    Toggle::new(format!("{id}-switch"), t(app, label, &[]), on)
        .hide_label()
        .on_change(move |app, on, tx| client::update(app, tx, |settings| set(settings, on)))
        .switch(app)
}
