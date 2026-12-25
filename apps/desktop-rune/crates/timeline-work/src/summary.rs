//! The one line that stands for a run of steps: "Ran 3 commands and read 2 files".

use std::collections::HashSet;

use serde_json::Value;
use t3_prefs::Translator;
use t3_store::ItemBody;
use t3_ui::Icon;

use crate::entry::{Action, Entry, Progress, action_icon, mark_icon};
use crate::labels::{EditKind, edit_kind};
use crate::t3_tools::{self, Call, Mark};

pub struct Summary {
    pub text: String,
    pub icon: Icon,
}

/// Approvals and finished background work report on other steps, so they only count alone.
fn counted<'e, 'a>(entries: &'e [Entry<'a>]) -> Vec<&'e Entry<'a>> {
    let steps = |entry: &&Entry| {
        !entry.is_thought()
            && !matches!(entry.item.body, ItemBody::ApprovalRequest(_) | ItemBody::Notification(_))
    };
    let counted: Vec<_> = entries.iter().filter(steps).collect();
    if counted.is_empty() {
        return entries.iter().filter(|entry| !entry.is_thought()).collect();
    }
    counted
}

pub fn of(tr: &Translator, entries: &[Entry]) -> Summary {
    let steps = counted(entries);
    if steps.is_empty() {
        let text = match entries.len() {
            0 | 1 => tr.t_in("noun, a reasoning step", "Thought", &[]),
            count => tr.t("Thought (×{count})", &[("count", count.into())]),
        };
        return Summary { text, icon: Icon::Brain };
    }
    Summary { text: words(tr, &steps), icon: icon(&steps) }
}

#[derive(PartialEq)]
enum Key {
    Tool(&'static str),
    Action(Action),
}

struct Group<'e, 'a> {
    key: Key,
    priority: u8,
    entries: Vec<&'e Entry<'a>>,
}

fn words(tr: &Translator, steps: &[&Entry]) -> String {
    let mut groups: Vec<Group> = Vec::new();
    let mut sources: Vec<&Value> = Vec::new();
    let mut remaining = 0;
    for entry in steps {
        if let (Some(source), None) = (&entry.item.tool_source, entry.tool) {
            if !sources.iter().any(|known| known["name"] == source["name"]) {
                sources.push(source);
            }
            continue;
        }
        remaining += 1;
        let (key, priority) = match entry.tool {
            Some(tool) => (Key::Tool(tool.action), tool.priority()),
            None => (Key::Action(entry.action), priority(entry.action)),
        };
        match groups.iter_mut().find(|group| group.key == key) {
            Some(group) => group.entries.push(entry),
            None => groups.push(Group { key, priority, entries: vec![entry] }),
        }
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&at| (groups[at].priority, at));
    order.truncate(2);
    order.sort_unstable();

    let mut labels = Vec::new();
    if !sources.is_empty() {
        let names: Vec<_> =
            sources.iter().filter_map(|source| Some(source["name"].as_str()?.to_owned())).collect();
        let count = names.len();
        let names = join(tr, names);
        let text = if sources.iter().all(|source| source["kind"] == "integration") {
            "{count, plural, =1 {Used {names} integration} other {Used {names} integrations}}"
        } else {
            "Used {names}"
        };
        labels.push(tr.t(text, &[("names", names.into()), ("count", count.into())]));
    }
    for at in order {
        let group = &groups[at];
        remaining -= group.entries.len();
        labels.push(match group.key {
            Key::Tool(action) => {
                let calls: Vec<_> = group.entries.iter().map(|entry| call(entry)).collect();
                t3_tools::summarize(tr, action, &calls)
            }
            Key::Action(action) => did(tr, action, &group.entries),
        });
    }
    if remaining > 0 {
        labels.push(tr.t(
            "{count, plural, one {Performed {count} other action} other {Performed {count} other actions}}",
            &[("count", remaining.into())],
        ));
    }
    // German nouns keep their capitals inside a sentence.
    if !tr.code().starts_with("de") {
        for label in labels.iter_mut().skip(1) {
            *label = lower_first(label);
        }
    }
    join(tr, labels)
}

fn call<'e>(entry: &Entry<'e>) -> Call<'e> {
    let output = match &entry.item.body {
        ItemBody::DynamicTool(body) => body.output.as_ref(),
        _ => None,
    };
    Call { input: entry.input(), output, done: entry.progress == Progress::Done }
}

fn priority(action: Action) -> u8 {
    match action {
        Action::Command | Action::Edit | Action::CreateThread => 0,
        Action::Other | Action::Update => 2,
        _ => 1,
    }
}

fn did(tr: &Translator, action: Action, entries: &[&Entry]) -> String {
    let count = match action {
        Action::Edit => files_changed(entries),
        _ => entries.len(),
    };
    if let (Action::Edit, 1) = (action, count)
        && let Some(edited) = the_file(tr, entries)
    {
        return edited;
    }
    let source = match action {
        Action::Read => "{count, plural, one {Read {count} file} other {Read {count} files}}",
        Action::Edit => "{count, plural, one {Changed {count} file} other {Changed {count} files}}",
        Action::Command => {
            "{count, plural, one {Ran {count} command} other {Ran {count} commands}}"
        }
        Action::CreateThread => {
            "{count, plural, one {Created {count} thread} other {Created {count} threads}}"
        }
        Action::WebSearch => {
            "{count, plural, one {Searched the web {count} time} other {Searched the web {count} times}}"
        }
        Action::FileSearch => "Searched files",
        Action::CodeSearch => {
            "{count, plural, one {Searched code {count} time} other {Searched code {count} times}}"
        }
        Action::Other => "{count, plural, one {Used {count} tool} other {Used {count} tools}}",
        Action::Update => {
            "{count, plural, one {Received {count} update} other {Received {count} updates}}"
        }
    };
    tr.t(source, &[("count", count.into())])
}

/// Names the one file all of `entries` changed, when they did.
fn the_file(tr: &Translator, entries: &[&Entry]) -> Option<String> {
    let path = entries.first()?.files().into_iter().next()?;
    let name = path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty())?;
    let went = |kind| entries.iter().any(|entry| edit_kind(entry.item) == Some(kind));
    let source = match entries.iter().all(|entry| entry.progress == Progress::Done) {
        true if went(EditKind::Create) => "Created {label}",
        true if went(EditKind::Edit) => "Edited {label}",
        _ => return None,
    };
    Some(tr.t(source, &[("label", name.into())]))
}

fn files_changed(entries: &[&Entry]) -> usize {
    let mut unnamed = 0;
    let mut files = HashSet::new();
    for entry in entries {
        let named = entry.files();
        unnamed += usize::from(named.is_empty());
        files.extend(named);
    }
    files.len() + unnamed
}

fn icon(steps: &[&Entry]) -> Icon {
    let is_review = |entry: &&Entry| entry.tool.is_some_and(|tool| tool.mark == Mark::PullRequest);
    if steps.iter().all(is_review) {
        return Icon::GitPullRequestArrow;
    }
    let first = steps[0];
    let same = |entry: &&Entry| match (entry.tool, first.tool) {
        (Some(tool), Some(other)) => tool.mark == other.mark,
        (None, None) => entry.action == first.action,
        _ => false,
    };
    if !steps.iter().all(same) {
        return Icon::Hammer;
    }
    if let Some(tool) = first.tool {
        return mark_icon(tool.mark);
    }
    action_icon(first.action).unwrap_or(match &first.item.body {
        ItemBody::DynamicTool(_) => Icon::Hammer,
        ItemBody::Subagent(_) => Icon::Bot,
        _ if first.action == Action::Update => Icon::Hammer,
        _ => Icon::Zap,
    })
}

fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_lowercase().chain(letters).collect(),
        None => String::new(),
    }
}

fn join(tr: &Translator, mut items: Vec<String>) -> String {
    match items.len() {
        0 | 1 => items.pop().unwrap_or_default(),
        2 => {
            let second = items.pop().unwrap_or_default();
            let first = items.pop().unwrap_or_default();
            tr.t("{first} and {second}", &[("first", first.into()), ("second", second.into())])
        }
        _ => {
            let last = items.pop().unwrap_or_default();
            let first = items.pop().unwrap_or_default();
            let tail = tr.t_in(
                "last two items of a list of three or more",
                "{first}, and {last}",
                &[("first", first.into()), ("last", last.into())],
            );
            items.into_iter().rev().fold(tail, |rest, first| {
                tr.t_in(
                    "an item followed by the rest of a list",
                    "{first}, {rest}",
                    &[("first", first.into()), ("rest", rest.into())],
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use t3_store::Item;

    use super::*;

    fn summary(values: &[Value]) -> String {
        let items: Vec<_> = values
            .iter()
            .map(|value| {
                let mut whole = json!({ "id": "item", "threadId": "t", "status": "completed" });
                whole.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
                Item::from_wire(whole).unwrap()
            })
            .collect();
        let entries: Vec<_> = items.iter().map(Entry::new).collect();
        of(&Translator::load("en", Default::default()), &entries).text
    }

    #[test]
    fn a_summary_names_what_matters_and_counts_the_rest() {
        let run = json!({ "type": "command_execution", "input": "ls" });
        let edit = json!({ "type": "file_change", "fileName": "a.ts" });
        let named = json!({ "type": "file_change", "fileName": "src/b.ts", "operation": "modify" });
        let read = json!({ "type": "dynamic_tool", "toolName": "Read", "input": {} });
        let think = json!({ "type": "reasoning", "text": "hm" });
        assert_eq!(summary(&[think.clone(), think.clone()]), "Thought (×2)");
        assert_eq!(summary(&[run.clone(), think, run.clone()]), "Ran 2 commands");
        assert_eq!(
            summary(&[read.clone(), edit.clone(), edit.clone(), run.clone()]),
            "Changed 1 file, ran 1 command, and performed 1 other action"
        );
        assert_eq!(
            summary(&[named.clone(), named.clone(), run.clone()]),
            "Edited b.ts and ran 1 command"
        );
        assert_eq!(summary(&[named, edit]), "Changed 2 files");
        assert_eq!(summary(&[read, run]), "Read 1 file and ran 1 command");
    }

    #[test]
    fn integrations_come_first() {
        let source = json!({ "key": "linear", "name": "Linear", "kind": "integration" });
        let tool = json!({ "type": "dynamic_tool", "toolName": "mcp__linear__list",
            "input": {}, "toolSource": source });
        let run = json!({ "type": "command_execution", "input": "ls" });
        assert_eq!(
            summary(&[run, tool.clone(), tool]),
            "Used Linear integration and ran 1 command"
        );
    }
}
