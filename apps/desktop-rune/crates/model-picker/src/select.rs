//! A model field for settings pages, bots and scheduled tasks. It keeps nothing of its own: it
//! shows the model it is given and hands back the one picked.

use std::rc::Rc;

use rune::{El, Tx, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_prefs::types::ModelSelection;
use t3_ui::{Icon, font, icon, outline_badge};

use crate::catalog::{Catalog, Keep, is_same_model};
use crate::control::{Label, suffix};
use crate::effort;
use crate::mark::Mark;
use crate::options::Ultrathink;
use crate::picker::{self, Change, Subject};
use crate::rules::{Shown, some};

type Pick = Rc<dyn Fn(&mut App, &mut Tx, ModelSelection)>;

/// ```ignore
/// ModelSelect::new("title-model", &environment)
///     .current(settings.default_model_selection.as_ref())
///     .on_change(|app, tx, model| save(app, tx, model))
///     .build(app)
/// ```
#[must_use]
pub struct ModelSelect {
    key: String,
    environment: String,
    project: Option<String>,
    current: Option<ModelSelection>,
    placeholder: Option<String>,
    for_text: bool,
    disabled: bool,
    change: Pick,
}

impl ModelSelect {
    pub fn new(key: impl Into<String>, environment: impl Into<String>) -> Self {
        Self {
            key: format!("model-select:{}", key.into()),
            environment: environment.into(),
            project: None,
            current: None,
            placeholder: None,
            for_text: false,
            disabled: false,
            change: Rc::new(|_, _, _| {}),
        }
    }

    /// Offers the providers turned on in this project rather than on the server.
    pub fn project(mut self, project: impl Into<String>) -> Self {
        self.project = Some(project.into());
        self
    }

    pub fn current(mut self, model: Option<&ModelSelection>) -> Self {
        self.current = model.cloned();
        self
    }

    /// Shown while there is no model, in place of "Choose model".
    pub fn placeholder(mut self, words: impl Into<String>) -> Self {
        self.placeholder = Some(words.into());
        self
    }

    /// Leaves out providers that cannot write titles and commit messages.
    pub fn for_text(mut self) -> Self {
        self.for_text = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Runs on every pick of a model or one of its options, with what to save.
    pub fn on_change(
        mut self,
        change: impl Fn(&mut App, &mut Tx, ModelSelection) + 'static,
    ) -> Self {
        self.change = Rc::new(change);
        self
    }

    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let catalog = offered(app, &self.environment, self.project.as_deref(), self.for_text);
        let current = self.current.as_ref();
        let shown = Shown {
            instance: current.map(|it| it.instance_id.clone()),
            missing: None,
            model: current.map(|it| it.model.clone()).unwrap_or_default(),
            options: current.and_then(|it| it.options.clone()).unwrap_or_default(),
        };
        let (environment, project) = (self.environment.clone(), self.project.clone());
        let (current, for_text, change) = (self.current.clone(), self.for_text, self.change);
        let on_change = move |app: &mut App, tx: &mut Tx, picked: Change| {
            let catalog = offered(app, &environment, project.as_deref(), for_text);
            let picked = pick(&catalog, current.as_ref(), picked);
            if let Some(picked) = picked {
                change(app, tx, picked);
            }
        };
        let subject = Subject {
            key: &self.key,
            environment: &self.environment,
            catalog: &catalog,
            shown: &shown,
            lock: None,
            several: &[],
            ultrathink: Ultrathink::None,
            keep_hidden: true,
            change: Rc::new(on_change),
        };
        let anchor = format!("{}-trigger", self.key);
        picker::popup(app, &subject, &anchor, || None);

        let field = row()
            .key(anchor)
            .h(32.0)
            .px(10.0)
            .gap(8.0)
            .items_center()
            .radius(8.0)
            .fill(c.raised)
            .border(1.0, c.overlay_border)
            .hover_fill(c.row_hover)
            .hover_group()
            .focus_ring(1.5, -1.5, c.focus)
            .focusable(true)
            .press_on_return()
            .expanded(t3_ui::is_open(app, &self.key));
        let choose = self.placeholder.unwrap_or_else(|| t(app, "Choose model", &[]));
        let name = |words: String| text(words).font(font::BODY).color(c.text).truncate().shrink();
        let field = match (subject.entry(), &self.current) {
            (Some(entry), _) => {
                let label = Label::of(app, &subject, entry);
                field
                    .child(Mark::of(&catalog.entries, entry).view(app, 16.0))
                    .child(name(label.short))
                    .children(suffix(app, &effort::summary(app, &subject), c.text_muted))
                    .children(
                        label
                            .is_unavailable
                            .then(|| outline_badge(app, t(app, "Unavailable", &[]))),
                    )
            }
            // The account was removed. Its model says which one to replace.
            (None, Some(gone)) => field
                .child(icon(Icon::TriangleAlert, 16.0).color(c.attention))
                .child(name(t3_prefs::server::readable_slug(&gone.model)))
                .child(outline_badge(app, t(app, "Unavailable", &[]))),
            (None, None) => field.child(name(choose).color(c.text_muted)),
        };
        let field = field.child(icon(Icon::ChevronDown, 14.0).color(c.text_muted));
        if self.disabled {
            return field.disabled(true).opacity(0.64);
        }
        let (key, environment) = (self.key.clone(), self.environment.clone());
        field.on_press(move |app: &mut App, tx: &mut Tx| {
            picker::toggle(app, tx, &key, &environment);
        })
    }
}

fn offered<'a>(
    app: &'a App,
    environment: &str,
    project: Option<&'a str>,
    for_text: bool,
) -> Catalog<'a> {
    let all = Catalog::of(app, environment, project);
    if for_text { all.for_text() } else { all }
}

/// The model after a change. Another model starts from its own defaults.
pub fn pick(
    catalog: &Catalog,
    current: Option<&ModelSelection>,
    change: Change,
) -> Option<ModelSelection> {
    let picked = match change {
        Change::Options { options, .. } => {
            ModelSelection { options: some(&options), ..current?.clone() }
        }
        Change::Model { instance, model, .. } => {
            let entry = catalog.entry(&instance)?;
            let keep = Keep { unavailable: true, hidden: true };
            let model = catalog.resolve(entry, Some(&model), keep)?;
            let is_same = |it: &&ModelSelection| {
                it.instance_id == instance && is_same_model(entry.driver(), &it.model, &model)
            };
            let options = current.filter(is_same).and_then(|it| it.options.clone());
            ModelSelection { instance_id: instance, model, options }
        }
    };
    Some(catalog.sendable(&picked))
}
