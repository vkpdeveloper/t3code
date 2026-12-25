//! What a row opens to.

mod code;
mod command;
mod files;
mod tool;

use rune::{Cx, El, Tx, col, text};
use t3_core::{App, ThreadRef};
use t3_store::{Item, ItemBody, Status, Store};

use crate::content::Content;
use crate::entry::Entry;
use crate::labels::{Words, filled};
use crate::look;
use crate::state::{self, Row};

/// An open row, as the parts of its inside need it.
pub struct Open<'a> {
    pub key: &'a str,
    pub thread: &'a ThreadRef,
    pub root: &'a str,
    pub label: &'a str,
    pub row: &'a Row,
    /// The rest of the item is on its way.
    pub loading: bool,
}

/// Whether a row has anything to open to.
pub fn has_any(entry: &Entry) -> bool {
    match &entry.item.body {
        ItemBody::Reasoning(body) => !body.text.trim().is_empty() || body.text_omitted,
        ItemBody::CommandExecution(body) => {
            !body.input.trim().is_empty()
                || body.output.is_some()
                || body.output_omitted
                || body.exit_code.is_some_and(|code| code != 0)
        }
        ItemBody::FileChange(_) => true,
        ItemBody::FileSearch(body) => !body.results.is_empty() || body.pattern.is_some(),
        ItemBody::WebSearch(body) => !body.results.is_empty() || !body.patterns.is_empty(),
        ItemBody::DynamicTool(body) => {
            body.output_omitted
                || body.output.is_some()
                || body.input.as_object().is_some_and(|fields| !fields.is_empty())
                || body.input.as_str().is_some_and(|text| !text.trim().is_empty())
        }
        ItemBody::ApprovalRequest(body) => body.prompt.is_some(),
        ItemBody::UserInputRequest(body) => !body.questions.is_empty(),
        ItemBody::Notification(body) => body.detail.is_some(),
        ItemBody::SystemNotice(body) => !body.message.is_empty(),
        ItemBody::Error(body) => !body.failure.message.is_empty(),
        ItemBody::TodoList(body) => !body.steps.is_empty(),
        _ => false,
    }
}

pub fn draw(app: &App, cx: &mut Cx<App>, open: &Open, words: &Words, item: &Item) -> El {
    let inside = inside(app, cx, open, words, item);
    let (came, left) = (open.key.to_owned(), open.key.to_owned());
    col()
        .key(format!("{}-inside", open.key))
        .w_full()
        .pl(look::INDENT)
        .pt(4.0)
        .pb(8.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| state::came_on_screen(app, tx, &came))
        .on_unmount(move |app: &mut App, _: &mut Tx| state::left_screen(app, &left))
        .children(inside)
}

fn inside(app: &App, cx: &mut Cx<App>, open: &Open, words: &Words, item: &Item) -> Option<El> {
    let content = &open.row.content;
    match (&item.body, content) {
        (ItemBody::Reasoning(body), _) => {
            let (text, streaming) = (&body.text, body.streaming);
            Some(thought(app, cx, open.key, open.thread, text, streaming, open.loading))
        }
        (ItemBody::CommandExecution(body), _) => Some(command::draw(app, open, item, body)),
        (ItemBody::FileChange(body), Content::Edit(edit)) => {
            Some(files::edit(app, open, item, body, edit))
        }
        (ItemBody::FileSearch(body), _) => files::search(app, open, item, body),
        (ItemBody::WebSearch(body), _) => Some(tool::web_search(app, body)),
        (ItemBody::DynamicTool(_), Content::Read { path, code, is_part, note }) => {
            Some(files::read(app, open, item, path, code, *is_part, note.as_deref()))
        }
        (ItemBody::DynamicTool(body), Content::Tool { arguments, output }) => {
            Some(tool::call(app, open, item, body, arguments, output.as_ref()))
        }
        _ => plain(words, item).map(|words| {
            text(words)
                .font(look::TEXT)
                .color(app.colors.text_muted)
                .wrap()
                .wrap_anywhere()
                .w_full()
                .selectable(true)
        }),
    }
}

/// The model's own words, as it wrote them.
pub fn thought(
    app: &App,
    cx: &mut Cx<App>,
    key: &str,
    thread: &ThreadRef,
    words: &str,
    streaming: bool,
    loading: bool,
) -> El {
    if words.trim().is_empty() {
        let label = if loading { "Loading output…" } else { "Output is no longer available." };
        return look::aside(app, &t3_prefs::t(app, label, &[]));
    }
    let key = format!("{key}-thought");
    let words = t3_markdown::markdown(app, cx, &key, words, streaming, Some(thread));
    let words = col().w_full().pr(12.0).child(words);
    look::scroller(app, format!("{key}-scroll"), 384.0, streaming, words)
}

fn plain(words: &Words, item: &Item) -> Option<String> {
    match &item.body {
        ItemBody::ApprovalRequest(body) => body.prompt.clone(),
        ItemBody::SystemNotice(body) => Some(body.message.clone()),
        ItemBody::Notification(body) => {
            Some(filled(body.detail.as_deref()).unwrap_or(&body.summary).to_owned())
        }
        ItemBody::Error(body) => Some(words.error(item, body).1),
        ItemBody::UserInputRequest(body) => {
            let ask = |question: &t3_store::Question| {
                let options = question.options.iter().map(|option| format!("\n• {}", option.label));
                std::iter::once(question.question.clone()).chain(options).collect::<String>()
            };
            Some(body.questions.iter().map(ask).collect::<Vec<_>>().join("\n\n"))
        }
        ItemBody::TodoList(body) => {
            let steps = body.steps.iter().map(|step| {
                let mark = match step.status {
                    Status::Completed => "✓",
                    Status::Running => "◉",
                    _ => "○",
                };
                format!("{mark} {}", step.text)
            });
            Some(steps.collect::<Vec<_>>().join("\n"))
        }
        _ => None,
    }
}

pub fn is_loading(app: &App, thread: &ThreadRef, item: &str) -> bool {
    app.get::<Store>().detail(thread).is_some_and(|detail| detail.is_loading_item(item))
}
