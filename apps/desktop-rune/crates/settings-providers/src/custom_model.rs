//! The name and composer options of a model someone added.

use rune::TextEdit;
use t3_core::App;
use t3_prefs::server::{ModelOptionDescriptor, SelectChoice};
use t3_prefs::{t, t_in};

use crate::models::Custom;

#[derive(Default)]
pub struct Draft {
    pub slug: String,
    pub name: TextEdit,
    pub options: Vec<Opt>,
    pub error: Option<String>,
    pub next_id: u64,
}

pub struct Opt {
    /// Tells two options apart while they are edited.
    pub key: u64,
    pub is_toggle: bool,
    pub id: TextEdit,
    pub label: TextEdit,
    pub description: Option<String>,
    pub on: Option<bool>,
    pub choices: Vec<Choice>,
}

pub struct Choice {
    pub key: u64,
    pub id: TextEdit,
    pub label: TextEdit,
    pub description: Option<String>,
    pub is_default: bool,
}

/// An option T3 Code knows how to pass to a driver.
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    /// Empty for an on/off option.
    pub choices: &'static [(&'static str, &'static str)],
    pub default: &'static str,
}

pub const EFFORT: &[(&str, &str)] =
    &[("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra High")];
pub const CLAUDE_EFFORT: &[(&str, &str)] = &[
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra High"),
    ("max", "Max"),
];
pub const PI_THINKING: &[(&str, &str)] = &[
    ("off", "Off"),
    ("minimal", "Minimal"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra High"),
    ("max", "Max"),
];

pub const fn pick(
    id: &'static str,
    label: &'static str,
    choices: &'static [(&'static str, &'static str)],
    default: &'static str,
) -> Preset {
    Preset { id, label, choices, default }
}

pub const fn flag(id: &'static str, label: &'static str) -> Preset {
    Preset { id, label, choices: &[], default: "" }
}

pub const FAST: Preset = flag("fastMode", "Fast Mode");
pub const THINKING: Preset = flag("thinking", "Thinking");

pub fn presets(driver: &str) -> &'static [Preset] {
    match driver {
        "codex" => {
            const {
                &[
                    pick("reasoningEffort", "Reasoning", EFFORT, "medium"),
                    pick(
                        "serviceTier",
                        "Speed",
                        &[("default", "Standard"), ("fast", "Fast")],
                        "default",
                    ),
                ]
            }
        }
        "claudeAgent" => {
            const { &[pick("effort", "Reasoning", CLAUDE_EFFORT, "high"), FAST, THINKING] }
        }
        "githubCopilot" => const { &[pick("reasoningEffort", "Reasoning", EFFORT, "medium")] },
        "cursor" => const { &[pick("reasoning", "Reasoning", EFFORT, "medium"), FAST, THINKING] },
        "pi" => const { &[pick("thinking", "Thinking", PI_THINKING, "medium")] },
        "opencode" => {
            const {
                &[
                    pick("variant", "Reasoning", EFFORT, "medium"),
                    pick("agent", "Agent", &[("build", "Build"), ("plan", "Plan")], "build"),
                ]
            }
        }
        _ => &[],
    }
}

pub fn preset_label(app: &App, preset: &Preset) -> String {
    t_in(app, "model option name", preset.label, &[])
}

pub fn choice_label(app: &App, preset: &Preset, label: &str) -> String {
    let context = match preset.id {
        "serviceTier" => "speed tier",
        "agent" => "OpenCode agent name",
        _ => "reasoning level",
    };
    t_in(app, context, label, &[])
}

pub fn placeholder(driver: &str) -> &'static str {
    match driver {
        "codex" => "gpt-6.7-codex-ultra-preview",
        "claudeAgent" => "claude-sonnet-5",
        "githubCopilot" => "claude-sonnet-5.6",
        "cursor" => "claude-sonnet-4-6",
        "opencode" => "openai/gpt-5",
        "pi" => "anthropic/claude-sonnet-5",
        _ => "model-slug",
    }
}

impl Draft {
    pub fn of(model: &Custom) -> Self {
        let name = if model.name == model.slug { "" } else { &model.name };
        let mut draft =
            Self { slug: model.slug.clone(), name: TextEdit::new(name), ..Self::default() };
        draft.take(&model.options);
        draft
    }

    pub fn key(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Leaves out choices made by typing a word in the prompt, which need more than an option.
    pub fn take(&mut self, options: &[ModelOptionDescriptor]) {
        self.options.clear();
        for option in options {
            let key = self.key();
            let opt = match option {
                ModelOptionDescriptor::Boolean {
                    id, label, description, current_value, ..
                } => Opt {
                    key,
                    is_toggle: true,
                    id: TextEdit::new(id.as_str()),
                    label: TextEdit::new(label.as_str()),
                    description: description.clone(),
                    on: *current_value,
                    choices: Vec::new(),
                },
                ModelOptionDescriptor::Select {
                    id,
                    label,
                    description,
                    options,
                    current_value,
                    prompt_injected_values: typed,
                    ..
                } => {
                    let kept: Vec<_> =
                        options.iter().filter(|choice| !typed.contains(&choice.id)).collect();
                    let current = kept.iter().position(|it| Some(&it.id) == current_value.as_ref());
                    let default = current.or_else(|| kept.iter().position(|it| it.is_default));
                    let choices = kept.iter().enumerate().map(|(index, choice)| Choice {
                        key: self.key(),
                        id: TextEdit::new(choice.id.as_str()),
                        label: TextEdit::new(choice.label.as_str()),
                        description: choice.description.clone(),
                        is_default: Some(index) == default,
                    });
                    Opt {
                        key,
                        is_toggle: false,
                        id: TextEdit::new(id.as_str()),
                        label: TextEdit::new(label.as_str()),
                        description: description.clone(),
                        on: None,
                        choices: choices.collect(),
                    }
                }
            };
            self.options.push(opt);
        }
    }

    pub fn problem(&self, app: &App) -> Option<String> {
        let ids: Vec<&str> = self.options.iter().map(|option| option.id.text.trim()).collect();
        for (index, option) in self.options.iter().enumerate() {
            let (position, id) = (index + 1, ids[index]);
            if id.is_empty() {
                return Some(t!(app, "Option {position} needs an id.", position = position));
            }
            if ids[..index].contains(&id) {
                let words = "Option {position}: id \"{id}\" is used twice.";
                return Some(t!(app, words, position = position, id = id));
            }
            if option.label.text.trim().is_empty() {
                return Some(t!(app, "Option {position} needs a label.", position = position));
            }
            if option.is_toggle {
                continue;
            }
            if option.choices.is_empty() {
                let words = "Option {position} needs at least one choice.";
                return Some(t!(app, words, position = position));
            }
            let choices: Vec<&str> = option.choices.iter().map(|it| it.id.text.trim()).collect();
            for (index, id) in choices.iter().enumerate() {
                if id.is_empty() {
                    let words = "Option {position} has a choice without a value.";
                    return Some(t!(app, words, position = position));
                }
                if choices[..index].contains(id) {
                    let words = "Option {position}: choice \"{choiceId}\" is used twice.";
                    return Some(t!(app, words, position = position, choiceId = *id));
                }
            }
        }
        None
    }

    pub fn finish(&self, app: &App) -> Result<Custom, String> {
        match self.problem(app) {
            Some(problem) => Err(problem),
            None => Ok(self.model()),
        }
    }

    pub fn model(&self) -> Custom {
        let trimmed = |edit: &TextEdit| edit.text.trim().to_owned();
        let options = self.options.iter().map(|option| {
            let (id, label) = (trimmed(&option.id), trimmed(&option.label));
            let description = option.description.clone();
            if option.is_toggle {
                let current_value = option.on;
                return ModelOptionDescriptor::Boolean {
                    id,
                    label,
                    description,
                    current_value,
                    role: None,
                };
            }
            let choice = |choice: &Choice| {
                let id = trimmed(&choice.id);
                let label = Some(trimmed(&choice.label)).filter(|label| !label.is_empty());
                SelectChoice {
                    label: label.unwrap_or_else(|| id.clone()),
                    id,
                    description: choice.description.clone(),
                    is_default: choice.is_default,
                }
            };
            let default = option.choices.iter().find(|choice| choice.is_default);
            ModelOptionDescriptor::Select {
                id,
                label,
                description,
                options: option.choices.iter().map(choice).collect(),
                current_value: default.map(|choice| trimmed(&choice.id)),
                prompt_injected_values: Vec::new(),
                role: None,
            }
        });
        let name = trimmed(&self.name);
        Custom {
            slug: self.slug.clone(),
            name: if name.is_empty() { self.slug.clone() } else { name },
            options: options.collect(),
        }
    }

    pub fn option(&mut self, key: u64) -> Option<&mut Opt> {
        self.error = None;
        self.options.iter_mut().find(|option| option.key == key)
    }

    pub fn choice(&mut self, option: u64, choice: u64) -> Option<&mut Choice> {
        self.option(option)?.choices.iter_mut().find(|it| it.key == choice)
    }
}

/// `None` makes an option to fill in by hand.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_options_keep_one_default_and_drop_typed_choices() {
        let choice = |id: &str, is_default| SelectChoice {
            id: id.into(),
            label: id.into(),
            description: None,
            is_default,
        };
        let effort = ModelOptionDescriptor::Select {
            id: "effort".into(),
            label: "Reasoning".into(),
            description: None,
            options: vec![choice("low", true), choice("high", false), choice("ultrathink", false)],
            current_value: Some("high".into()),
            prompt_injected_values: vec!["ultrathink".into()],
            role: Some("reasoning".into()),
        };
        let model = Custom { slug: "m".into(), name: "m".into(), options: vec![effort] };
        let saved = Draft::of(&model).model();
        let ModelOptionDescriptor::Select { options, current_value, .. } = &saved.options[0] else {
            panic!("a select stays one");
        };
        assert_eq!(*options, [choice("low", false), choice("high", true)]);
        assert_eq!(current_value.as_deref(), Some("high"));
        assert_eq!(saved.name, "m");
    }
}
