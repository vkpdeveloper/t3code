//! What servers send about usage: `packages/contracts/src/usage.ts` and `providerUsageLimits.ts`.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// The newest usage contract this client reads, and the oldest it still can.
pub const CONTRACT: u32 = 6;
pub const CONTRACT_SINCE: u32 = 4;

/// Entries a newer server added and this client cannot read are left out, not fatal.
fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let items = Vec::<Value>::deserialize(from)?;
    Ok(items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect())
}

fn readable_or_none<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    from: D,
) -> Result<Option<Vec<T>>, D::Error> {
    readable(from).map(Some)
}

/// In the order the page lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
    Grok,
    Cursor,
    Opencode,
    Antigravity,
    Pi,
    #[serde(rename = "githubCopilot")]
    Copilot,
    Muse,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenTotals {
    pub uncached_input_tokens: f64,
    pub cached_input_tokens: f64,
    pub cache_creation_tokens: f64,
    pub output_tokens: f64,
    /// Already part of `output_tokens`.
    pub reasoning_tokens: f64,
}

impl TokenTotals {
    pub fn total(&self) -> f64 {
        self.input() + self.output_tokens
    }

    pub fn input(&self) -> f64 {
        self.uncached_input_tokens + self.cached_input_tokens + self.cache_creation_tokens
    }

    pub fn add(&mut self, other: &Self) {
        self.uncached_input_tokens += other.uncached_input_tokens;
        self.cached_input_tokens += other.cached_input_tokens;
        self.cache_creation_tokens += other.cache_creation_tokens;
        self.output_tokens += other.output_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCost {
    pub input: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub output: f64,
}

impl CategoryCost {
    pub fn total(&self) -> f64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CostSource {
    ProviderReported,
    ModelPriced,
    Unpriced,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub day: String,
    pub hour_start: Option<String>,
    pub provider: Provider,
    pub model: String,
    pub source_path: Option<String>,
    pub totals: TokenTotals,
    pub cost_usd: f64,
    #[serde(default)]
    pub t3_cost_usd: f64,
    #[serde(default)]
    pub cache_savings_usd: f64,
    pub priced_cached_input_tokens: Option<f64>,
    pub category_cost_usd: Option<CategoryCost>,
    pub fast_cost_usd: Option<f64>,
    pub ultrafast_cost_usd: Option<f64>,
    pub speed_premium_usd: Option<f64>,
    pub cost_source: CostSource,
    pub records: f64,
    #[serde(default)]
    pub unpriced_records: f64,
    pub unpriced_tokens: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    pub host_id: String,
    pub provider: Provider,
    pub resolved_home_path: String,
    pub volume_id: String,
    pub physical_source_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceStatus {
    Ok,
    Missing,
    Partial,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub fingerprint: Fingerprint,
    pub status: SourceStatus,
    #[serde(default)]
    pub malformed_records: u64,
    #[serde(default)]
    pub distinct_sessions: u64,
    pub message: Option<String>,
    #[serde(default)]
    pub refreshing: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessRequest {
    pub instance_id: String,
    pub driver: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub contract_version: u32,
    pub read_at: String,
    #[serde(default, deserialize_with = "readable")]
    pub buckets: Vec<Bucket>,
    #[serde(default, deserialize_with = "readable")]
    pub sources: Vec<Source>,
    pub model_filter: Option<Value>,
    #[serde(default, deserialize_with = "readable")]
    pub access_requests: Vec<AccessRequest>,
    pub revision: Option<String>,
    #[serde(default)]
    pub not_modified: bool,
}

impl Summary {
    /// Whether every source was read fully, so asking again brings nothing new.
    pub fn settled(&self) -> bool {
        !self.sources.iter().any(|source| source.refreshing)
    }

    /// A reply that only says "unchanged" keeps the buckets of the reply it refers to.
    pub fn hydrated(mut self, base: Option<&Summary>) -> Self {
        if self.not_modified
            && let Some(base) = base
            && base.revision == self.revision
        {
            self.not_modified = false;
            self.buckets = base.buckets.clone();
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowKind {
    Session,
    Weekly,
    Monthly,
    Other,
}

impl WindowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::Other => "other",
        }
    }
}

/// One rolling allowance of an account, such as its five hours or its week.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    pub id: String,
    pub kind: WindowKind,
    pub label: String,
    pub used_percent: f64,
    #[serde(default)]
    pub overage_allowed: bool,
    pub resets_at: Option<String>,
    pub window_duration_mins: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditOption {
    pub credit_id: String,
    pub label: String,
    pub description: String,
    pub available_count: u32,
    pub expires_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetCredits {
    pub available_count: u32,
    pub next_expires_at: Option<String>,
    pub next_credit_id: Option<String>,
    #[serde(default, deserialize_with = "readable_or_none")]
    pub options: Option<Vec<CreditOption>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ExternalUsage {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnavailableReason {
    Unsupported,
    ProbeFailed,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Unavailable {
    pub reason: UnavailableReason,
    pub message: Option<String>,
}

/// An account's allowances as last read, or why they could not be.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub checked_at: String,
    #[serde(default, deserialize_with = "readable")]
    pub windows: Vec<LimitWindow>,
    #[serde(default)]
    pub zero_spend_cap: bool,
    pub credential_fingerprint: Option<String>,
    pub reset_credits: Option<ResetCredits>,
    pub external_usage: Option<ExternalUsage>,
    #[serde(default)]
    pub needs_usage_access: bool,
    pub unavailable: Option<Unavailable>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubAccount {
    pub id: String,
    pub driver: String,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub workspace_id: Option<String>,
    pub models: Option<Vec<String>>,
    pub usage_limits: Limits,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaAccount {
    pub id: String,
    pub label: String,
    pub provider_instance_id: Option<String>,
    pub windows: Vec<LimitWindow>,
}

/// A hub or web address that reports limits for accounts this machine is not signed in to.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitSource {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub origin: Option<String>,
    pub endpoint: Option<String>,
    pub checked_at: String,
    #[serde(default, deserialize_with = "readable")]
    pub accounts: Vec<HubAccount>,
    #[serde(default, deserialize_with = "readable")]
    pub quota_accounts: Vec<QuotaAccount>,
    #[serde(default)]
    pub unread_providers: Vec<String>,
    pub error: Option<String>,
}

pub fn list<T: DeserializeOwned>(value: Option<&Value>) -> Vec<T> {
    let items = value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    items.iter().filter_map(|item| T::deserialize(item).ok()).collect()
}

/// Keeps first-seen order, as the web app's maps do.
pub struct Ordered<T> {
    at: HashMap<String, usize>,
    pub items: Vec<T>,
}

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Self { at: HashMap::new(), items: Vec::new() }
    }
}

impl<T> Ordered<T> {
    pub fn get(&self, key: &str) -> Option<&T> {
        self.at.get(key).map(|&at| &self.items[at])
    }

    pub fn entry(&mut self, key: &str, new: impl FnOnce() -> T) -> &mut T {
        let at = *self.at.entry(key.to_owned()).or_insert_with(|| {
            self.items.push(new());
            self.items.len() - 1
        });
        &mut self.items[at]
    }
}
