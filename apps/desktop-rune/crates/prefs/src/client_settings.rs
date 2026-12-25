//! Every client setting in `packages/contracts/src/settings.ts`, with its default.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::decode::or_default;
use crate::types::*;

choice! { NotificationMode {
    #[default] Off = "off",
    Notifications = "notifications",
    Sound = "sound",
    NotificationsAndSound = "notifications-and-sound",
} }
choice! { DiffColorScheme { #[default] RedGreen = "red-green", BlueOrange = "blue-orange", } }
choice! { ChatWidth { #[default] Comfortable = "comfortable", Wide = "wide", Full = "full", } }
choice! { HtmlPreviewWidth { #[default] Chat = "chat", Wide = "wide", Full = "full", } }
choice! { EffortDisplay { #[default] Label = "label", Bars = "bars", } }
choice! { BrowserAppearance { #[default] System = "system", Light = "light", Dark = "dark", } }
choice! { BrowserLinkTarget { #[default] System = "system", App = "app", } }
choice! { BrowserSearchEngine {
    #[default] DuckDuckGo = "duckduckgo",
    Google = "google",
    Bing = "bing",
    Brave = "brave",
    Kagi = "kagi",
    Ecosia = "ecosia",
    Custom = "custom",
} }
choice! { BrowserProfileKind { #[default] Persistent = "persistent", Incognito = "incognito", } }
choice! { ConfirmQuit { Direct = "direct", #[default] Hold = "hold", DoubleClick = "double-click", } }
choice! { DiffLayout { #[default] Stacked = "stacked", Split = "split", } }
choice! { EnvironmentIdentification {
    #[default] Artwork = "artwork",
    NightlyArtwork = "nightly-artwork",
    DevArtwork = "dev-artwork",
    Pill = "pill",
    None = "none",
} }
choice! { SendShortcut {
    #[default] Enter = "enter",
    /// Enter sends a one-line prompt; with several lines it takes Command or Ctrl.
    ModEnterMultiline = "mod-enter-multiline",
    ModEnter = "mod-enter",
} }
choice! { FollowUpBehavior { #[default] Steer = "steer", Queue = "queue", } }
choice! { SideThreadTarget { #[default] Panel = "panel", Main = "main", } }
choice! { FileLinkTarget { #[default] Dialog = "dialog", Panel = "panel", } }
choice! { ToolCallVisibility {
    #[default] ShowAll = "showAll",
    HideSuccessful = "hideSuccessful",
    HideAll = "hideAll",
    Zen = "zen",
} }
choice! { ScreenReaderAnnouncements {
    #[default] Status = "status",
    Messages = "messages",
    Everything = "everything",
} }
choice! { ProjectGrouping {
    #[default] Repository = "repository",
    RepositoryPath = "repository_path",
    Separate = "separate",
} }
choice! { ProjectSort {
    #[default] UpdatedAt = "updated_at",
    CreatedAt = "created_at",
    Manual = "manual",
} }
choice! { ThreadSort { #[default] UpdatedAt = "updated_at", CreatedAt = "created_at", } }
choice! { TimestampFormat {
    #[default] Locale = "locale",
    TwelveHour = "12-hour",
    TwentyFourHour = "24-hour",
} }
choice! { VoiceShortcutMode { #[default] Auto = "auto", Hold = "hold", Toggle = "toggle", } }
choice! { SnapShotSound { #[default] SoftPop = "soft-pop", CameraShutter = "camera-shutter", } }
choice! { ReadAloudProvider {
    #[default] Off = "off",
    System = "system",
    Local = "local",
    Xai = "xai",
    OpenRouter = "openrouter",
    ElevenLabs = "elevenlabs",
} }
choice! { ShortcutModifier {
    #[default] Shift = "shift",
    Meta = "meta",
    Control = "control",
    Alt = "alt",
} }

/// The page size a new browser tab starts with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "_tag", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum BrowserViewport {
    #[default]
    Fill,
    Freeform {
        width: f64,
        height: f64,
    },
    Preset {
        width: f64,
        height: f64,
        preset_id: String,
    },
}

/// The zoom steps `browser_default_zoom_factor` may take.
pub const BROWSER_ZOOM_STEPS: [f64; 17] =
    [0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

settings! {
    BrowserProfile {
        id: String = String::new(),
        name: String = String::new(),
        kind: BrowserProfileKind = BrowserProfileKind::Persistent,
    }
}

/// Microphones in the order to try them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum VoiceMicrophone {
    Default,
    Device { device_id: String, label: String },
}

settings! {
    ReadAloud {
        #[serde(deserialize_with = "or_default")]
        provider: ReadAloudProvider = ReadAloudProvider::Off,
        environment_id: Option<String> = None,
        model: String = String::new(),
        voice: String = String::new(),
        /// 0.7 to 1.5.
        speed: f64 = 1.0,
        language: String = "auto".into(),
        skip_code_blocks: bool = true,
        background_playback: bool = true,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SnapShotShortcut {
    Modifiers(ModifierShortcut),
    Keys(KeyShortcut),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ModifierShortcut {
    BothShiftKeys,
    /// The left and right key of one modifier together.
    ModifierPair {
        modifier: ShortcutModifier,
    },
}

/// Was a yes or no once.
fn confirm_quit<'de, D: Deserializer<'de>>(from: D) -> Result<ConfirmQuit, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::Bool(false) => ConfirmQuit::Direct,
        value => serde_json::from_value(value).unwrap_or_default(),
    })
}

settings! {
    /// This device's settings. Read with [`settings`](super::settings), change with
    /// [`update`](super::update), which also holds numbers to their range.
    ClientSettings {
        notification_mode: NotificationMode = NotificationMode::Off,
        host_request_notifications_enabled: bool = true,
        in_app_notifications_enabled: bool = false,
        notifications_only_when_needed: bool = false,
        diff_color_scheme: DiffColorScheme = DiffColorScheme::RedGreen,
        chat_width: ChatWidth = ChatWidth::Comfortable,
        html_preview_width: HtmlPreviewWidth = HtmlPreviewWidth::Chat,
        usage_limits_show_used: bool = false,
        effort_display: EffortDisplay = EffortDisplay::Label,
        load_balancing_enabled: bool = false,
        /// Environment id to 0..=100.
        load_balancing_weights: BTreeMap<String, u32> = BTreeMap::new(),
        /// 50 to 200 percent.
        appearance_contrast: u32 = 100,
        /// 0 to 400.
        panel_animation_duration_ms: u32 = 0,
        browser_default_viewport: BrowserViewport = BrowserViewport::Fill,
        /// One of [`BROWSER_ZOOM_STEPS`].
        browser_default_zoom_factor: f64 = 1.0,
        browser_default_appearance: BrowserAppearance = BrowserAppearance::System,
        /// 30 or 60.
        browser_recording_frame_rate: u32 = 30,
        browser_recording_show_key_presses: bool = false,
        browser_recording_show_mouse_presses: bool = false,
        browser_link_target: BrowserLinkTarget = BrowserLinkTarget::System,
        browser_search_engine: BrowserSearchEngine = BrowserSearchEngine::DuckDuckGo,
        browser_custom_search_url: String = String::new(),
        browser_auto_show_floating_preview: bool = true,
        browser_profiles: Vec<BrowserProfile> = Vec::new(),
        browser_default_profile_id: String = "default".into(),
        #[serde(deserialize_with = "confirm_quit")]
        confirm_quit: ConfirmQuit = ConfirmQuit::Hold,
        confirm_thread_archive: bool = false,
        confirm_terminal_close: bool = true,
        confirm_thread_delete: bool = true,
        confirm_thread_unpin: bool = false,
        diff_files_collapsed: bool = true,
        diff_ignore_whitespace: bool = true,
        diff_layout: DiffLayout = DiffLayout::Stacked,
        environment_identification_mode: EnvironmentIdentification = EnvironmentIdentification::Artwork,
        /// 40 to 100 percent.
        glass_opacity: u32 = 80,
        /// 12 to 20.
        font_size_interface: u32 = 16,
        /// 12 to 20.
        font_size_prompt: u32 = 14,
        /// 10 to 18.
        font_size_code: u32 = 13,
        /// 8 to 20.
        font_size_terminal: u32 = 12,
        /// Font families are empty for the app's own font.
        font_family_code: String = String::new(),
        font_family_composer: String = String::new(),
        font_family_sans: String = String::new(),
        font_family_terminal: String = String::new(),
        font_smoothing: bool = true,
        /// ISO time.
        onboarding_completed_at: Option<String> = None,
        github_star_prompt_dismissed: bool = false,
        labs_warning_accepted: bool = false,
        persist_composer_context_strip: bool = false,
        shared_panel_width: bool = false,
        /// Used only while the server has none: see `server::favorite_models`.
        favorites: Vec<FavoriteModel> = Vec::new(),
        /// Used only while the server has none: see `server::model_preferences`.
        provider_model_preferences: ModelPreferencesByProvider = BTreeMap::new(),
        /// Repository to merge method.
        pull_request_merge_method_overrides: BTreeMap<String, MergeMethod> = BTreeMap::new(),
        pull_request_links_open_in_app: bool = true,
        composer_rich_text_enabled: bool = true,
        send_shortcut: SendShortcut = SendShortcut::Enter,
        follow_up_behavior: FollowUpBehavior = FollowUpBehavior::Steer,
        side_thread_open_target: SideThreadTarget = SideThreadTarget::Panel,
        file_link_open_target: FileLinkTarget = FileLinkTarget::Dialog,
        proactive_panels_enabled: bool = false,
        show_skills_in_slash_menu: bool = true,
        boring_sidebar_enabled: bool = false,
        boring_sidebar_multiline_rows: bool = false,
        desktop_pets_enabled: bool = true,
        desktop_pet_key: Option<String> = None,
        /// 0.25 to 4.
        desktop_pet_scale: f64 = 1.0,
        pets_speak_replies: bool = false,
        pets_speak_brief: bool = true,
        thread_popout_windows_enabled: bool = false,
        tool_call_visibility: ToolCallVisibility = ToolCallVisibility::ShowAll,
        open_threads_at_last_user_message: bool = false,
        screen_reader_announcements: ScreenReaderAnnouncements = ScreenReaderAnnouncements::Status,
        screen_reader_window_title: bool = false,
        thread_details_usage_enabled: bool = false,
        /// Item id to shown or hidden, for the items changed from their default.
        thread_details_items: BTreeMap<String, bool> = BTreeMap::new(),
        thread_details_order: Vec<String> = Vec::new(),
        sidebar_row_layout: SidebarRowLayout = BTreeMap::new(),
        sidebar_row_layout_set_at: String = String::new(),
        sidebar_working_shelf_enabled: bool = true,
        sidebar_thread_group_tint: bool = false,
        sidebar_project_grouping_mode: ProjectGrouping = ProjectGrouping::Repository,
        sidebar_project_grouping_overrides: BTreeMap<String, ProjectGrouping> = BTreeMap::new(),
        sidebar_project_sort_order: ProjectSort = ProjectSort::UpdatedAt,
        sidebar_thread_sort_order: ThreadSort = ThreadSort::UpdatedAt,
        timestamp_format: TimestampFormat = TimestampFormat::Locale,
        /// The older single choice; `voice_microphones` wins when it has entries.
        voice_microphone: String = String::new(),
        voice_microphones: Vec<VoiceMicrophone> = Vec::new(),
        voice_shortcut_mode: VoiceShortcutMode = VoiceShortcutMode::Auto,
        read_aloud: ReadAloud = ReadAloud::default(),
        speech_language: String = "auto".into(),
        speech_translate_to_english: bool = false,
        speech_custom_words: Vec<SpeechWord> = Vec::new(),
        speech_silence_filtering: bool = true,
        speech_streaming: bool = true,
        speech_remove_filler_words: bool = true,
        speech_post_processing_prompt: SpeechPostProcessingPrompt = SpeechPostProcessingPrompt::default(),
        speech_correction_word: String = String::new(),
        /// `"system"` or a code in [`LANGUAGES`](crate::LANGUAGES).
        language: String = "en".into(),
        snap_shot_enabled: bool = false,
        snap_shot_include_accessibility: bool = true,
        snap_shot_shortcut: SnapShotShortcut = SnapShotShortcut::Modifiers(ModifierShortcut::BothShiftKeys),
        snap_shot_play_sound: bool = true,
        snap_shot_sound: SnapShotSound = SnapShotSound::SoftPop,
        snap_shot_flash: bool = true,
        snap_shot_animations: bool = true,
        drift_enabled: bool = false,
        drift_shortcut: KeyShortcut = KeyShortcut { key: " ".into(), ctrl_key: true, ..KeyShortcut::default() },
        drift_model_selection: Option<ModelSelection> = None,
        word_wrap: bool = true,
        broadcast_mode: bool = false,
        math_rendering_enabled: bool = false,
        telemetry_tier: TelemetryTier = TelemetryTier::Off,
        #[serde(skip_serializing_if = "Option::is_none")]
        telemetry_tier_updated_at: Option<String> = None,
    }
}

impl ClientSettings {
    pub(crate) fn clamp(&mut self) {
        let ranges = [
            (&mut self.appearance_contrast, 50, 200),
            (&mut self.panel_animation_duration_ms, 0, 400),
            (&mut self.glass_opacity, 40, 100),
            (&mut self.font_size_interface, 12, 20),
            (&mut self.font_size_prompt, 12, 20),
            (&mut self.font_size_code, 10, 18),
            (&mut self.font_size_terminal, 8, 20),
        ];
        for (value, min, max) in ranges {
            *value = (*value).clamp(min, max);
        }
        for weight in self.load_balancing_weights.values_mut() {
            *weight = (*weight).min(100);
        }
        self.desktop_pet_scale = self.desktop_pet_scale.clamp(0.25, 4.0);
        self.read_aloud.speed = self.read_aloud.speed.clamp(0.7, 1.5);
        let wanted = self.browser_default_zoom_factor;
        let nearer = |a: &f64, b: &f64| (a - wanted).abs().total_cmp(&(b - wanted).abs());
        self.browser_default_zoom_factor =
            BROWSER_ZOOM_STEPS.into_iter().min_by(nearer).unwrap_or(1.0);
    }
}
