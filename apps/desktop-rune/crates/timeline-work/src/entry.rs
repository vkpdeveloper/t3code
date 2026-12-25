//! What a timeline item is, as the work rows see it: how it went and what kind of work it was.

use serde_json::Value;
use t3_store::{Item, ItemBody, Status};
use t3_ui::Icon;

use crate::paths;
use crate::t3_tools::{self, Definition, Mark};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Running,
    Done,
    Failed,
    Declined,
    Stopped,
    Idle,
}

/// Steps with the same action share one part of a group's summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Command,
    Edit,
    Read,
    FileSearch,
    CodeSearch,
    WebSearch,
    CreateThread,
    Other,
    Update,
}

pub struct Entry<'a> {
    pub item: &'a Item,
    pub progress: Progress,
    pub action: Action,
    /// One of T3 Code's own tools, which have their own words.
    pub tool: Option<&'static Definition>,
}

const NONE: &Value = &Value::Null;

impl<'a> Entry<'a> {
    pub fn new(item: &'a Item) -> Self {
        let tool = match &item.body {
            ItemBody::DynamicTool(body) => body
                .tool_name
                .as_deref()
                .or(item.title.as_deref())
                .and_then(|name| t3_tools::find(name, &body.input)),
            _ => None,
        };
        Self { item, progress: progress(item, tool.is_some()), action: action(item), tool }
    }

    pub fn failed(&self) -> bool {
        self.progress == Progress::Failed
    }

    /// Whether it is something the agent did, rather than news about the thread.
    pub fn is_tool(&self) -> bool {
        matches!(
            self.item.body,
            ItemBody::CommandExecution(_)
                | ItemBody::FileChange(_)
                | ItemBody::FileSearch(_)
                | ItemBody::WebSearch(_)
                | ItemBody::DynamicTool(_)
                | ItemBody::Subagent(_)
                | ItemBody::ThreadCreated(_)
                | ItemBody::UserInputRequest(_)
                | ItemBody::ApprovalRequest(_)
        )
    }

    pub fn is_thought(&self) -> bool {
        matches!(self.item.body, ItemBody::Reasoning(_))
    }

    /// Whether a group shows it. Thoughts without words and tools that never began are left out.
    pub fn is_visible(&self) -> bool {
        match &self.item.body {
            ItemBody::Reasoning(body) => !body.text.trim().is_empty() || body.text_omitted,
            _ => !self.is_tool() || self.progress != Progress::Idle,
        }
    }

    pub fn input(&self) -> &'a Value {
        match &self.item.body {
            ItemBody::DynamicTool(body) => &body.input,
            _ => NONE,
        }
    }

    pub fn icon(&self) -> Icon {
        if let Some(tool) = self.tool {
            return mark_icon(tool.mark);
        }
        match &self.item.body {
            ItemBody::Notification(body) => match body.source["kind"].as_str() {
                _ if &*body.outcome == "failed" => Icon::CircleAlert,
                Some("subagent" | "delegated_task") => Icon::Bot,
                Some("command") => Icon::Terminal,
                Some("monitor") => Icon::Eye,
                Some("background_task") => Icon::Zap,
                _ => mark_icon(Mark::T3),
            },
            ItemBody::SystemNotice(body) if body.level.as_deref().is_none_or(|l| l == "info") => {
                Icon::Zap
            }
            ItemBody::SystemNotice(_) => Icon::CircleAlert,
            ItemBody::UserInputRequest(_) | ItemBody::ApprovalRequest(_) => Icon::MessageCircle,
            ItemBody::TodoList(_) => Icon::ListTodo,
            ItemBody::Reasoning(_) => Icon::Brain,
            ItemBody::Subagent(_) => Icon::Bot,
            ItemBody::DynamicTool(body) => {
                if self.item.tool_surface.is_some() {
                    Icon::Monitor
                } else if is_script_tool(body.tool_name.as_deref()) {
                    Icon::Code2
                } else {
                    action_icon(self.action).unwrap_or(Icon::Wrench)
                }
            }
            _ if self.is_tool() => action_icon(self.action).unwrap_or(Icon::Zap),
            _ => Icon::Check,
        }
    }

    /// The files an edit touched, or the file a read or search names.
    pub fn files(&self) -> Vec<String> {
        match &self.item.body {
            ItemBody::FileChange(body) if body.changes.is_empty() => vec![body.file_name.clone()],
            ItemBody::FileChange(body) => {
                body.changes.iter().map(|change| change.path.clone()).collect()
            }
            ItemBody::DynamicTool(body) => match &body.viewed_image_path {
                Some(path) => vec![path.clone()],
                None => paths::in_tool_input(&body.input),
            },
            _ => Vec::new(),
        }
    }
}

/// The lines `items` added and removed, once any of them is known.
pub fn changed_lines<'a>(items: impl IntoIterator<Item = &'a Item>) -> Option<(usize, usize)> {
    let edits = items.into_iter().filter_map(|item| match &item.body {
        ItemBody::FileChange(body) if item.status == Status::Completed => {
            Some((body.additions.unwrap_or(0) as usize, body.deletions.unwrap_or(0) as usize))
        }
        _ => None,
    });
    let sum = edits.fold((0, 0), |sum, edit| (sum.0 + edit.0, sum.1 + edit.1));
    (sum != (0, 0)).then_some(sum)
}

pub fn mark_icon(mark: Mark) -> Icon {
    match mark {
        // The product's own mark is not in the icon set.
        Mark::T3 => Icon::MessageCircle,
        Mark::Browser => Icon::Globe,
        Mark::Device => Icon::Smartphone,
        Mark::PullRequest => Icon::GitPullRequestArrow,
    }
}

pub fn action_icon(action: Action) -> Option<Icon> {
    Some(match action {
        Action::Command => Icon::Terminal,
        Action::Edit => Icon::SquarePen,
        Action::Read => Icon::Eye,
        Action::FileSearch | Action::CodeSearch => Icon::Search,
        Action::WebSearch => Icon::Globe,
        Action::CreateThread => mark_icon(Mark::T3),
        Action::Other | Action::Update => return None,
    })
}

/// Tools that run a script the agent wrote, whose title says what the script is for.
pub fn is_script_tool(name: Option<&str>) -> bool {
    matches!(name, Some("js" | "cua_repl.js" | "node_repl.js"))
}

fn progress(item: &Item, is_ours: bool) -> Progress {
    match item.status {
        Status::Idle => Progress::Idle,
        Status::Failed => Progress::Failed,
        Status::Cancelled | Status::Interrupted | Status::RolledBack => {
            match item.tool_non_execution_kind.as_deref() {
                Some("declined") => Progress::Declined,
                _ => Progress::Stopped,
            }
        }
        status if status.is_active() => Progress::Running,
        _ if result_failed(item, is_ours) => Progress::Failed,
        _ => Progress::Done,
    }
}

/// Providers call a command completed when it ran, whatever it answered.
fn result_failed(item: &Item, is_ours: bool) -> bool {
    match &item.body {
        ItemBody::CommandExecution(body) => match (body.exit_code, body.output_indicates_failure) {
            (Some(code), _) => code != 0,
            (None, Some(failed)) => failed,
            (None, None) => body.output.as_deref().is_some_and(text_reports_failure),
        },
        ItemBody::DynamicTool(body) => {
            is_ours && body.output.as_ref().is_some_and(t3_tools::result_failed)
        }
        _ => false,
    }
}

/// Reads what a shell printed for want of an exit code. Only its start and end can matter.
fn text_reports_failure(text: &str) -> bool {
    const EDGE: usize = 32_768;
    const SIGNS: [&str; 8] = [
        "file not found",
        "no files found",
        "enoent",
        "no such file",
        "commandnotfoundexception",
        "command not found",
        "is not recognized as the name of a cmdlet",
        "exited with exit code",
    ];
    let edges = if text.len() <= EDGE * 2 {
        text.to_ascii_lowercase()
    } else {
        let (head, tail) =
            (text.floor_char_boundary(EDGE), text.ceil_char_boundary(text.len() - EDGE));
        format!("{}\n{}", &text[..head], &text[tail..]).to_ascii_lowercase()
    };
    let code_after = |at: usize| {
        let rest = edges[at..].trim_start_matches([':', ' ']);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.bytes().any(|digit| digit != b'0')
    };
    let sign = |sign: &&str| match sign.ends_with("code") {
        true => edges.match_indices(*sign).any(|(at, sign)| code_after(at + sign.len())),
        false => edges.contains(*sign),
    };
    if SIGNS.iter().any(sign) {
        return true;
    }
    edges.lines().map(|line| line.trim().trim_matches(['[', ']', '(', ')'])).any(|line| {
        let line = line.trim_start_matches("command ").trim_start_matches("process ");
        ["exited with code", "exit with code", "exit code"]
            .iter()
            .any(|start| line.starts_with(start) && code_after_in(line, start.len()))
    })
}

fn code_after_in(line: &str, at: usize) -> bool {
    let rest = line[at..].trim_start_matches([':', ' ']);
    rest.bytes().take_while(u8::is_ascii_digit).any(|digit| digit != b'0')
}

fn action(item: &Item) -> Action {
    match &item.body {
        ItemBody::ThreadCreated(_) => Action::CreateThread,
        ItemBody::CommandExecution(_) => Action::Command,
        ItemBody::FileChange(_) => Action::Edit,
        ItemBody::FileSearch(body) => {
            // Globs and content searches arrive as the same kind; only the title tells them apart.
            let glob = body.pattern.as_ref().map(|pattern| format!("Searched files {pattern}"));
            let is_glob =
                item.title.as_deref().zip(glob.as_deref()).is_some_and(|(title, glob)| {
                    title.strip_prefix(glob).is_some_and(|r| r.is_empty() || r.starts_with(" in "))
                });
            if is_glob { Action::FileSearch } else { Action::CodeSearch }
        }
        ItemBody::WebSearch(_) => {
            let title = item.title.as_deref().unwrap_or_default().to_ascii_lowercase();
            if title.contains("grep") { Action::CodeSearch } else { Action::WebSearch }
        }
        ItemBody::DynamicTool(body) if body.viewed_image_path.is_some() => Action::Read,
        ItemBody::DynamicTool(body) => tool_action(body.tool_name.as_deref(), &body.input),
        ItemBody::Subagent(_) | ItemBody::UserInputRequest(_) | ItemBody::ApprovalRequest(_) => {
            Action::Other
        }
        _ => Action::Update,
    }
}

fn tool_action(name: Option<&str>, input: &Value) -> Action {
    let kind = input["kind"].as_str().unwrap_or_default().to_ascii_lowercase();
    // A name with a server or a path in it is somebody's own tool, whatever it is called.
    let name = name
        .map(str::trim)
        .filter(|name| !name.contains("__") && !name.contains(['.', '/']))
        .map(|name| name.replace(['_', '-', ' '], "").to_ascii_lowercase());
    match (kind.as_str(), name.as_deref().unwrap_or_default()) {
        ("execute", _) => Action::Command,
        ("edit" | "move" | "delete" | "write", _) => Action::Edit,
        ("search", _) | (_, "find" | "grep" | "glob" | "rg" | "ls") => Action::CodeSearch,
        ("read", _) => Action::Read,
        (_, "terminal" | "bash" | "shell") => Action::Command,
        (_, "read" | "readfile") => Action::Read,
        _ => Action::Other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(value: Value) -> Item {
        let mut whole = json!({ "id": "item", "threadId": "thread", "status": "completed" });
        whole.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        Item::from_wire(whole).unwrap()
    }

    #[test]
    fn an_exit_code_outranks_what_was_printed() {
        let run = |more: Value| {
            let mut body = json!({ "type": "command_execution", "input": "x" });
            body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            Entry::new(&item(body)).progress
        };
        assert_eq!(run(json!({ "exitCode": 0, "output": "no such file" })), Progress::Done);
        assert_eq!(run(json!({ "exitCode": 2 })), Progress::Failed);
        assert_eq!(run(json!({ "output": "zsh: command not found: vp" })), Progress::Failed);
        assert_eq!(
            run(json!({ "output": "done\n[process exited with code 3]" })),
            Progress::Failed
        );
        assert_eq!(run(json!({ "output": "Exit code: 0" })), Progress::Done);
        assert_eq!(run(json!({ "output": "tests that exit code paths" })), Progress::Done);
    }

    #[test]
    fn tools_are_sorted_by_name_unless_they_belong_to_a_server() {
        let of = |name| tool_action(Some(name), &Value::Null);
        assert_eq!(of("Read"), Action::Read);
        assert_eq!(of("read_file"), Action::Read);
        assert_eq!(of("Grep"), Action::CodeSearch);
        assert_eq!(of("mcp__files__read"), Action::Other);
        assert_eq!(tool_action(None, &json!({ "kind": "edit" })), Action::Edit);
    }

    #[test]
    fn a_tool_the_person_declined_did_not_just_stop() {
        let tool = json!({
            "type": "dynamic_tool", "toolName": "x", "status": "cancelled",
            "toolNonExecutionKind": "declined",
        });
        assert_eq!(Entry::new(&item(tool)).progress, Progress::Declined);
    }
}
