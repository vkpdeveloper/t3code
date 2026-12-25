//! What the server says about its processes, their history and its traces.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// The wire writes a value that may be missing as `{"_tag": "Some", "value": ..}`.
fn maybe<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    #[derive(Deserialize)]
    struct Tagged<T> {
        value: Option<T>,
    }
    Ok(Option::<Tagged<T>>::deserialize(from)?.and_then(|tagged| tagged.value))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub pid: u32,
    pub start_time_ms: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Server,
    ServerChild,
    ProviderRoot,
    TerminalRoot,
    ElectronMain,
    ElectronRenderer,
    ElectronGpu,
    ElectronUtility,
    ResourceMonitor,
    UnknownT3,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum IoMeaning {
    Storage,
    Logical,
    AllIo,
    Unavailable,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub identity: Identity,
    pub ppid: u32,
    pub child_pids: Vec<u32>,
    pub depth: usize,
    pub name: String,
    pub command: String,
    pub category: Category,
    pub cpu_percent: f64,
    pub cpu_time_ms: f64,
    pub resident_bytes: f64,
    pub io_read_bytes: f64,
    pub io_write_bytes: f64,
    pub io_read_bytes_per_second: f64,
    pub io_write_bytes_per_second: f64,
    pub io_semantics: IoMeaning,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Aggregate {
    pub process_count: i64,
    pub current_cpu_percent: f64,
    pub cpu_time_ms: f64,
    pub current_rss_bytes: f64,
    pub peak_rss_bytes: f64,
    pub io_read_bytes: f64,
    pub io_write_bytes: f64,
    pub io_read_bytes_per_second: f64,
    pub io_write_bytes_per_second: f64,
    pub process_starts: i64,
    pub process_exits: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Groups {
    pub backend: Aggregate,
    pub electron: Aggregate,
    pub monitor: Aggregate,
    #[serde(rename = "allT3")]
    pub all: Aggregate,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceStatus {
    Starting,
    Healthy,
    Degraded,
    Unavailable,
    Stopped,
}

impl SourceStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Unavailable => "unavailable",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub status: SourceStatus,
    #[serde(default, deserialize_with = "maybe")]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub native: Source,
    pub desktop: Source,
    #[serde(default, deserialize_with = "maybe")]
    pub sidecar_version: Option<String>,
    #[serde(default, deserialize_with = "maybe")]
    pub sidecar_pid: Option<u32>,
    pub restart_count: i64,
    pub collection_duration_micros: f64,
    pub scanned_process_count: i64,
    pub retained_process_count: i64,
    pub inaccessible_process_count: i64,
}

/// `Unknown` when the machine did not say.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Known {
    True,
    False,
    Unknown,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Power {
    pub idle: Known,
    pub idle_seconds: Option<f64>,
    pub locked: Known,
    pub suspended: bool,
    pub on_battery: Known,
    pub low_power_mode: Known,
    pub thermal_state: String,
}

impl Power {
    pub fn is_reported(&self) -> bool {
        [self.on_battery, self.low_power_mode, self.idle, self.locked]
            .iter()
            .any(|state| *state != Known::Unknown)
            || self.thermal_state != "unknown"
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub component: String,
    pub operation: String,
    pub logical_read_bytes: f64,
    pub logical_write_bytes: f64,
    pub count: i64,
    pub duration_ms: f64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Attributions {
    pub entries: Vec<Attribution>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub read_at: String,
    pub sample_interval_ms: f64,
    pub processes: Vec<Process>,
    pub groups: Groups,
    pub power: Power,
    #[serde(default, deserialize_with = "maybe")]
    pub speed_limit_percent: Option<f64>,
    pub attribution: Attributions,
    pub health: Health,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub started_at: String,
    pub avg_cpu_percent: f64,
    pub max_cpu_percent: f64,
    #[serde(default)]
    pub io_read_bytes: f64,
    #[serde(default)]
    pub io_write_bytes: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSummary {
    pub identity: Identity,
    pub name: String,
    pub command: String,
    pub category: Category,
    pub max_cpu_percent: f64,
    pub cpu_time_ms: f64,
    pub peak_rss_bytes: f64,
    pub io_read_bytes: f64,
    pub io_write_bytes: f64,
    pub sample_count: i64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub buckets: Vec<Bucket>,
    pub top_processes: Vec<ProcessSummary>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Problem {
    pub message: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveProcess {
    pub pid: u32,
    pub start_time_ms: u64,
    pub cpu_percent: f64,
    pub rss_bytes: f64,
    pub command: String,
    #[serde(default)]
    pub name: String,
    pub depth: usize,
    pub child_pids: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub server_pid: u32,
    pub read_at: String,
    pub process_count: i64,
    pub total_rss_bytes: f64,
    pub total_cpu_percent: f64,
    pub processes: Vec<LiveProcess>,
    #[serde(default, deserialize_with = "maybe")]
    pub error: Option<Problem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PastProcess {
    pub process_key: String,
    pub pid: u32,
    pub command: String,
    #[serde(default)]
    pub name: String,
    pub depth: usize,
    pub is_server_root: bool,
    pub current_cpu_percent: f64,
    pub avg_cpu_percent: f64,
    pub max_cpu_percent: f64,
    pub cpu_seconds_approx: f64,
    pub max_rss_bytes: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Past {
    pub read_at: String,
    pub sample_interval_ms: f64,
    pub retained_sample_count: i64,
    pub total_cpu_seconds_approx: f64,
    pub buckets: Vec<Bucket>,
    pub top_processes: Vec<PastProcess>,
    #[serde(default, deserialize_with = "maybe")]
    pub error: Option<Problem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpanSummary {
    pub name: String,
    pub count: i64,
    pub failure_count: i64,
    pub average_duration_ms: f64,
    pub max_duration_ms: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommonFailure {
    pub name: String,
    pub cause: String,
    pub count: i64,
    pub last_seen_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub name: String,
    pub cause: String,
    pub duration_ms: f64,
    pub ended_at: String,
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub name: String,
    pub duration_ms: f64,
    pub ended_at: String,
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEvent {
    pub span_name: String,
    pub level: String,
    pub message: String,
    pub seen_at: String,
    pub trace_id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Traces {
    pub read_at: String,
    pub record_count: i64,
    pub parse_error_count: i64,
    pub failure_count: i64,
    pub slow_span_threshold_ms: f64,
    pub slow_span_count: i64,
    pub top_spans_by_count: Vec<SpanSummary>,
    pub slowest_spans: Vec<Span>,
    pub common_failures: Vec<CommonFailure>,
    pub latest_failures: Vec<Failure>,
    pub latest_warning_and_error_logs: Vec<LogEvent>,
    #[serde(default, deserialize_with = "maybe")]
    pub partial_failure: Option<bool>,
    #[serde(default, deserialize_with = "maybe")]
    pub error: Option<Problem>,
}

#[derive(Debug, Deserialize)]
pub struct Signalled {
    pub signaled: bool,
    #[serde(default, deserialize_with = "maybe")]
    pub message: Option<String>,
}

/// The answer of `server.checkOtlpEndpoint`.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "_tag")]
pub enum Endpoint {
    #[serde(rename_all = "camelCase")]
    Accepted {
        latency_ms: f64,
    },
    Rejected {
        status: f64,
    },
    #[serde(rename_all = "camelCase")]
    Unreachable {
        timed_out: bool,
    },
}
