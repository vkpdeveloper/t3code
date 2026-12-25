//! T3 Code's own tools, named by what they do ("Opened a pull request") instead of by tool name.

mod table;

use std::collections::BTreeSet;

use serde_json::Value;
use t3_prefs::Translator;

use crate::entry::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    T3,
    Browser,
    Device,
    PullRequest,
}

#[derive(Debug)]
pub struct Definition {
    name: &'static str,
    /// The verb, running, completed, and what it acts on.
    labels: [&'static str; 4],
    /// Calls with the same action share one part of a group's summary.
    pub action: &'static str,
    pub mark: Mark,
}

struct Summary {
    action: &'static str,
    /// The id that tells one thing from another, so five edits to one thread count once.
    counts: &'static str,
    done: &'static str,
    tried: &'static str,
}

const SERVERS: [&str; 5] = ["t3-code-direct", "t3_code_direct", "t3-code", "t3_code", "t3code"];

fn known(name: &str) -> Option<&'static Definition> {
    let at = table::TOOLS.binary_search_by(|tool| tool.name.cmp(name)).ok()?;
    Some(&table::TOOLS[at])
}

/// The tool behind a provider's spelling of its name: `mcp__t3-code__link_issue`,
/// `t3-code.link_issue`, `t3_code · link_issue` or `link_issue`.
fn named(raw: &str) -> Option<&'static Definition> {
    let label = raw.trim().trim_end_matches("completed").trim_end_matches("complete").trim();
    let lower = label.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("mcp__")
        && let Some(split) = rest.find("__")
    {
        let ours = SERVERS.contains(&&rest[..split]);
        return if ours { known(&rest[split + 2..]) } else { None };
    }
    let plain = lower.trim_start_matches("mcp_").trim_start_matches("mcp-");
    for server in SERVERS {
        if let Some(rest) = plain.strip_prefix(server) {
            let tool = rest.trim_start_matches(|c: char| "_-.:/· ".contains(c));
            if tool.len() < rest.len()
                && let Some(found) = known(tool)
            {
                return Some(found);
            }
        }
    }
    known(label).or_else(|| {
        let suffixed = |tool: &&Definition| {
            lower.strip_suffix(tool.name).is_some_and(|before| before.ends_with('_'))
        };
        let threaded = plain.starts_with("t3-code-");
        table::TOOLS.iter().filter(|_| threaded).filter(suffixed).max_by_key(|t| t.name.len())
    })
}

/// The tool a call used. One tool can do several things, so its input picks the words.
pub fn find(name: &str, input: &Value) -> Option<&'static Definition> {
    let tool = named(name)?;
    let field = |key: &str| input.get(key).or_else(|| input.get("args")?.get(key));
    let text = |key| field(key).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
    let replaced = match tool.name {
        "pull_request_list" if text("query").is_some() => "pull_request_search".to_owned(),
        "t3_mcp_server_update" if input.get("server").is_some_and(Value::is_null) => {
            "mcp_server_remove".to_owned()
        }
        "t3_thread_configure" if input.is_object() && field("modelSelection").is_none() => {
            "t3_thread_configuration".to_owned()
        }
        "schedule_task" if field("scheduledTaskId").is_some_and(|id| !id.is_null()) => {
            "update_scheduled_task".to_owned()
        }
        "t3_thread_transfer" => match text("action") {
            Some("fork") => "t3_thread_fork".to_owned(),
            Some("merge_back") => "t3_thread_merge_back".to_owned(),
            Some("status") => "t3_thread_transfers".to_owned(),
            _ => return Some(tool),
        },
        "preview_act" => format!("preview_{}", text("action").unwrap_or("act")),
        "t3_queue" | "t3_pending_request" => {
            format!("{}_{}", tool.name, text("action").unwrap_or_default())
        }
        _ => return Some(tool),
    };
    Some(known(&replaced).unwrap_or(tool))
}

impl Definition {
    /// "Linking a pull request", or "Linked PR #12" when the call names one.
    pub fn sentence(&self, tr: &Translator, progress: Progress, input: &Value) -> String {
        let [action, running, completed, detail] = self.labels;
        let (verb, going) = (action.to_lowercase(), running.to_lowercase());
        let number = pull_request_number(input).filter(|_| self.names_pull_request());
        let on = if number.is_some() { "{changeRequest} #{number}" } else { detail };
        let source = format!(
            "{{status, select, inProgress {{{running} {on}}} completed {{{completed} {on}}} \
             failed {{Failed to {verb} {on}}} declined {{Declined to {verb} {on}}} \
             stopped {{Stopped {going} {on}}} other {{{running} {on}}}}}"
        );
        let status = match progress {
            Progress::Running => "inProgress",
            Progress::Done => "completed",
            Progress::Failed => "failed",
            Progress::Declined => "declined",
            Progress::Stopped => "stopped",
            Progress::Idle => "other",
        };
        let number = number.map(|number| number.to_string()).unwrap_or_default();
        let kind = if input.to_string().contains("/merge_requests/") { "MR" } else { "PR" };
        let args =
            [("status", status.into()), ("changeRequest", kind.into()), ("number", number.into())];
        tr.t(&source, &args)
    }

    fn names_pull_request(&self) -> bool {
        ["link-pr", "unlink-pr", "watch-pr", "unwatch-pr"].contains(&self.action)
    }

    /// 0 changes something, 1 looks something up, 2 is of no interest.
    pub fn priority(&self) -> u8 {
        const LOOKS: [&str; 25] = [
            "capabilities",
            "task-status",
            "schedule-list",
            "thread-list",
            "thread-read",
            "thread-wait",
            "thread-configuration",
            "thread-search",
            "thread-transfers",
            "queue-list",
            "queue-read",
            "question-list",
            "question-read",
            "secret-request",
            "worktree-list",
            "worktree-status",
            "project-list",
            "project-read",
            "environment-read",
            "environment-links",
            "environment-link",
            "environment-unlink",
            "theme-read",
            "widget-list",
            "mcp-server-list",
        ];
        const LATER: [&str; 6] =
            ["html-preview", "html-render", "send-to-user", "feedback", "browser", "device"];
        let action = self.action;
        let source_control = ["-pr", "-prs", "-pr-guide", "-pr-guides", "-issue", "-issues"];
        match action {
            "tool-search" => 2,
            _ if LOOKS.contains(&action) || LATER.contains(&action) => 1,
            _ if action.starts_with("ci-") || action.contains("issue-") => 1,
            _ if source_control.iter().any(|end| action.ends_with(end)) => 1,
            _ => 0,
        }
    }
}

fn pull_request_number(input: &Value) -> Option<u64> {
    let from_url = input.get("url").and_then(Value::as_str).and_then(|url| {
        let at = ["/pull/", "/merge_requests/", "/pull-requests/", "/pulls/"]
            .iter()
            .find_map(|part| Some(url.find(part)? + part.len()))?;
        let digits: String = url[at..].chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    from_url.or_else(|| input.get("number")?.as_u64()).filter(|number| *number > 0)
}

pub struct Call<'a> {
    pub input: &'a Value,
    pub output: Option<&'a Value>,
    pub done: bool,
}

/// "Created 2 threads", or "Tried to create 2 threads" when none of the calls worked.
pub fn summarize(tr: &Translator, action: &str, calls: &[Call]) -> String {
    let Ok(at) = table::SUMMARIES.binary_search_by(|summary| summary.action.cmp(action)) else {
        return String::new();
    };
    let summary = &table::SUMMARIES[at];
    let done = calls.iter().any(|call| call.done);
    let counted: Vec<_> = calls.iter().filter(|call| call.done || !done).collect();
    let id = |call: &&Call| {
        let key = summary.counts;
        let output = call.output.and_then(|output| {
            output.get(key).or_else(|| output.get("structuredContent")?.get(key))
        });
        let id = output.or_else(|| call.input.get(key)).and_then(Value::as_str);
        id.map(str::to_owned)
    };
    let ids: Vec<_> = counted.iter().copied().map(|call| id(&call)).collect();
    let unnamed = ids.iter().filter(|id| id.is_none()).count();
    let count = ids.into_iter().flatten().collect::<BTreeSet<_>>().len() + unnamed;
    tr.t(if done { summary.done } else { summary.tried }, &[("count", count.into())])
}

/// Whether a result says the call did not work although the provider called it completed.
pub fn result_failed(output: &Value) -> bool {
    fn read(value: &Value, depth: u8) -> bool {
        if depth > 4 {
            return false;
        }
        match value {
            Value::String(text) if text.len() <= 16_384 && text.trim_start().starts_with('{') => {
                serde_json::from_str(text).is_ok_and(|value| read(&value, depth + 1))
            }
            Value::Array(blocks) => blocks
                .iter()
                .take(32)
                .any(|block| block.get("text").is_some_and(|text| read(text, depth + 1))),
            Value::Object(fields) => {
                let flag = |key| fields.get(key) == Some(&Value::Bool(true));
                flag("isError")
                    || flag("is_error")
                    || fields.get("error").is_some_and(|error| !error.is_null())
                    || fields.get("_tag").is_some_and(|tag| tag == "OrchestratorMcpFailure")
                    || fields
                        .get("structuredContent")
                        .or_else(|| fields.get("content"))
                        .is_some_and(|content| read(content, depth + 1))
            }
            _ => false,
        }
    }
    read(output, 0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_tables_are_sorted() {
        assert!(table::TOOLS.is_sorted_by(|a, b| a.name < b.name));
        assert!(table::SUMMARIES.is_sorted_by(|a, b| a.action < b.action));
        for tool in table::TOOLS {
            assert!(table::SUMMARIES.iter().any(|s| s.action == tool.action), "{}", tool.action);
        }
    }

    #[test]
    fn names_are_read_as_each_provider_spells_them() {
        for name in [
            "mcp__t3-code__link_pull_request",
            "t3-code.link_pull_request",
            "t3_code · link_pull_request",
            "mcp__t3_code_direct__link_pull_request",
            "t3-code-9f_link_pull_request",
        ] {
            assert_eq!(named(name).map(|tool| tool.name), Some("link_pull_request"), "{name}");
        }
        assert!(named("mcp__tracker__link_pull_request").is_none());
        assert!(named("Read").is_none());
    }

    #[test]
    fn the_input_picks_the_words() {
        let tr = Translator::load("en", Default::default());
        let say = |name, input: Value, progress| {
            find(name, &input).unwrap().sentence(&tr, progress, &input)
        };
        let link = json!({ "url": "https://github.com/a/b/pull/12" });
        assert_eq!(say("link_pull_request", link, Progress::Done), "Linked PR #12");
        let click = json!({ "action": "click" });
        assert_eq!(say("preview_act", click, Progress::Running), "Clicking in the preview browser");
        let search = json!({ "query": "is:open" });
        assert_eq!(
            say("pull_request_list", search, Progress::Failed),
            "Failed to search pull requests"
        );
    }

    #[test]
    fn a_summary_counts_things_not_calls() {
        let tr = Translator::load("en", Default::default());
        let input = json!({ "threadId": "a" });
        let call = |done| Call { input: &input, output: None, done };
        assert_eq!(summarize(&tr, "thread-update", &[call(true), call(true)]), "Updated 1 thread");
        assert_eq!(summarize(&tr, "thread-send", &[call(false)]), "Tried to send 1 message");
    }
}
