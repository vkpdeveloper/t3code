//! Rows over one field of the settings on this device, or on every server the scope names.

use std::rc::Rc;

use rune::{El, TextEdit, Tx, row, text};
use serde_json::Value;
use t3_core::App;
use t3_prefs::client::{self, ClientSettings};
use t3_prefs::server::{self, PROJECT_SETTINGS, ServerSettings};
use t3_prefs::{t, t_in};
use t3_ui::{
    CONTROL_WIDTH, FieldSize, Select, SettingsRow, SettingsSection, Toggle, disclosure_chevron,
    font, input, motion,
};

use crate::scope::{self, Kind, Target};
use crate::{Settings, index, jump};

/// How to read and change one setting. Made by [`field!`].
pub struct Field<S, T> {
    pub get: fn(&S) -> T,
    pub set: fn(&mut S, T),
}

impl<S, T> Clone for Field<S, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, T> Copy for Field<S, T> {}

macro_rules! field {
    ($settings:ty, $name:ident) => {
        $crate::rows::Field {
            get: |settings: &$settings| settings.$name.clone(),
            set: |settings: &mut $settings, value| settings.$name = value,
        }
    };
    ($name:ident) => {
        $crate::rows::Field {
            get: |settings| settings.$name.clone(),
            set: |settings, value| settings.$name = value,
        }
    };
}
pub(crate) use field;

/// A row named as search names it.
pub fn named(app: &App, id: &str) -> SettingsRow {
    SettingsRow::new(id, index::title(app, id))
}

pub fn section(app: &App, title: &str, rows: impl IntoIterator<Item = El>) -> El {
    SettingsSection::new(t(app, title, &[])).rows(rows).build(app)
}

/// A device setting's row, with a reset while it differs from the default.
pub fn device<T: PartialEq + 'static>(
    app: &App,
    id: &str,
    field: Field<ClientSettings, T>,
) -> SettingsRow {
    let row = named(app, id);
    if (field.get)(client::settings(app)) == (field.get)(&ClientSettings::default()) {
        return row;
    }
    row.on_reset(move |app, tx| {
        client::update(app, tx, |s| (field.set)(s, (field.get)(&ClientSettings::default())));
    })
}

pub fn device_switch(app: &App, id: &str, about: &str, field: Field<ClientSettings, bool>) -> El {
    device_toggle(app, id, field, false).description(t(app, about, &[])).build(app)
}

pub fn device_toggle(
    app: &App,
    id: &str,
    field: Field<ClientSettings, bool>,
    disabled: bool,
) -> SettingsRow {
    let on = (field.get)(client::settings(app));
    let control = Toggle::new(format!("{id}-switch"), index::title(app, id), on)
        .hide_label()
        .disabled(disabled)
        .on_change(move |app, on, tx| client::update(app, tx, |s| (field.set)(s, on)))
        .switch(app);
    device(app, id, field).control(control)
}

pub fn device_choice<T: Copy + PartialEq + 'static>(
    app: &App,
    id: &str,
    field: Field<ClientSettings, T>,
    options: Vec<(T, String)>,
) -> SettingsRow {
    let current = (field.get)(client::settings(app));
    let control = choice(app, id, options, Some(current), false, move |app, value, tx| {
        client::update(app, tx, |s| (field.set)(s, value));
    });
    device(app, id, field).control(control)
}

/// A select over typed values. `None` shows as mixed.
pub fn choice<T: Clone + PartialEq + 'static>(
    app: &App,
    id: &str,
    options: Vec<(T, String)>,
    current: Option<T>,
    disabled: bool,
    change: impl Fn(&mut App, T, &mut Tx) + 'static,
) -> El {
    let chosen = options.iter().position(|(value, _)| Some(value) == current.as_ref());
    let select = Select::new(format!("{id}-select"), index::title(app, id))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .disabled(disabled)
        .placeholder(mixed_word(app));
    let select = options
        .iter()
        .enumerate()
        .fold(select, |select, (at, (_, label))| select.option(at.to_string(), label));
    let select = match chosen {
        Some(at) => select.current(at.to_string()),
        None => select,
    };
    select
        .on_change(move |app, at, tx| {
            if let Some((value, _)) = at.parse::<usize>().ok().and_then(|at| options.get(at)) {
                change(app, value.clone(), tx);
            }
        })
        .build(app)
}

pub fn mixed_word(app: &App) -> String {
    t_in(app, "values differ across targets", "Mixed", &[])
}

/// The connected servers and projects a change goes to.
#[derive(Clone)]
pub struct Scoped {
    pub kind: Kind,
    pub targets: Rc<[Target]>,
    /// Why nothing here can change.
    blocked: Option<String>,
}

/// What a scoped setting shows.
pub struct Shown<T> {
    /// The first target's value, or the default without one.
    pub value: T,
    pub mixed: bool,
}

impl Scoped {
    pub fn new(app: &App) -> Self {
        let found = scope::scope(app);
        let ready = |target: &Target| scope::is_ready(app, &target.environment);
        let targets: Rc<[Target]> = found.targets.iter().filter(|t| ready(t)).cloned().collect();
        let loading = found.targets.iter().any(|t| app.environments.contains_key(&t.environment));
        let blocked = targets.is_empty().then(|| {
            if loading {
                t(app, "Loading…", &[])
            } else {
                t(app, "Reconnect the selected environment to change this setting.", &[])
            }
        });
        Self { kind: found.kind, targets, blocked }
    }

    /// Only the targets whose server has a setting. None when no server does.
    pub fn having(&self, app: &App, key: &str) -> Option<Self> {
        let has = |target: &&Target| server::has_setting(app, &target.environment, key);
        let targets: Rc<[Target]> = self.targets.iter().filter(has).cloned().collect();
        (!targets.is_empty()).then(|| Self { targets, ..self.clone() })
    }

    pub fn in_project(&self) -> bool {
        matches!(self.kind, Kind::Project | Kind::Checkout)
    }

    pub fn read<T>(&self, app: &App, get: impl Fn(&ServerSettings) -> T) -> Vec<T> {
        let read = |target: &Target| match &target.project {
            Some(project) => get(&server::project_settings(app, &target.environment, project)),
            None => get(server::settings(app, &target.environment)),
        };
        self.targets.iter().map(read).collect()
    }

    pub fn shown<T: PartialEq>(&self, app: &App, field: Field<ServerSettings, T>) -> Shown<T> {
        let mut values = self.read(app, field.get).into_iter();
        let value = values.next();
        let mixed = value.as_ref().is_some_and(|first| values.any(|other| other != *first));
        Shown { value: value.unwrap_or_else(|| (field.get)(&ServerSettings::default())), mixed }
    }

    /// Changes every target.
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

    pub fn set<T: Clone + 'static>(
        &self,
        app: &mut App,
        tx: &mut Tx,
        field: Field<ServerSettings, T>,
        value: T,
    ) {
        self.update(app, tx, |settings| (field.set)(settings, value.clone()));
    }

    fn overrides(&self, app: &App, wire: &str) -> bool {
        self.targets.iter().any(|target| {
            let all = &server::settings(app, &target.environment).project_settings_overrides;
            let project = target.project.as_ref().and_then(|project| all.get(&**project));
            project.is_some_and(|project| project.contains_key(wire))
        })
    }

    /// Why this one setting cannot change here.
    pub fn locked(&self, app: &App, wire: &str) -> Option<String> {
        let managed =
            self.targets.iter().find_map(|target| managed(app, &target.environment, wire));
        if managed.is_some() || self.blocked.is_some() {
            return managed.or_else(|| self.blocked.clone());
        }
        let everywhere = self.in_project() && !PROJECT_SETTINGS.contains(&wire);
        everywhere
            .then(|| t(app, "Environment-wide setting. Select All projects to change it.", &[]))
    }

    /// The row of a server setting: where its value comes from, a lock, and a reset that puts the
    /// default back, or in a project follows the environment again.
    pub fn row<T: PartialEq + 'static>(
        &self,
        app: &App,
        id: &str,
        wire: &'static str,
        field: Field<ServerSettings, T>,
    ) -> SettingsRow {
        let shown = self.shown(app, field);
        let changed = shown.mixed || shown.value != (field.get)(&ServerSettings::default());
        self.row_if(app, id, wire, field, changed)
    }

    /// [`Self::row`] for values that `==` does not tell apart well. `changed` is whether the
    /// environment's value differs from the default.
    pub fn row_if<T: PartialEq + 'static>(
        &self,
        app: &App,
        id: &str,
        wire: &'static str,
        field: Field<ServerSettings, T>,
        changed: bool,
    ) -> SettingsRow {
        let shown = self.shown(app, field);
        let overrides = self.in_project() && self.overrides(app, wire);
        let source = if shown.mixed {
            Some(t(app, "Mixed across selected environments", &[]))
        } else if overrides {
            Some(t(app, "Overridden for this project", &[]))
        } else if self.in_project() && PROJECT_SETTINGS.contains(&wire) {
            Some(t(app, "Inherited from environment", &[]))
        } else {
            None
        };
        let mark = source.map(|words| {
            text(words).font(font::SMALL).color(app.colors.text_faint).wrap().shrink()
        });
        let locked = self.locked(app, wire);
        let changed = if self.in_project() { overrides } else { changed };
        let row = named(app, id).locked(locked.clone());
        let row = match mark {
            Some(mark) => row.after_title(mark),
            None => row,
        };
        if !changed || locked.is_some() {
            return row;
        }
        let scoped = self.clone();
        row.on_reset(move |app, tx| {
            app.get_mut::<Settings>().drafts.clear();
            if !scoped.in_project() {
                scoped.update(app, tx, |s| {
                    (field.set)(s, (field.get)(&ServerSettings::default()));
                });
                return;
            }
            for target in &*scoped.targets {
                if let Some(project) = &target.project {
                    server::clear_project_override(app, tx, &target.environment, project, wire);
                }
            }
        })
    }

    pub fn switch(
        &self,
        app: &App,
        id: &str,
        wire: &'static str,
        about: &str,
        field: Field<ServerSettings, bool>,
    ) -> SettingsRow {
        let shown = self.shown(app, field);
        let scoped = self.clone();
        let control = Toggle::new(format!("{id}-switch"), index::title(app, id), shown.value)
            .mixed(shown.mixed)
            .hide_label()
            .on_change(move |app, on, tx| scoped.set(app, tx, field, on))
            .switch(app);
        self.row(app, id, wire, field).description(t(app, about, &[])).control(control)
    }
}

/// Who manages a setting, when an organization's policy locks it.
fn managed(app: &App, environment: &str, path: &str) -> Option<String> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    let inside = |outer: &str, inner: &str| {
        inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let locked = policy["lockedSettings"].as_array()?;
    let mut locked = locked.iter().filter_map(Value::as_str);
    let organization = policy["organization"].as_str()?;
    locked
        .any(|locked| inside(locked, path) || inside(path, locked))
        .then(|| t(app, "Managed by {organization}.", &[("organization", organization.into())]))
}

/// Settings few people change, folded away. They open by themselves when search leads to one.
pub fn advanced(app: &App, key: &'static str, ids: &[&str], rows: Vec<El>) -> El {
    let c = &app.colors;
    let open = app.get::<Settings>().unfolded.contains(key)
        || ids.iter().any(|id| jump::is_wanted(app, id));
    let label = t(app, "Advanced", &[]);
    let header = row()
        .key(format!("{key}-advanced"))
        .w_full()
        .h(40.0)
        .px(16.0)
        .gap(6.0)
        .items_center()
        .radius(12.0)
        .role("button")
        .label(label.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .cursor(rune::Cursor::Pointer)
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let unfolded = &mut app.get_mut::<Settings>().unfolded;
            if open {
                unfolded.remove(key);
            } else {
                unfolded.insert(key);
            }
            tx.animated();
        })
        .child(text(label).font(font::BODY_MEDIUM).color(c.text_muted))
        .child(disclosure_chevron(app, open, 14.0));
    let mut inside = rune::col().w_full();
    for row in rows {
        inside = inside.child(t3_ui::settings_line(app)).child(row);
    }
    rune::col().w_full().child(header).child(motion::expand(
        format!("{key}-advanced-rows"),
        open,
        inside,
    ))
}

/// The text of a field that saves when the person is done with it, not on every key.
pub fn draft(app: &App, key: &str, saved: &str) -> TextEdit {
    app.get::<Settings>().drafts.shown(key, saved)
}

/// For `on_edit`: starts from the saved text the first time.
pub fn drafting(key: String, saved: String) -> impl Fn(&mut App) -> &mut TextEdit {
    move |app| app.get_mut::<Settings>().drafts.edit(&key, &saved)
}

/// The typed text, once. `None` when nothing was typed since the last save.
pub fn take_draft(app: &mut App, key: &str) -> Option<String> {
    app.get_mut::<Settings>().drafts.take(key)
}

/// A whole number that saves on Return or when the field is left. `None` shows as mixed.
pub fn number(
    app: &App,
    key: String,
    label: &str,
    value: Option<u32>,
    range: std::ops::RangeInclusive<u32>,
    width: f32,
    save: impl Fn(&mut App, u32, &mut Tx) + Clone + 'static,
) -> El {
    let saved = value.map(|value| value.to_string()).unwrap_or_default();
    let commit = {
        let key = key.clone();
        move |app: &mut App, tx: &mut Tx| {
            let typed = take_draft(app, &key).and_then(|typed| typed.trim().parse::<u32>().ok());
            let typed = typed.map(|typed| typed.clamp(*range.start(), *range.end()));
            if let Some(typed) = typed.filter(|typed| Some(*typed) != value) {
                save(app, typed, tx);
            }
        }
    };
    let field = input(&draft(app, &key, &saved), label, FieldSize::Sm)
        .placeholder(if value.is_none() { mixed_word(app) } else { String::new() })
        .on_edit(drafting(key.clone(), saved))
        .on_submit(commit.clone())
        .on_blur(commit)
        .build(&app.kit)
        .key(format!("{key}-field"));
    row().w(width).child(field.w_full())
}
