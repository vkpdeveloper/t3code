//! What a row says.

use serde_json::Value;
use t3_prefs::Translator;
use t3_store::{ErrorItem, Item, ItemBody, Status};

use crate::entry::{Action, Entry, Progress, is_script_tool};
use crate::{command, paths, summary, thought};

/// A language and the project's folder, which paths are shown from.
pub struct Words<'a> {
    pub tr: &'a Translator,
    pub root: &'a str,
}

impl Words<'_> {
    /// The label of a row in a list of steps.
    pub fn label(&self, entry: &Entry) -> String {
        let tr = self.tr;
        let item = entry.item;
        if let Some(tool) = entry.tool {
            return tool.sentence(tr, entry.progress, entry.input());
        }
        match &item.body {
            ItemBody::SystemNotice(body) => body.message.clone(),
            ItemBody::Reasoning(body) => {
                let thought = thought::plain(&body.text);
                if thought.is_empty() { self.thinking() } else { one_line(&thought) }
            }
            ItemBody::CommandExecution(body) => {
                if let Some(label) = filled(body.description.as_deref()) {
                    self.with_progress(label, entry.progress)
                } else if body.input.trim().is_empty() {
                    match filled(item.title.as_deref()) {
                        Some(title) if !is_generic_command(title) => heading(title),
                        _ => self.command_progress(entry.progress),
                    }
                } else {
                    command::display(&body.input)
                }
            }
            ItemBody::FileSearch(body) => match filled(item.title.as_deref()) {
                Some(title) => title.to_owned(),
                None => match filled(body.pattern.as_deref()) {
                    Some(query) => tr.t("Searched {query}", &[("query", query.into())]),
                    None => tr.t("Searched files", &[]),
                },
            },
            ItemBody::WebSearch(body) if !body.patterns.is_empty() => body.patterns.join(", "),
            ItemBody::WebSearch(_) => match filled(item.title.as_deref()) {
                Some(title) => heading(title),
                None => tr.t("Searched the web", &[]),
            },
            ItemBody::DynamicTool(_) => self.tool(entry),
            ItemBody::FileChange(_) => self.edit(entry),
            ItemBody::ApprovalRequest(body) => match filled(body.prompt.as_deref()) {
                Some(prompt) => one_line(prompt),
                None => tr.t("Approval requested", &[]),
            },
            ItemBody::UserInputRequest(_) => match item.status {
                status if status.is_active() => tr.t("Input requested", &[]),
                _ => tr.t("Answered questions", &[]),
            },
            ItemBody::TodoList(body) => {
                let done =
                    body.steps.iter().filter(|step| step.status == Status::Completed).count();
                let total = body.steps.len();
                let args = [("done", done.into()), ("total", total.into())];
                match body.steps.iter().find(|step| step.status == Status::Running) {
                    Some(step) => tr.t(
                        "Tasks {done}/{total} · {current}",
                        &[
                            ("done", done.into()),
                            ("total", total.into()),
                            ("current", (&step.text).into()),
                        ],
                    ),
                    None => tr.t("Tasks {done}/{total}", &args),
                }
            }
            ItemBody::Notification(body) => match filled(Some(&body.summary)) {
                Some(summary) => one_line(summary),
                None => self.titled(item),
            },
            ItemBody::Error(body) => self.error(item, body).0,
            ItemBody::ThreadCreated(_) => tr.t("Created thread", &[]),
            ItemBody::Checkpoint(_) => tr.t("Checkpoint captured", &[]),
            ItemBody::Compaction(body) if filled(body.summary.as_deref()).is_some() => {
                one_line(body.summary.as_deref().unwrap_or_default())
            }
            _ => self.titled(item),
        }
    }

    /// The label of a group's only step, which stands where a summary would.
    pub fn single(&self, entry: &Entry) -> String {
        match &entry.item.body {
            ItemBody::WebSearch(_) => match filled(entry.item.title.as_deref()) {
                Some(title) => heading(title),
                None => self.tr.t("Web search", &[]),
            },
            ItemBody::FileChange(_) if edit_kind(entry.item).is_none() => {
                summary::of(self.tr, std::slice::from_ref(entry)).text
            }
            _ => self.label(entry),
        }
    }

    /// The label of the step under way.
    pub fn live(&self, entry: &Entry) -> String {
        match &entry.item.body {
            ItemBody::Reasoning(_) => self.thinking(),
            ItemBody::CommandExecution(body)
                if filled(body.description.as_deref()).is_none()
                    && !body.input.trim().is_empty() =>
            {
                let Some(program) = command::program(&body.input) else {
                    return self.command_progress(entry.progress);
                };
                let source = match entry.progress {
                    Progress::Running => "Running {command}",
                    Progress::Failed => "Failed {command}",
                    Progress::Declined => "Declined {command}",
                    Progress::Stopped => "Stopped {command}",
                    Progress::Done | Progress::Idle => "Ran {command}",
                };
                self.tr.t(source, &[("command", program.into())])
            }
            _ => self.label(entry),
        }
    }

    pub fn thinking(&self) -> String {
        self.tr.t_in("status of an agent reasoning", "Thinking", &[])
    }

    pub fn path(&self, path: &str) -> String {
        paths::shown(path, self.root)
    }

    fn with_progress(&self, label: &str, progress: Progress) -> String {
        let source = match progress {
            Progress::Declined => "Declined · {label}",
            Progress::Stopped => "Stopped · {label}",
            Progress::Running => "Running · {label}",
            Progress::Failed => "Failed · {label}",
            Progress::Done | Progress::Idle => return one_line(label),
        };
        self.tr.t(source, &[("label", one_line(label).into())])
    }

    fn command_progress(&self, progress: Progress) -> String {
        let source = match progress {
            Progress::Running => "Running command",
            Progress::Failed => "Failed command",
            Progress::Declined => "Declined command",
            Progress::Stopped => "Stopped command",
            Progress::Done | Progress::Idle => "Ran command",
        };
        self.tr.t(source, &[])
    }

    fn tool(&self, entry: &Entry) -> String {
        let ItemBody::DynamicTool(body) = &entry.item.body else { return String::new() };
        let tr = self.tr;
        let input = arguments(&body.input);
        match entry.action {
            Action::FileSearch | Action::CodeSearch | Action::WebSearch => {
                if let Some(label) = self.search(input) {
                    return label;
                }
            }
            Action::Read => {
                let files = entry.files();
                return match files.split_first() {
                    Some((first, [])) => tr.t("Read {path}", &[("path", self.path(first).into())]),
                    Some((first, rest)) => tr.t(
                        "Read {path} +{count} more",
                        &[("path", self.path(first).into()), ("count", rest.len().into())],
                    ),
                    None => tr.t("Read file", &[]),
                };
            }
            _ => {}
        }
        let name = body.tool_name.as_deref();
        let title = filled(entry.item.title.as_deref());
        if name == Some("Skill")
            && let Some(skill) = filled(input["skill"].as_str())
        {
            return tr.t("Skill: {name}", &[("name", skill.into())]);
        }
        if is_script_tool(name) {
            if let Some(title) = filled(input["title"].as_str()) {
                return title.to_owned();
            }
            if let Some(title) = title.filter(|title| *title != "js" && Some(*title) != name) {
                return title.to_owned();
            }
            return match name {
                Some("cua_repl.js") => tr.t("Computer use", &[]),
                _ => tr.t("Run JavaScript", &[]),
            };
        }
        if entry.action == Action::Command
            && let Some(command) = filled(input["command"].as_str())
        {
            return command::display(command);
        }
        if entry.action == Action::Edit
            && let Some(path) = entry.files().first()
        {
            return self.path(path);
        }
        match title.or(filled(name)) {
            Some(title) => heading(title),
            None => tr.t("Tool call", &[]),
        }
    }

    fn search(&self, input: &Value) -> Option<String> {
        let pick = |keys: &[&str]| keys.iter().find_map(|key| filled(input[*key].as_str()));
        let query = pick(&["pattern", "query", "searchTerm", "regex", "grep", "needle"]);
        let glob = pick(&[
            "glob",
            "globPattern",
            "glob_pattern",
            "include",
            "filePattern",
            "file_pattern",
        ]);
        let target =
            pick(&["path", "target_directory", "targetDirectory", "directory", "cwd", "root"])
                .and_then(|path| {
                    path.split(['/', '\\']).rfind(|part| !part.is_empty() && *part != ".")
                });
        let t = |source, args: &[(&str, &str)]| {
            let args: Vec<_> = args.iter().map(|(name, value)| (*name, (*value).into())).collect();
            Some(self.tr.t(source, &args))
        };
        match (query, glob, target) {
            (Some(query), glob, target) if target.or(glob).is_some() => {
                let scope = target.or(glob).unwrap_or_default();
                t("Searched {query} in {target}", &[("query", query), ("target", scope)])
            }
            (Some(query), ..) => t("Searched {query}", &[("query", query)]),
            (None, Some(glob), Some(target)) => {
                t("Searched files {glob} in {target}", &[("glob", glob), ("target", target)])
            }
            (None, Some(glob), None) => t("Searched files {glob}", &[("glob", glob)]),
            (None, None, Some(target)) => t("Searched in {target}", &[("target", target)]),
            (None, None, None) => None,
        }
    }

    fn edit(&self, entry: &Entry) -> String {
        let files = entry.files();
        let Some((first, rest)) = files.split_first() else { return self.titled(entry.item) };
        let path = self.path(first);
        if !rest.is_empty() {
            let args = [("path", path.into()), ("count", rest.len().into())];
            return self.tr.t(
                "{count, plural, one {{path} +{count} more} other {{path} +{count} more}}",
                &args,
            );
        }
        let Some(kind) = edit_kind(entry.item) else { return path };
        let (source, name) = match (entry.progress, kind) {
            (Progress::Declined, _) => ("Declined · {path}", "path"),
            (Progress::Stopped, _) => ("Stopped · {path}", "path"),
            (Progress::Failed, EditKind::Create) => ("Failed to create {label}", "label"),
            (Progress::Failed, EditKind::Edit) => ("Failed to edit {label}", "label"),
            (Progress::Running, EditKind::Create) => ("Creating {label}", "label"),
            (Progress::Running, EditKind::Edit) => ("Editing {label}", "label"),
            (Progress::Done, EditKind::Create) => ("Created {label}", "label"),
            (Progress::Done, EditKind::Edit) => ("Edited {label}", "label"),
            (Progress::Idle, _) => return path,
        };
        self.tr.t(source, &[(name, path.into())])
    }

    /// What went wrong with the provider, in a few words and in its own.
    pub fn error(&self, item: &Item, body: &ErrorItem) -> (String, String) {
        let tr = self.tr;
        let is_limit = &*body.failure.class == "usage_limit";
        let Some(retry) = &body.retry else {
            let label = match filled(item.title.as_deref()) {
                _ if is_limit => tr.t("Usage limit reached", &[]),
                Some(title) => title.to_owned(),
                None => tr.t("Provider error", &[]),
            };
            return (label, body.failure.message.clone());
        };
        let progress = match retry.max_attempts {
            Some(most) => format!("{}/{most}", retry.attempt),
            None => retry.attempt.to_string(),
        };
        let source = match item.status {
            Status::Running => "Retrying provider ({progress})",
            Status::Completed => {
                "{attempt, plural, one {Provider recovered ({progress} retry)} other {Provider recovered ({progress} retries)}}"
            }
            Status::Failed if is_limit => {
                "{attempt, plural, one {Usage limit reached after {progress} retry} other {Usage limit reached after {progress} retries}}"
            }
            Status::Failed => {
                "{attempt, plural, one {Provider error after {progress} retry} other {Provider error after {progress} retries}}"
            }
            _ => "Provider retry stopped ({progress})",
        };
        let args = [("progress", progress.into()), ("attempt", retry.attempt.into())];
        let label = tr.t(source, &args);
        let mut detail = body.failure.message.clone();
        if item.status == Status::Running
            && let Some(delay) = retry.retry_delay_ms.filter(|delay| *delay > 0)
        {
            detail.push(' ');
            detail.push_str(&match delay {
                ..1000 => tr.t("Retrying in {delay}ms.", &[("delay", delay.into())]),
                _ => {
                    let seconds = tr.decimal(delay as f64 / 1000.0, 1);
                    tr.t("Retrying in {delay}s.", &[("delay", seconds.into())])
                }
            });
        }
        (label, detail)
    }

    fn titled(&self, item: &Item) -> String {
        if let Some(title) = filled(item.title.as_deref()) {
            return heading(title);
        }
        let kind = match &item.body {
            ItemBody::Other(value) => value["type"].as_str().unwrap_or_default().to_owned(),
            body => serde_json::to_value(body)
                .ok()
                .and_then(|value| Some(value["type"].as_str()?.to_owned()))
                .unwrap_or_default(),
        };
        match kind.as_str() {
            "" => self.tr.t("Tool call", &[]),
            kind => heading(&kind.replace('_', " ")),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Create,
    Edit,
}

/// Whether an edit made one file or changed one. None for anything else, such as a move.
pub fn edit_kind(item: &Item) -> Option<EditKind> {
    let ItemBody::FileChange(body) = &item.body else { return None };
    let (operation, moved) = match body.changes.as_slice() {
        [] => (body.operation.as_deref()?, false),
        [change] => (&*change.operation, change.old_path.is_some()),
        _ => return None,
    };
    match operation {
        "add" | "added" | "create" => Some(EditKind::Create),
        "modify" | "modified" | "update" | "edit" if !moved => Some(EditKind::Edit),
        _ => None,
    }
}

/// A provider can wrap a tool's arguments with the name of its server.
pub fn arguments(input: &Value) -> &Value {
    match input.get("args") {
        Some(args) if args.is_object() => args,
        _ => input,
    }
}

pub fn filled(text: Option<&str>) -> Option<&str> {
    text.map(str::trim).filter(|text| !text.is_empty())
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_generic_command(title: &str) -> bool {
    matches!(without_completed(title), "Ran command" | "Run command" | "Command")
}

fn without_completed(title: &str) -> &str {
    let title = title.trim();
    let short = [" completed", " complete"].iter().find_map(|end| {
        let at = title.len().checked_sub(end.len())?;
        let tail = title.get(at..)?;
        tail.eq_ignore_ascii_case(end).then(|| title[..at].trim_end())
    });
    short.unwrap_or(title)
}

fn heading(title: &str) -> String {
    let title = without_completed(title);
    let mut letters = title.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn say(value: Value) -> String {
        let mut whole = json!({ "id": "item", "threadId": "thread", "status": "completed" });
        whole.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        let item = Item::from_wire(whole).unwrap();
        let tr = Translator::load("en", Default::default());
        Words { tr: &tr, root: "/home/me/atlas" }.label(&Entry::new(&item))
    }

    #[test]
    fn tools_say_what_they_did() {
        let read = json!({ "type": "dynamic_tool", "toolName": "Read",
            "input": { "file_path": "/home/me/atlas/src/a.ts" } });
        assert_eq!(say(read), "Read atlas/src/a.ts");
        let grep = json!({ "type": "dynamic_tool", "toolName": "Grep",
            "input": { "pattern": "TODO", "path": "/home/me/atlas/src/" } });
        assert_eq!(say(grep), "Searched TODO in src");
        let skill =
            json!({ "type": "dynamic_tool", "toolName": "Skill", "input": { "skill": "x" } });
        assert_eq!(say(skill), "Skill: x");
        let mcp = json!({ "type": "dynamic_tool", "title": "list issues completed", "input": {} });
        assert_eq!(say(mcp), "List issues");
        assert_eq!(say(json!({ "type": "brand_new_kind" })), "Brand new kind");
    }

    #[test]
    fn edits_name_the_file_and_how_it_went() {
        let edit = |more: Value| {
            let mut edit = json!({ "type": "file_change", "fileName": "src/a.ts" });
            edit.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            say(edit)
        };
        assert_eq!(edit(json!({ "operation": "create" })), "Created atlas/src/a.ts");
        assert_eq!(
            edit(json!({ "operation": "modify", "status": "failed" })),
            "Failed to edit atlas/src/a.ts"
        );
        let two = json!({ "changes": [
            { "operation": "update", "path": "a" }, { "operation": "update", "path": "b" }
        ] });
        assert_eq!(edit(two), "atlas/a +1 more");
    }

    #[test]
    fn a_retry_says_how_far_it_got() {
        let retry = |status: &str| {
            say(json!({ "type": "error", "status": status,
                "failure": { "class": "provider_error", "message": "Overloaded" },
                "retry": { "attempt": 2, "maxAttempts": 5, "retryDelayMs": 1500 } }))
        };
        assert_eq!(retry("running"), "Retrying provider (2/5)");
        assert_eq!(retry("completed"), "Provider recovered (2/5 retries)");
        assert_eq!(retry("failed"), "Provider error after 2/5 retries");
    }
}
