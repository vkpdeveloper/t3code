//! `ServerProvider` from `packages/contracts/src/server.ts`: an agent the server can run.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::settings::RuntimeMode;

choice! { ProviderStatus {
    Ready = "ready",
    Warning = "warning",
    #[default] Error = "error",
    Disabled = "disabled",
} }
choice! { AuthStatus {
    Authenticated = "authenticated",
    Unauthenticated = "unauthenticated",
    #[default] Unknown = "unknown",
} }

settings! {
    /// One provider account on a server. `rest` holds fields only one feature reads, such as
    /// `usageLimits`, `versionAdvisory`, `updateState` and `workspaceSnapshots`.
    ServerProvider {
        instance_id: String = String::new(),
        driver: String = String::new(),
        display_name: Option<String> = None,
        accent_color: Option<String> = None,
        icon_url: Option<String> = None,
        badge_label: Option<String> = None,
        enabled: bool = false,
        installed: bool = false,
        version: Option<String> = None,
        status: ProviderStatus = ProviderStatus::Error,
        auth: ProviderAuth = ProviderAuth::default(),
        checked_at: String = String::new(),
        message: Option<String> = None,
        availability: Option<String> = None,
        unavailable_reason: Option<String> = None,
        show_interaction_mode_toggle: Option<bool> = None,
        supported_runtime_modes: Option<Vec<RuntimeMode>> = None,
        models: Vec<ProviderModel> = Vec::new(),
        slash_commands: Vec<SlashCommand> = Vec::new(),
        skills: Vec<Skill> = Vec::new(),
        #[serde(flatten)]
        rest: Map<String, Value> = Map::new(),
    }
}

settings! {
    ProviderAuth {
        status: AuthStatus = AuthStatus::Unknown,
        #[serde(rename = "type")]
        kind: Option<String> = None,
        label: Option<String> = None,
        email: Option<String> = None,
        #[serde(flatten)]
        rest: Map<String, Value> = Map::new(),
    }
}

settings! {
    ProviderModel {
        slug: String = String::new(),
        name: String = String::new(),
        short_name: Option<String> = None,
        sub_provider: Option<String> = None,
        aliases: Vec<String> = Vec::new(),
        is_custom: bool = false,
        is_default: bool = false,
        is_legacy: bool = false,
        capabilities: Option<ModelCapabilities> = None,
        #[serde(flatten)]
        rest: Map<String, Value> = Map::new(),
    }
}

settings! {
    ModelCapabilities {
        option_descriptors: Vec<ModelOptionDescriptor> = Vec::new(),
        #[serde(flatten)]
        rest: Map<String, Value> = Map::new(),
    }
}

/// An option a model offers, such as its effort.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum ModelOptionDescriptor {
    Select {
        id: String,
        label: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        options: Vec<SelectChoice>,
        #[serde(default)]
        current_value: Option<String>,
        /// Values set by typing a word in the prompt instead of an option.
        #[serde(default)]
        prompt_injected_values: Vec<String>,
        #[serde(default)]
        role: Option<String>,
    },
    Boolean {
        id: String,
        label: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        current_value: Option<bool>,
        #[serde(default)]
        role: Option<String>,
    },
}

settings! {
    SelectChoice {
        id: String = String::new(),
        label: String = String::new(),
        description: Option<String> = None,
        is_default: bool = false,
    }
}

settings! {
    SlashCommand {
        name: String = String::new(),
        description: Option<String> = None,
        input: Option<SlashCommandInput> = None,
    }
}

settings! { SlashCommandInput { hint: String = String::new(), } }

settings! {
    Skill {
        name: String = String::new(),
        description: Option<String> = None,
        path: String = String::new(),
        scope: Option<String> = None,
        enabled: bool = true,
        display_name: Option<String> = None,
        short_description: Option<String> = None,
        user_invocation_only: Option<bool> = None,
        user_invocable: Option<bool> = None,
    }
}
