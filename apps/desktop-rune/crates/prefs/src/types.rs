//! Values used by both client and server settings.

use std::collections::BTreeMap;

use rune::{Chord, ChordMod};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::decode::or_default;

/// Which provider account, which model, and that model's options.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelection {
    #[serde(alias = "provider")]
    pub instance_id: String,
    pub model: String,
    #[serde(default, deserialize_with = "options", skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<ModelOption>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelOption {
    pub id: String,
    pub value: OptionValue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValue {
    Bool(bool),
    Text(String),
}

impl ModelSelection {
    pub fn option(&self, id: &str) -> Option<&OptionValue> {
        self.options.as_deref()?.iter().find(|option| option.id == id).map(|option| &option.value)
    }
}

/// Options are a list now, and were an object of id to value.
fn options<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Vec<ModelOption>>, D::Error> {
    let options = match Value::deserialize(from)? {
        Value::Array(items) => {
            items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect()
        }
        Value::Object(by_id) => by_id
            .into_iter()
            .filter_map(|(id, value)| {
                Some(ModelOption { id, value: serde_json::from_value(value).ok()? })
            })
            .collect(),
        _ => return Ok(None),
    };
    Ok(Some(options))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FavoriteModel {
    pub provider: String,
    pub model: String,
}

settings! {
    ModelPreferences {
        hidden_models: Vec<String> = Vec::new(),
        model_order: Vec<String> = Vec::new(),
    }
}

pub type ModelPreferencesByProvider = BTreeMap<String, ModelPreferences>;

/// Sidebar row fields by place in the row.
pub type SidebarRowLayout = BTreeMap<String, Vec<String>>;

choice! {
    MergeMethod {
        #[default]
        Merge = "merge",
        Squash = "squash",
        Rebase = "rebase",
        FastForward = "fast-forward",
    }
}

choice! {
    TelemetryTier {
        #[default]
        Off = "off",
        Minimal = "minimal",
        Full = "full",
    }
}

settings! {
    SpeechWord {
        term: String = String::new(),
        aliases: Vec<String> = Vec::new(),
    }
}

/// A shortcut as settings store it. `mod_key` is Command on a Mac and Ctrl elsewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyShortcut {
    /// A lowercase browser key name: `"k"`, `" "`, `"arrowup"`, `"escape"`.
    pub key: String,
    #[serde(default)]
    pub meta_key: bool,
    #[serde(default)]
    pub ctrl_key: bool,
    #[serde(default)]
    pub shift_key: bool,
    #[serde(default)]
    pub alt_key: bool,
    #[serde(default)]
    pub mod_key: bool,
}

impl KeyShortcut {
    /// `None` for a key this toolkit has no name for.
    pub fn chord(&self) -> Option<Chord> {
        let key = match self.key.as_str() {
            " " => "space",
            "+" => "plus",
            key => key,
        };
        let held = [
            (self.meta_key, ChordMod::Super),
            (self.ctrl_key, ChordMod::Ctrl),
            (self.shift_key, ChordMod::Shift),
            (self.alt_key, ChordMod::Alt),
            (self.mod_key, ChordMod::Primary),
        ];
        let held = held.into_iter().filter(|(held, _)| *held);
        Some(held.fold(Chord::parse(key).ok()?, |chord, (_, modifier)| chord.with(modifier)))
    }
}

settings! {
    /// A command a project can run, offered as a button and as `script.<id>.run`.
    ProjectScript {
        id: String = String::new(),
        name: String = String::new(),
        command: String = String::new(),
        icon: String = "play".into(),
        run_on_worktree_create: bool = false,
        #[serde(flatten)]
        rest: Map<String, Value> = Map::new(),
    }
}

choice! {
    PromptMode {
        #[default]
        Default = "default",
        Custom = "custom",
    }
}

settings! {
    SpeechPostProcessingPrompt {
        #[serde(deserialize_with = "or_default")]
        mode: PromptMode = PromptMode::Default,
        custom_instructions: String = String::new(),
    }
}
