//! `ServerSettings` from `packages/contracts/src/settings.ts`. Secrets, and lists only one settings
//! page edits, stay as JSON. Left out because the server only keeps them for older clients:
//! `projectAgentBrowserAccessOverrides`, `projectAutoPullOverrides`, `projectScriptOverrides`,
//! `automaticGitFetchInterval`, `providerHealthRefreshInterval`, `backgroundActivityProfile`,
//! `compactIdleThreads` and `providerDisplayNamesMigrated`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::decode::or_default;
use crate::types::*;

choice! { ResponseStreaming { Turn = "turn", #[default] Paragraph = "paragraph", } }
choice! { AgentFeedbackMode { Off = "off", #[default] OnRequest = "on-request", Auto = "auto", } }
choice! { KeepWorktreeWhen {
    AnyLocalFiles = "any-local-files",
    #[default] UncommittedChanges = "uncommitted-changes",
    TrackedChanges = "tracked-changes",
} }
choice! { SpeechModelUnload {
    Never = "never",
    Immediately = "immediately",
    Min2 = "min_2",
    Min5 = "min_5",
    Min10 = "min_10",
    #[default] Min15 = "min_15",
    Hour1 = "hour_1",
} }
choice! { RuntimeMode {
    ApprovalRequired = "approval-required",
    AutoAcceptEdits = "auto-accept-edits",
    Auto = "auto",
    #[default] FullAccess = "full-access",
} }
choice! { ThreadEnvMode { #[default] Local = "local", Worktree = "worktree", } }
choice! { IdleCompaction {
    #[default] OnReturn = "onReturn",
    BeforeCacheExpires = "beforeCacheExpires",
    Off = "off",
} }
choice! { SnoozeDay {
    #[default] Today = "today",
    Tomorrow = "tomorrow",
    Monday = "monday",
    Tuesday = "tuesday",
    Wednesday = "wednesday",
    Thursday = "thursday",
    Friday = "friday",
    Saturday = "saturday",
    Sunday = "sunday",
} }
choice! { ActivityProfile {
    #[default] Balanced = "balanced",
    Performance = "performance",
    BatterySaver = "battery-saver",
    Custom = "custom",
} }
choice! { Appearance {
    /// No default set on this server.
    #[default] Unset = "",
    Light = "light",
    Dark = "dark",
    System = "system",
} }
choice! { EnvironmentIcon {
    #[default] Server = "server",
    Cloud = "cloud",
    Linux = "linux",
    Desktop = "desktop",
    Laptop = "laptop",
    MacMini = "mac-mini",
    MacStudio = "mac-studio",
} }
choice! { WorktreeSubmodules { #[default] Recursive = "recursive", TopLevel = "top-level", None = "none", } }
choice! { BranchNaming { #[default] Static = "static", Semantic = "semantic", Custom = "custom", } }
choice! { WritingStyleMode {
    #[default] RepoConventions = "repo_conventions",
    ConventionalCommits = "conventional_commits",
    Custom = "custom",
} }

settings! {
    /// When unused worktrees are removed. Days are `None` for never.
    WorktreeRules {
        worktree_keep_when: KeepWorktreeWhen = KeepWorktreeWhen::UncommittedChanges,
        worktree_after_days: Option<f64> = None,
        worktree_settled_after_days: Option<f64> = None,
        worktree_on_merge: bool = false,
        worktree_on_delete: bool = false,
        worktree_unchanged: bool = false,
    }
}

settings! {
    StorageCleanup {
        #[serde(flatten)]
        worktrees: WorktreeRules = WorktreeRules::default(),
        browser_artifacts_after_days: Option<f64> = None,
        logs_after_days: Option<f64> = None,
    }
}

/// A project's own rules; the environment's are in [`StorageCleanup`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum WorktreeCleanup {
    Off,
    Custom { rules: WorktreeRules },
}

settings! { AgentFeedback { mode: AgentFeedbackMode = AgentFeedbackMode::OnRequest, } }

settings! {
    /// Keys as the server shows them: empty, a masked marker, or a reference object.
    CloudSpeechCredentials {
        openai: Value = "".into(),
        xai: Value = "".into(),
        openrouter: Value = "".into(),
        elevenlabs: Value = "".into(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SnoozePreset {
    After {
        minutes: u32,
    },
    /// `time` is `"HH:MM"`.
    At {
        day: SnoozeDay,
        time: String,
    },
}

settings! {
    /// Work the server does by itself. `overrides` counts for the custom profile.
    BackgroundActivity {
        schema_version: u32 = 1,
        profile: ActivityProfile = ActivityProfile::Balanced,
        #[serde(skip_serializing_if = "Option::is_none")]
        base_profile: Option<ActivityProfile> = None,
        overrides: ActivityOverrides = ActivityOverrides::default(),
    }
}

/// Intervals are in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActivityOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic_git_fetch_interval: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_health_refresh_interval: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_power_monitor_active_interval: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_power_monitor_idle_interval: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_when_host_locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_when_host_low_power: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_when_client_low_power: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_when_on_battery: Option<bool>,
}

settings! {
    WritingStyle {
        mode: WritingStyleMode = WritingStyleMode::RepoConventions,
        custom_instructions: String = String::new(),
        follow_change_request_templates: bool = true,
    }
}

settings! {
    Observability {
        otlp_traces_url: String = String::new(),
        otlp_metrics_url: String = String::new(),
        otlp_logs_url: String = String::new(),
    }
}

/// One configured provider account. `rest` holds its environment, config and usage access.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInstance {
    pub driver: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Value>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Dollars per million tokens. `rest` holds the cache prices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsagePrice {
    pub input_cost_per_million_tokens: f64,
    pub output_cost_per_million_tokens: f64,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

settings! {
    /// One server's settings. Read with [`settings`](super::settings), change with
    /// [`update`](super::update).
    ServerSettings {
        /// `None` until set on the server: use [`favorite_models`](super::favorite_models).
        favorites: Option<Vec<FavoriteModel>> = None,
        /// `None` until set on the server: use [`model_preferences`](super::model_preferences).
        provider_model_preferences: Option<ModelPreferencesByProvider> = None,
        /// Only a project has one; `None` follows the environment.
        worktree_cleanup: Option<WorktreeCleanup> = None,
        storage_cleanup: StorageCleanup = StorageCleanup::default(),
        worktrees_directory: String = String::new(),
        previous_worktrees_directories: Vec<String> = Vec::new(),
        fast_worktree_checkout: bool = false,
        delete_old_tool_calls: bool = false,
        response_streaming_mode: ResponseStreaming = ResponseStreaming::Paragraph,
        agent_feedback: AgentFeedback = AgentFeedback::default(),
        /// Read only here; `server.setTelemetryTier` changes it.
        #[serde(deserialize_with = "or_default")]
        telemetry_tier: TelemetryTier = TelemetryTier::Off,
        #[serde(skip_serializing_if = "Option::is_none")]
        telemetry_tier_updated_at: Option<String> = None,
        enable_provider_update_checks: bool = true,
        auto_update_providers: bool = false,
        continue_threads_after_server_update: bool = true,
        keep_awake_while_agents_work: bool = true,
        require_connect_device_approval: bool = false,
        enable_agent_browser_access: bool = true,
        enable_browser_use: bool = false,
        browser_use_browser: Option<Value> = None,
        enable_agent_computer_use: bool = false,
        enable_preview_tunnel: bool = true,
        cloud_speech_credentials: CloudSpeechCredentials = CloudSpeechCredentials::default(),
        speech_model_id: String = "handy-computer/parakeet-unified-en-0.6b-gguf".into(),
        /// `"auto"`, `"cpu"` or `"gpu:<id>"`.
        speech_acceleration: String = "auto".into(),
        speech_model_unload_timeout: SpeechModelUnload = SpeechModelUnload::Min15,
        speech_project_custom_words: Vec<SpeechWord> = Vec::new(),
        speech_post_processing_model_selection: Option<ModelSelection> = None,
        default_auto_pull: bool = false,
        default_project_scripts: Vec<ProjectScript> = Vec::new(),
        default_model_selection: Option<ModelSelection> = None,
        fallback_model_selection: Option<ModelSelection> = None,
        default_runtime_mode: RuntimeMode = RuntimeMode::FullAccess,
        #[serde(skip_serializing_if = "Option::is_none")]
        default_thread_env_mode: Option<ThreadEnvMode> = None,
        /// Project id to the settings it overrides. Read them with
        /// [`project_settings`](super::project_settings).
        project_settings_overrides: BTreeMap<String, Map<String, Value>> = BTreeMap::new(),
        project_settings_folded: bool = false,
        enable_agent_device_access: bool = false,
        enable_device_support: bool = false,
        device_onboarding_completed: bool = false,
        github_star_prompt_dismissed: bool = false,
        device_hosts: Vec<Value> = Vec::new(),
        machine_hosts: Vec<Value> = Vec::new(),
        eas_device_hosts: Vec<Value> = Vec::new(),
        simlock_device_hosts: Vec<Value> = Vec::new(),
        /// 1 to 90, or `None` for never.
        sidebar_auto_settle_after_days: Option<f64> = Some(7.0),
        sidebar_auto_settle_keep_pull_requests: bool = false,
        sidebar_auto_settle_on_merge: bool = true,
        idle_compaction: IdleCompaction = IdleCompaction::OnReturn,
        snooze_limited_threads: bool = false,
        auto_resume_limited_threads: bool = false,
        snooze_presets: Vec<SnoozePreset> = default_snooze_presets(),
        hidden_thread_tags: Vec<String> = Vec::new(),
        hide_tagged_threads: bool = false,
        guest_sharing_enabled: bool = false,
        thread_groups_enabled: bool = false,
        bots_enabled: bool = false,
        workflows_enabled: bool = false,
        workflow_skipped_runs_kept: u32 = 500,
        prompt_suggestions_enabled: bool = true,
        background_compaction_enabled: bool = false,
        background_activity: BackgroundActivity = BackgroundActivity::default(),
        default_theme: String = String::new(),
        default_theme_set_at: String = String::new(),
        default_appearance: Appearance = Appearance::Unset,
        default_appearance_set_at: String = String::new(),
        default_sidebar_row_layout: SidebarRowLayout = BTreeMap::new(),
        default_sidebar_row_layout_set_at: String = String::new(),
        environment_icon: Option<EnvironmentIcon> = None,
        environment_name: String = String::new(),
        new_worktrees_start_from_origin: bool = true,
        worktree_submodules: Option<WorktreeSubmodules> = None,
        add_project_base_directory: String = String::new(),
        ghq_clone_layout: bool = false,
        text_generation_model_selection: ModelSelection = default_text_model(),
        thread_title_instructions: String = String::new(),
        branch_naming_mode: BranchNaming = BranchNaming::Static,
        branch_name_prefix: String = "t3".into(),
        branch_name_instructions: String = String::new(),
        remove_agent_credits_on_merge: bool = false,
        source_control_writing_style: WritingStyle = WritingStyle::default(),
        source_control_writer_model_selection: Option<ModelSelection> = None,
        review_guides_enabled: bool = false,
        review_guide_model_selection: Option<ModelSelection> = None,
        review_guide_instructions: String = String::new(),
        pull_request_merge_method: Option<MergeMethod> = None,
        /// Change one account with [`set_provider_instance`](super::set_provider_instance).
        provider_instances: BTreeMap<String, ProviderInstance> = BTreeMap::new(),
        observability: Observability = Observability::default(),
        source_control_hosts: Map<String, Value> = Map::new(),
        offered_source_control_providers: Map<String, Value> = Map::new(),
        /// Entries carry masked secrets, so they stay JSON: `kind`, `label`, `url`, `managementKey`.
        usage_limit_sources: Map<String, Value> = Map::new(),
        /// `kind`, `label`, `baseUrl`, `apiKey`, `enabled`.
        text_generators: Map<String, Value> = Map::new(),
        /// `kind`, `label`, `config`.
        secret_providers: Map<String, Value> = Map::new(),
        /// Days, or `"unlimited"`.
        usage_history_retention_days: Value = 92.into(),
        usage_price_overrides: BTreeMap<String, UsagePrice> = BTreeMap::new(),
        usage_model_aliases: BTreeMap<String, String> = BTreeMap::new(),
        #[serde(skip_serializing_if = "Option::is_none")]
        usage_model_filter: Option<Value> = None,
        mcp_servers: Map<String, Value> = Map::new(),
        eager_mcp_servers: Vec<String> = Vec::new(),
        dismissed_mcp_sign_ins: Vec<Value> = Vec::new(),
        disabled_agent_mcp_servers: Vec<String> = Vec::new(),
        codex_mcp_tool_approvals: Vec<Value> = Vec::new(),
        disabled_skills: Vec<Value> = Vec::new(),
    }
}

fn default_snooze_presets() -> Vec<SnoozePreset> {
    let at = |day, time: &str| SnoozePreset::At { day, time: time.into() };
    vec![
        SnoozePreset::After { minutes: 60 },
        SnoozePreset::After { minutes: 180 },
        at(SnoozeDay::Today, "18:00"),
        at(SnoozeDay::Tomorrow, "09:00"),
        at(SnoozeDay::Monday, "09:00"),
    ]
}

fn default_text_model() -> ModelSelection {
    let effort =
        ModelOption { id: "reasoningEffort".into(), value: OptionValue::Text("low".into()) };
    ModelSelection {
        instance_id: "codex".into(),
        model: "gpt-6-luna".into(),
        options: Some(vec![effort]),
    }
}

/// The settings a project may override, by wire name.
pub const PROJECT_SETTINGS: [&str; 27] = [
    "worktreeCleanup",
    "defaultModelSelection",
    "defaultRuntimeMode",
    "defaultThreadEnvMode",
    "newWorktreesStartFromOrigin",
    "worktreeSubmodules",
    "defaultAutoPull",
    "defaultProjectScripts",
    "enableAgentBrowserAccess",
    "enableAgentDeviceAccess",
    "textGenerationModelSelection",
    "threadTitleInstructions",
    "sourceControlWriterModelSelection",
    "reviewGuideModelSelection",
    "reviewGuideInstructions",
    "sourceControlWritingStyle",
    "removeAgentCreditsOnMerge",
    "branchNamingMode",
    "branchNamePrefix",
    "branchNameInstructions",
    "pullRequestMergeMethod",
    "sidebarAutoSettleOnMerge",
    "sidebarAutoSettleAfterDays",
    "sidebarAutoSettleKeepPullRequests",
    "continueThreadsAfterServerUpdate",
    "responseStreamingMode",
    "speechProjectCustomWords",
];
