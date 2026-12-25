//! How trackers, states, people and events read and look.

use rune::{Color, El};
use t3_core::{App, RpcError};
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_ui::{Brand, Icon, brand, host_icon, host_mark, icon, merged_color, open_color, rgb};

use crate::model::{Actor, Category, Detail, Event, IssueState, Label, Priority, Summary};

/// Reactions in the order they are offered.
pub const REACTIONS: [(&str, &str, &str); 8] = [
    ("thumbs-up", "👍", "Thumbs up"),
    ("thumbs-down", "👎", "Thumbs down"),
    ("laugh", "😄", "Laugh"),
    ("hooray", "🎉", "Hooray"),
    ("confused", "😕", "Confused"),
    ("heart", "❤️", "Heart"),
    ("rocket", "🚀", "Rocket"),
    ("eyes", "👀", "Eyes"),
];

pub fn tracker_name(kind: &str) -> &str {
    match kind {
        "azure-devops" => "Azure DevOps",
        "bitbucket" => "Bitbucket",
        "bitbucket-data-center" => "Bitbucket Data Center",
        "cursor-origin" => "Cursor Origin",
        "forgejo" => "Forgejo",
        "gitcafe" => "GitCafe",
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "tanstack-source" => "TanStack Source",
        "linear" => "Linear",
        "jira" => "Jira",
        "plane" => "Plane",
        other => other,
    }
}

pub fn tracker_icon(app: &App, kind: &str, size: f32) -> El {
    match kind {
        "linear" => brand(app, Brand::Linear, size),
        "jira" => brand(app, Brand::Jira, size),
        "plane" => brand(app, Brand::Plane, size),
        host if host_mark(host).is_some() => host_icon(app, host, size),
        _ => icon(Icon::Ticket, size).color(app.colors.text_muted),
    }
}

/// Green and violet mean what they mean for pull requests. Work that stopped is grey, so it does
/// not look like work that finished.
pub fn state_mark(app: &App, state: &IssueState) -> (Icon, Color) {
    match (state.category, state.close_reason.as_deref()) {
        (Category::Open, _) => (Icon::CircleDot, open_color(&app.colors)),
        (Category::Closed, None | Some("completed")) => {
            (Icon::CircleCheck, merged_color(&app.colors))
        }
        (Category::Closed, Some(_)) => (Icon::CircleSlash, app.colors.text_muted),
    }
}

pub fn priority_mark(app: &App, priority: Priority) -> (Icon, Color, String) {
    let c = &app.colors;
    let (icon, color, name) = match priority {
        Priority::Urgent => (Icon::CircleAlert, c.error, "Urgent"),
        Priority::High => (Icon::SignalHigh, c.attention, "High"),
        Priority::Medium => (Icon::SignalMedium, c.text_muted, "Medium"),
        Priority::Low => (Icon::SignalLow, c.text_muted, "Low"),
    };
    (icon, color, t_in(app, "issue priority", name, &[]))
}

/// GitHub's own account for someone who left.
pub fn actor_name(actor: Option<&Actor>) -> &str {
    actor.map_or("ghost", Actor::shown)
}

pub fn label_color(app: &App, label: &Label) -> Color {
    let hex = label.color.as_deref().map(|color| color.trim_start_matches('#'));
    let hex = hex.filter(|hex| hex.len() == 6).and_then(|hex| u32::from_str_radix(hex, 16).ok());
    hex.map_or(app.colors.text_muted, rgb)
}

/// `Dec 2 - Dec 3`, with years when the ends fall in different ones, or either end alone.
pub fn day_range(app: &App, issue: &Summary) -> Option<String> {
    // Midday, so a calendar day stays itself in every time zone.
    let day = |value: &Option<String>| {
        let value = value.as_deref()?;
        parse_time(&format!("{}T12:00:00Z", value.get(..10)?))
    };
    let translator = tr(app);
    let short = |at| translator.day_and_month(at);
    match (day(&issue.start_date), day(&issue.due_date)) {
        (Some(from), Some(to)) if from != to => {
            let year = |value: &Option<String>| value.as_deref().map(|it| it[..4].to_owned());
            if year(&issue.start_date) == year(&issue.due_date) {
                Some(format!("{} - {}", short(from), short(to)))
            } else {
                Some(format!("{} - {}", translator.date(from), translator.date(to)))
            }
        }
        (from, to) => to.or(from).map(short),
    }
}

pub fn ago(app: &App, iso: &str) -> String {
    parse_time(iso).map_or_else(String::new, |at| tr(app).ago(at, now_ms()))
}

pub fn ago_short(app: &App, iso: &str) -> String {
    parse_time(iso).map_or_else(String::new, |at| tr(app).ago_short(at, now_ms()))
}

pub fn full_time(app: &App, iso: &str) -> String {
    parse_time(iso).map_or_else(String::new, |at| tr(app).full_time(at))
}

/// A team key such as `ENG-7` already names its scope.
pub fn key_names_scope(issue: &Summary) -> bool {
    issue.display_key.to_lowercase().starts_with(&issue.scope.to_lowercase())
}

/// The text around what an event is about, so the subject can be a link.
pub fn event_sentence(app: &App, event: &Event) -> String {
    let detail = event.detail.as_deref();
    let with = |source: &str, name: &str, value: &str| t(app, source, &[(name, value.into())]);
    match (event.kind.as_str(), detail) {
        ("closed", Some(reason)) => {
            let reason = reason.replace(['-', '_'], " ").trim().to_lowercase();
            with("closed this as {reason}", "reason", &reason)
        }
        ("closed", None) => t(app, "closed this", &[]),
        ("reopened", _) => t(app, "reopened this", &[]),
        ("labeled", Some(label)) => with("added the {label} label", "label", label),
        ("labeled", None) => t(app, "added a label", &[]),
        ("unlabeled", Some(label)) => with("removed the {label} label", "label", label),
        ("unlabeled", None) => t(app, "removed a label", &[]),
        ("assigned", Some(person)) => with("assigned {person}", "person", person),
        ("assigned", None) => t(app, "assigned someone", &[]),
        ("unassigned", Some(person)) => with("unassigned {person}", "person", person),
        ("unassigned", None) => t(app, "unassigned someone", &[]),
        ("renamed", Some(title)) => with("renamed this to “{title}”", "title", title),
        ("renamed", None) => t(app, "renamed this", &[]),
        ("referenced", Some(source)) => with("referenced this from {source}", "source", source),
        ("referenced", None) => t(app, "referenced this", &[]),
        (_, Some(state)) => with("moved this to {state}", "state", state),
        (_, None) => t(app, "changed the state", &[]),
    }
}

/// What the viewer may do here: the issue being in a project's scope, what the tracker can do at
/// all, and what it grants this account.
pub struct Access {
    pub comment: bool,
    pub edit: bool,
    pub labels: bool,
    pub assignees: bool,
    pub react: bool,
    pub states: Vec<IssueState>,
}

pub fn access(detail: &Detail) -> Access {
    let (can, may, open) = (detail.capabilities, detail.viewer_permissions, detail.writable);
    let current = &detail.issue.state.name;
    let movable = open && may.set_state;
    Access {
        comment: open && can.comment && may.comment,
        edit: open && can.edit && may.edit,
        labels: open && can.labels && may.labels,
        assignees: open && can.assignees && may.assignees,
        react: open && can.reactions,
        states: detail
            .states
            .iter()
            .filter(|state| movable && state.name != *current)
            .cloned()
            .collect(),
    }
}

/// The server's reason without the name of the operation that failed.
pub fn reason(app: &App, error: &RpcError) -> String {
    let text = match error {
        RpcError::Failed(value) | RpcError::Defect(value) => {
            value.get("message").and_then(|message| message.as_str()).unwrap_or("").to_owned()
        }
        other => other.to_string(),
    };
    let text =
        match text.strip_prefix("Issue operation ").and_then(|rest| rest.split_once(" failed: ")) {
            Some((_, reason)) => reason.trim().to_owned(),
            None => text.trim().to_owned(),
        };
    if text.is_empty() { t(app, "The tracker refused it.", &[]) } else { text }
}
