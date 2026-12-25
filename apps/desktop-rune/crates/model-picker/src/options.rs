//! A model's options (effort, speed, context size and what else its agent offers) and the values
//! it runs with.

use t3_prefs::server::{ModelCapabilities, ModelOptionDescriptor as Control, SelectChoice};
use t3_prefs::types::{ModelOption, OptionValue};

/// The ids agents give the setting for how hard a model thinks.
const EFFORT_IDS: [&str; 8] = [
    "reasoningEffort",
    "effort",
    "reasoning",
    "variant",
    "reasoning_effort",
    "thinking_level",
    "thought_level",
    "thinking",
];

/// The choice that leaves a variant to the agent.
const DEFAULT_VARIANT: &str = "t3:default";

pub fn id(control: &Control) -> &str {
    match control {
        Control::Select { id, .. } | Control::Boolean { id, .. } => id,
    }
}

pub fn label(control: &Control) -> &str {
    match control {
        Control::Select { label, .. } | Control::Boolean { label, .. } => label,
    }
}

pub fn is_effort(control: &Control) -> bool {
    let (id, role) = match control {
        Control::Select { id, role, .. } | Control::Boolean { id, role, .. } => (id, role),
    };
    role.as_deref() == Some("reasoning") || EFFORT_IDS.contains(&id.as_str())
}

/// The choices a person can pick. The others are set by typing a word in the prompt.
pub fn choices(control: &Control) -> impl Iterator<Item = &SelectChoice> {
    let (options, typed) = match control {
        Control::Select { options, prompt_injected_values, .. } => {
            (options.as_slice(), prompt_injected_values.as_slice())
        }
        Control::Boolean { .. } => (&[][..], &[][..]),
    };
    options.iter().filter(|choice| !typed.contains(&choice.id))
}

pub fn value(control: &Control) -> Option<OptionValue> {
    match control {
        Control::Select { current_value, .. } => current_value.clone().map(OptionValue::Text),
        Control::Boolean { current_value, .. } => current_value.map(OptionValue::Bool),
    }
}

pub fn chosen(control: &Control) -> Option<&SelectChoice> {
    let Control::Select { options, current_value: Some(current), .. } = control else {
        return None;
    };
    options.iter().find(|choice| choice.id == *current)
}

pub fn is_on(control: &Control) -> bool {
    matches!(control, Control::Boolean { current_value: Some(true), .. })
}

/// What a model offers, each control holding the value it would run with.
pub fn controls(capabilities: Option<&ModelCapabilities>, saved: &[ModelOption]) -> Vec<Control> {
    let offered = capabilities.map_or(&[][..], |it| it.option_descriptors.as_slice());
    let has = |wanted: &str| offered.iter().any(|it| id(it) == wanted);
    let saved = split_ultracode(saved, has("ultracode"));
    let saved_value =
        |wanted: &str| saved.iter().find(|it| it.id == wanted).map(|option| &option.value);

    offered
        .iter()
        .cloned()
        .filter_map(|mut control| {
            match &mut control {
                Control::Boolean { id, current_value, .. } => match saved_value(id) {
                    Some(OptionValue::Bool(on)) => *current_value = Some(*on),
                    _ if id == "fastMode" => *current_value = Some(false),
                    _ => {}
                },
                Control::Select { id, options, current_value, prompt_injected_values, .. } => {
                    // Plan mode is not offered anywhere in the app.
                    if id == "agent" && options.iter().any(|choice| choice.id == "plan") {
                        options.retain(|choice| choice.id != "plan");
                        if options.is_empty() {
                            return None;
                        }
                    }
                    let picked = match saved_value(id) {
                        Some(OptionValue::Text(text)) => Some(text.as_str()),
                        _ => None,
                    };
                    let listed = |wanted: &str| options.iter().any(|choice| choice.id == wanted);
                    let default =
                        || options.iter().find(|choice| choice.is_default).map(|it| it.id.clone());
                    *current_value = match picked {
                        Some(typed) if prompt_injected_values.iter().any(|it| it == typed) => {
                            default()
                        }
                        Some(picked) if options.is_empty() || listed(picked) => {
                            Some(picked.to_owned())
                        }
                        // Without a pick nobody knows which variant the agent runs.
                        _ if id == "variant" => {
                            listed(DEFAULT_VARIANT).then(|| DEFAULT_VARIANT.to_owned())
                        }
                        _ => {
                            let current = current_value.take().filter(|it| listed(it));
                            current.or_else(default)
                        }
                    };
                }
            }
            Some(control)
        })
        .collect()
}

/// Ultracode was an effort level, and is now a switch beside the extra high level.
fn split_ultracode(saved: &[ModelOption], has_switch: bool) -> Vec<ModelOption> {
    let is_level = |option: &ModelOption| {
        option.id == "effort" && option.value == OptionValue::Text("ultracode".into())
    };
    if !has_switch || !saved.iter().any(is_level) {
        return saved.to_vec();
    }
    let rest = saved.iter().filter(|it| !is_level(it) && it.id != "ultracode").cloned();
    rest.chain([
        ModelOption { id: "effort".into(), value: OptionValue::Text("xhigh".into()) },
        ModelOption { id: "ultracode".into(), value: OptionValue::Bool(true) },
    ])
    .collect()
}

/// Every option after one was changed.
pub fn changed(controls: &[Control], changed: &str, to: OptionValue) -> Vec<ModelOption> {
    controls
        .iter()
        .filter_map(|control| {
            let value = if id(control) == changed { Some(to.clone()) } else { value(control) };
            Some(ModelOption { id: id(control).to_owned(), value: value? })
        })
        .collect()
}

/// The saved options a model still understands, as they are sent to the server.
pub fn for_sending(
    driver: &str,
    capabilities: Option<&ModelCapabilities>,
    saved: &[ModelOption],
) -> Vec<ModelOption> {
    let Some(capabilities) = capabilities.filter(|_| driver != "antigravity") else {
        return Vec::new();
    };
    let has_switch = capabilities.option_descriptors.iter().any(|it| id(it) == "ultracode");
    let mut saved = split_ultracode(saved, has_switch);
    if driver == "codex" {
        rename_codex_speed(capabilities, &mut saved);
    }
    let has_fast = capabilities.option_descriptors.iter().any(|it| id(it) == "fastMode");
    if has_fast && !saved.iter().any(|it| it.id == "fastMode") {
        saved.push(ModelOption { id: "fastMode".into(), value: OptionValue::Bool(false) });
    }
    controls(Some(capabilities), &saved)
        .iter()
        .filter(|control| saved.iter().any(|it| it.id == id(control)))
        .filter_map(|control| {
            Some(ModelOption { id: id(control).to_owned(), value: value(control)? })
        })
        .collect()
}

/// Codex has called its fast tier "fast", "priority" and a switch named fast mode.
fn rename_codex_speed(capabilities: &ModelCapabilities, saved: &mut Vec<ModelOption>) {
    let text = |value: &OptionValue, wanted: &str| *value == OptionValue::Text(wanted.into());
    let was_fast = saved.iter().any(|it| {
        it.id == "serviceTier" && (text(&it.value, "fast") || text(&it.value, "priority"))
            || it.id == "fastMode" && it.value == OptionValue::Bool(true)
    });
    if !was_fast {
        return;
    }
    let tier = capabilities.option_descriptors.iter().find(|it| id(it) == "serviceTier");
    let is_fast = |choice: &&SelectChoice| speed(choice) == Some(Speed::Fast);
    if let Some(fast) = tier.and_then(|tier| choices(tier).find(is_fast)) {
        saved.retain(|it| it.id != "serviceTier" && it.id != "fastMode");
        saved.push(ModelOption {
            id: "serviceTier".into(),
            value: OptionValue::Text(fast.id.clone()),
        });
    }
}

/// Options of a model its agent does not list now, kept as they were saved.
pub fn without_plan(saved: &[ModelOption]) -> Vec<ModelOption> {
    let is_plan =
        |it: &ModelOption| it.id == "agent" && it.value == OptionValue::Text("plan".into());
    saved.iter().filter(|it| !is_plan(it)).cloned().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Fast,
    Ultrafast,
}

pub fn speed(tier: &SelectChoice) -> Option<Speed> {
    match (tier.id.as_str(), tier.label.as_str()) {
        ("default", _) => None,
        ("ultrafast", _) | (_, "Ultrafast") => Some(Speed::Ultrafast),
        ("fast" | "priority", _) | (_, "Fast") => Some(Speed::Fast),
        _ => None,
    }
}

/// A model's controls by where the picker shows them.
pub struct Groups<'a> {
    pub effort: Option<&'a Control>,
    pub others: Vec<&'a Control>,
    /// Service tiers.
    pub tiers: Option<&'a Control>,
    pub fast: Option<&'a Control>,
    pub ultracode: Option<&'a Control>,
}

pub fn groups(controls: &[Control]) -> Groups<'_> {
    let named = |wanted: &str, select: bool| {
        controls
            .iter()
            .find(|it| id(it) == wanted && matches!(it, Control::Select { .. }) == select)
    };
    let tiers = named("serviceTier", true);
    let fast = named("fastMode", false);
    let ultracode = named("ultracode", false);
    let in_footer = |control: &Control| {
        [tiers, fast, ultracode].into_iter().flatten().any(|it| id(it) == id(control))
    };
    let is_select = |control: &&Control| matches!(control, Control::Select { .. });
    let rest = controls.iter().filter(|control| !in_footer(control));
    let (selects, switches): (Vec<&Control>, Vec<&Control>) = rest.partition(is_select);
    let mut others: Vec<&Control> = selects.into_iter().chain(switches).collect();
    let effort = others.iter().position(|it| is_effort(it)).map(|at| others.remove(at));
    Groups { effort, others, tiers, fast, ultracode }
}

/// How many of the effort bars are filled, or a level's own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bars {
    pub count: usize,
    pub filled: usize,
    pub label: String,
    /// The level lies off the scale, so its name says more than bars.
    pub is_special: bool,
}

pub fn bars(control: &Control) -> Option<Bars> {
    const NAMED: [&str; 7] =
        ["ultracode", "max", "default", "auto", DEFAULT_VARIANT, "ultra", "persistent"];
    let is_off = |choice: &&SelectChoice| matches!(choice.id.as_str(), "off" | "none");
    let current = chosen(control)?;
    let ordinary: Vec<&SelectChoice> =
        choices(control).filter(|choice| !NAMED.contains(&choice.id.as_str())).collect();
    if !(2..=7).contains(&ordinary.len()) {
        return None;
    }
    // Some agents list levels from high to low; an off level at the end gives that away.
    let levels: Vec<&SelectChoice> = if ordinary.last().is_some_and(is_off) {
        ordinary.into_iter().rev().collect()
    } else {
        ordinary
    };
    let starts_off = levels.first().is_some_and(is_off);
    let count = levels.len() - usize::from(starts_off);
    let label = current.label.clone();
    let Some(at) = levels.iter().position(|choice| choice.id == current.id) else {
        return Some(Bars { count, filled: count, label, is_special: true });
    };
    Some(Bars { count, filled: at + usize::from(!starts_off), label, is_special: false })
}

/// Where the word "ultrathink" stands in a prompt. Claude reads it as a level of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ultrathink {
    #[default]
    None,
    /// Only as the "Ultrathink:" the prompt starts with, which picking a level takes away.
    Prefix,
    /// In the text itself, where only the writer can remove it.
    Body,
}

impl Ultrathink {
    pub fn of(prompt: &str) -> Self {
        let rest = without_ultrathink(prompt);
        if has_word(rest) {
            Self::Body
        } else if rest.len() != prompt.len() {
            Self::Prefix
        } else {
            Self::None
        }
    }

    /// Whether the word decides this model's effort.
    pub fn applies(self, controls: &[Control]) -> bool {
        let first = controls.iter().find_map(|control| match control {
            Control::Select { prompt_injected_values, .. } => Some(prompt_injected_values),
            Control::Boolean { .. } => None,
        });
        self != Self::None && first.is_some_and(|typed| !typed.is_empty())
    }
}

/// The prompt without the "Ultrathink:" it starts with.
pub fn without_ultrathink(prompt: &str) -> &str {
    const PREFIX: &str = "ultrathink:";
    match prompt.get(..PREFIX.len()) {
        Some(start) if start.eq_ignore_ascii_case(PREFIX) => prompt[PREFIX.len()..].trim_start(),
        _ => prompt,
    }
}

fn has_word(text: &str) -> bool {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    text.split(|letter| !is_word(letter)).any(|word| word.eq_ignore_ascii_case("ultrathink"))
}
