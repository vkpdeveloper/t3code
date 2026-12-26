//! What the server says about bots. Follows `bot.ts`, `botPets.ts`, `botSession.ts` and
//! `scheduledTask.ts` in `packages/contracts/src`.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use t3_store::{Id, ModelSelection, Timestamp};

/// Structs that take what is missing as its default and ignore what is new.
macro_rules! records {
    ($($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident: $type:ty,)* })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($(#[$field_meta])* pub $field: $type,)* }
    )*};
}

records! {
    Bot {
        id: Id,
        name: String,
        pet: Id,
        instructions: String,
        anti_jobs: String,
        thread_id: Id,
        project_id: Id,
        folder: String,
        model_selection: ModelSelection,
        routine_model_selection: Option<ModelSelection>,
        daily_run_cap: Option<u32>,
        paused: bool,
        muted: bool,
        remember_whole_conversation: bool,
        /// `off` or `machine`.
        watch_all: Id,
        voice: Option<Voice>,
        morning_brief: Option<MorningBrief>,
        quiet_hours: Option<QuietHours>,
        reasoning_limit: Id,
        created_at: Timestamp,
        updated_at: Timestamp,
        recent_runs: Vec<BotRun>,
        sessions: Vec<BotSession>,
        /// The thread its chat was in before it was last cleared.
        former_thread_id: Option<Id>,
        pending_oks: u32,
        runs_today: Option<u32>,
        reply_choices: Option<ReplyChoices>,
        last_reply: Option<LastReply>,
        /// News that no run in `recent_runs` carries.
        notice: Option<BotNotice>,
        /// The approval or question its own chat waits on.
        asking: Option<BotNotice>,
    }
    BotNotice { at: Timestamp, run_id: Option<Id>, notice: RunNotice, }
    /// What a run is to tell the user, by `tag`.
    RunNotice {
        /// `needs_you`, `goal_met`, `follow_up_limit`, `daily_limit` or `waited`.
        #[serde(rename = "_tag")]
        tag: Id,
        thread_id: Id,
        title: String,
        /// `approval`, `question` or `card`.
        request: Id,
        /// The command, the question or the card's detail.
        detail: Option<String>,
        card_id: Option<Id>,
        request_id: Option<Id>,
        /// Answers to pick from, when they are few and short.
        choices: Vec<String>,
        question_id: Option<Id>,
        /// The question also takes the user's own words.
        free_text: bool,
        /// The linked machine the session is on. None for the bot's own.
        environment_id: Option<Id>,
    }
    Voice {
        #[serde(skip_serializing_if = "Option::is_none")]
        preset: Option<Id>,
        #[serde(skip_serializing_if = "Option::is_none")]
        custom: Option<String>,
    }
    MorningBrief { time: String, time_zone: String, }
    QuietHours { from: String, to: String, time_zone: String, }
    ReplyChoices { run_id: Id, choices: Vec<String>, }
    LastReply { text: String, at: Timestamp, }
    BotRun {
        run_id: Id,
        trigger: Option<Id>,
        outcome: Id,
        at: Timestamp,
        notice: Option<RunNotice>,
        failure: Option<RunFailure>,
    }
    RunFailure {
        /// `usage_limit`, `sign_in`, `stopped`, `missed` or `provider`.
        reason: Id,
        message: String,
        resets_at: Option<Timestamp>,
        /// The routine or session it was for.
        about: Option<String>,
        retryable: bool,
        by_user: Option<bool>,
    }
    BotSession {
        thread_id: Id,
        project_id: Id,
        title: String,
        started_at: Timestamp,
        watching: bool,
        /// Absent means yes.
        started_by_bot: Option<bool>,
        goal: Option<String>,
        follow_ups_today: u32,
        /// Set when it runs on another machine.
        environment_id: Option<Id>,
        machine: Option<String>,
        activity: Option<Id>,
    }
    /// Something the bot will only do once the user says so.
    OkCard {
        id: Id,
        title: String,
        detail: Option<String>,
        link: Option<String>,
        routine: Option<CardRoutine>,
        status: Id,
        created_at: Timestamp,
        answered_at: Option<Timestamp>,
    }
    CardRoutine { prompt: String, time_of_day: String, weekdays: Option<Vec<u8>>, }
    Reaction { message_id: Id, emoji: String, by: Id, }
    /// Runs whose messages the chat leaves out, whole or only their prompt.
    HiddenRuns { whole: Vec<Id>, prompts: Vec<Id>, }
    MemoryNote { id: Id, text: String, }
    FileEntry {
        path: String,
        absolute_path: String,
        kind: Id,
        size_bytes: u64,
        modified_at: Option<Timestamp>,
    }
    Files { root: String, entries: Vec<FileEntry>, truncated: bool, }
    Skill { name: String, description: String, path: String, uses: u32, }
    ActivityEntry {
        id: Id,
        trigger: Id,
        outcome: Id,
        started_at: Timestamp,
        finished_at: Option<Timestamp>,
        reason: Option<String>,
        run_id: Option<Id>,
        from_bot_id: Option<Id>,
        /// The bot on a linked machine that asked.
        from_remote_bot: Option<RemoteBot>,
        skip_count: Option<u32>,
    }
    RemoteBot { name: String, machine: String, }
    Secret { name: String, updated_at: Timestamp, }
    CustomPet {
        id: Id,
        label: String,
        species: Id,
        /// Another name each time it is drawn again.
        sheet: Id,
        states: Vec<Id>,
        /// Built-in motions Codex has not drawn for it yet.
        missing: Vec<Id>,
    }
    /// Motions a built-in pet learned.
    PetOverlay { pet_id: Id, sheet: Id, states: Vec<Id>, }
    PetLibrary { custom: Vec<CustomPet>, overlays: Vec<PetOverlay>, }
    PetJob {
        id: Id,
        kind: Id,
        pet_id: Id,
        label: String,
        status: Id,
        state_id: Option<Id>,
        /// The motions a new pet's job draws. Absent means all of them.
        states: Option<Vec<Id>>,
        progress: Progress,
        failure: Option<Id>,
        /// Why the drawing failed, and in the provider's own words.
        draw_failure: Option<Id>,
        failure_detail: Option<String>,
        started_at: Option<Timestamp>,
        current_image: Option<CurrentImage>,
        updated_at: Timestamp,
    }
    CurrentImage { started_at: Timestamp, attempt: u32, }
    Progress { done: u32, total: u32, }
    /// A routine. What it can do beyond what is edited here is kept and sent back as it came.
    Task {
        id: Id,
        title: String,
        prompt: String,
        enabled: bool,
        schedule: Value,
        thread_id: Option<Id>,
        project_id: Id,
        created_at: Timestamp,
        next_run_at: Option<Timestamp>,
        last_run_at: Option<Timestamp>,
        last_run_status: Id,
        last_run_error: Option<String>,
        last_run_queued: Option<bool>,
        last_run_in_progress: Option<bool>,
        blocked_by_policy: Option<Value>,
        #[serde(flatten)]
        rest: Map<String, Value>,
    }
}

impl Bot {
    pub fn watches_machine(&self) -> bool {
        &*self.watch_all == "machine"
    }
}

impl BotSession {
    pub fn is_started_by_bot(&self) -> bool {
        self.started_by_bot != Some(false)
    }
}

/// One record, or none when this build cannot read it.
pub fn read<T: DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

/// The readable records of the list under `key`.
pub fn read_list<T: DeserializeOwned>(value: &mut Value, key: &str) -> Vec<T> {
    match value.get_mut(key).map(Value::take) {
        Some(Value::Array(rows)) => rows.into_iter().filter_map(read).collect(),
        _ => Vec::new(),
    }
}
