//! Change requests as `packages/contracts/src/pullRequest.ts` sends them.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use t3_core::{EnvironmentId, RpcError};
use t3_prefs::parse_time;

/// Enums that keep reading when a newer server sends a value this app does not know.
macro_rules! wire_enum {
    ($name:ident { $($variant:ident = $wire:literal),+ $(,)? } default $default:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub fn wire(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }

            pub fn read(wire: &str) -> Option<Self> {
                match wire { $($wire => Some(Self::$variant),)+ _ => None }
            }
        }

        impl Default for $name {
            fn default() -> Self { Self::$default }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(self.wire())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                let wire = String::deserialize(from)?;
                Ok(Self::read(&wire).unwrap_or_default())
            }
        }
    };
}

wire_enum!(State { Open = "open", Closed = "closed", Merged = "merged" } default Open);
wire_enum!(ListState { All = "all", Open = "open", Closed = "closed", Merged = "merged" } default Open);
wire_enum!(Involvement { All = "all", Reviewing = "reviewing", Authored = "authored" } default All);
wire_enum!(Mergeability { Mergeable = "mergeable", Conflicting = "conflicting", Unknown = "unknown" } default Unknown);
wire_enum!(Draft { Only = "only", Hide = "hide" } default Only);
wire_enum!(Review {
    Approved = "approved",
    ChangesRequested = "changes-requested",
    Required = "review-required",
    None = "none",
} default Required);
wire_enum!(Checks { Passing = "passing", Failing = "failing", Pending = "pending" } default Pending);
wire_enum!(Sort {
    Ready = "ready",
    Blocked = "blocked",
    Updated = "updated",
    Newest = "newest",
    Oldest = "oldest",
    Largest = "largest",
    Smallest = "smallest",
} default Ready);

/// Reads the items that fit and drops the rest, so one odd row cannot empty the list.
fn each<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let items = Option::<Vec<Value>>::deserialize(from)?.unwrap_or_default();
    Ok(items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect())
}

fn count<'de, D: Deserializer<'de>>(from: D) -> Result<i64, D::Error> {
    Ok(Value::deserialize(from)?.as_f64().unwrap_or(0.0) as i64)
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Label {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Stack {
    pub position: i64,
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The server that read it, and the two times below, are filled in by [`Entry::adopt`].
    #[serde(skip)]
    pub environment: EnvironmentId,
    #[serde(skip)]
    pub updated: Option<i64>,
    #[serde(skip)]
    pub created: Option<i64>,
    #[serde(default)]
    pub stack: Option<Stack>,
    #[serde(default)]
    pub viewer: Option<String>,
    pub provider: String,
    pub host: String,
    pub project_id: String,
    pub repository: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub author: Option<Actor>,
    #[serde(default)]
    pub head_branch: String,
    #[serde(default)]
    pub base_branch: String,
    pub state: State,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub mergeability: Mergeability,
    #[serde(default, deserialize_with = "count")]
    pub additions: i64,
    #[serde(default, deserialize_with = "count")]
    pub deletions: i64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub observed_at: Option<i64>,
    #[serde(default)]
    pub viewer_review_requested: bool,
    #[serde(default, deserialize_with = "each")]
    pub labels: Vec<Label>,
    #[serde(default)]
    pub review_decision: Option<Review>,
    #[serde(default)]
    pub checks_state: Option<Checks>,
    #[serde(default)]
    pub visibility: Option<String>,
}

impl Entry {
    fn adopt(&mut self, environment: &EnvironmentId) {
        self.environment = environment.clone();
        self.updated = parse_time(&self.updated_at);
        self.created = parse_time(&self.created_at);
    }

    /// The same change request however it was read, so it also tells rows apart on screen.
    pub fn key(&self) -> String {
        format!("{}:{}:{}#{}", self.environment, self.host, self.repository, self.number)
    }

    pub fn author_login(&self) -> &str {
        self.author.as_ref().map_or("", |author| &author.login)
    }

    pub fn size(&self) -> i64 {
        self.additions + self.deletions
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub host: String,
    pub kind: String,
    #[serde(default)]
    pub searches_on_host: bool,
    #[serde(default)]
    pub actions: Option<Vec<String>>,
    #[serde(default)]
    pub project_ids: Option<Vec<String>>,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectError {
    pub project_title: String,
    pub message: String,
    #[serde(default)]
    pub reason: Option<String>,
}

pub type Cursors = BTreeMap<String, Value>;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListResult {
    pub viewers: BTreeMap<String, String>,
    #[serde(deserialize_with = "each")]
    pub providers: Vec<Provider>,
    #[serde(deserialize_with = "each")]
    pub entries: Vec<Entry>,
    #[serde(deserialize_with = "each")]
    pub errors: Vec<ProjectError>,
    pub truncated: bool,
    pub next_cursors: Cursors,
}

impl ListResult {
    pub fn read(environment: &EnvironmentId, value: Value) -> Option<Self> {
        let mut result: Self = serde_json::from_value(value).ok()?;
        result.entries.iter_mut().for_each(|entry| entry.adopt(environment));
        Some(result)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct FilterOptions {
    #[serde(default, deserialize_with = "each")]
    pub labels: Vec<Label>,
    #[serde(default, deserialize_with = "each")]
    pub authors: Vec<Actor>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stat {
    pub project_id: String,
    #[serde(default)]
    pub host: Option<String>,
    pub repository: String,
    pub number: i64,
    pub additions: i64,
    pub deletions: i64,
}

/// What an action answers with, once the host has done it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub state: State,
    #[serde(default)]
    pub is_draft: Option<bool>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub observed_at: Option<i64>,
}

/// Why a server could not read its change requests, in the words the app uses for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    pub message: String,
    /// `cli-missing`, `cli-unauthenticated`, `rate-limited` and the like.
    pub reason: Option<String>,
}

impl Failure {
    /// Also returns the part of the list the server managed to read before it failed.
    pub fn read(error: &RpcError) -> (Self, Option<Value>) {
        let RpcError::Failed(value) = error else {
            return (Self { message: error.to_string(), reason: None }, None);
        };
        let field = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let reason = field("reason");
        let message = match reason.as_deref() {
            Some("cli-missing") => field("requirement").unwrap_or_else(|| {
                "The tool this host is read through is not installed or set up.".into()
            }),
            Some("cli-unauthenticated") => field("requirement")
                .unwrap_or_else(|| "This host has no working credentials.".into()),
            Some("provider-unsupported") => {
                "Change requests cannot be browsed for this project's host yet.".into()
            }
            Some("repository-without-project") => match field("host") {
                Some(host) => format!(
                    "No project in T3 Code is on {host}. Add any {host} project to read its change requests."
                ),
                None => format!(
                    "{} is not a project in T3 Code. Add it as a project to read its change requests.",
                    field("repository").unwrap_or_else(|| "This repository".into())
                ),
            },
            _ => field("detail").unwrap_or_else(|| error.to_string()),
        };
        (Self { message, reason }, value.get("listResult").filter(|v| v.is_object()).cloned())
    }

    pub fn needs_setup(&self) -> bool {
        needs_setup(self.reason.as_deref())
    }
}

/// Whether the source control settings are where it gets fixed.
pub fn needs_setup(reason: Option<&str>) -> bool {
    let setup = ["cli-missing", "cli-unauthenticated", "missing-tool", "unauthenticated"];
    reason.is_some_and(|reason| setup.contains(&reason))
}

pub type Row = Arc<Entry>;
