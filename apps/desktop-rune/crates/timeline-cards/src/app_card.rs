//! Tools that answer with a small web app (`ui://`): the tool's result, and the app under it.
//! Without a web view there is a way to the app in a browser instead.

use rune::{Cx, El, Tx, col, row, text};
use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{DynamicTool, Item, Store};
use t3_ui::{Icon, busy, font, open_link, text_button};

use crate::answered;
use crate::line::{self, Line};

const FIELD: &str = "t3McpApp";

pub(crate) struct Reference {
    server: String,
    tool: String,
}

/// The app a tool's output points at, wherever the provider put it.
pub(crate) fn reference(tool: &DynamicTool) -> Option<Reference> {
    let found = tool.output.as_ref()?.get(FIELD)?;
    let is_app = found["resourceUri"].as_str()?.starts_with("ui://");
    let word = |name: &str| found[name].as_str().unwrap_or_default().to_owned();
    (is_app && found["attachmentId"].is_string())
        .then(|| Reference { server: word("server"), tool: word("tool") })
}

pub(crate) fn card(
    app: &App,
    cx: &Cx<App>,
    thread: &ThreadRef,
    item: &Item,
    tool: &DynamicTool,
    reference: &Reference,
) -> El {
    let name = match reference.tool.as_str() {
        "" => t(app, "App", &[]),
        name => name.to_owned(),
    };
    let words = row()
        .gap(8.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .child(line::words(app, name.clone()))
        .child(
            text(reference.server.clone())
                .font(font::SMALL)
                .color(app.colors.text_faint)
                .truncate()
                .shrink(),
        );
    let key = format!("app-{}", item.id);
    let mut line = Line::new(key.clone(), line::mark(app, Icon::AppWindow), words, name)
        .loads(thread, item)
        .detail(app, || result(app, thread, item, tool));
    if let Some(shown) = t3_chat_pages::tool_app(thread, item) {
        let frame = t3_chat_pages::tool_app_view(app, cx, &shown);
        return col().w_full().gap(8.0).child(line.build(app)).child(frame);
    }
    if let Some(environment) = app.environments.get(&thread.environment) {
        let base = environment.http_base.trim_end_matches('/');
        let url = format!("{base}/{}/{}", thread.environment, thread.thread);
        let open = t(app, "Open in browser", &[]);
        line = line.end(text_button(app, format!("{key}-open"), open, {
            move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url)
        }));
    }
    line.build(app)
}

fn result(app: &App, thread: &ThreadRef, item: &Item, tool: &DynamicTool) -> El {
    let c = &app.colors;
    let detail = app.get::<Store>().detail(thread);
    if detail.is_some_and(|detail| detail.is_loading_item(&item.id)) {
        return busy(app, t(app, "Loading", &[]));
    }
    let said = tool.output.as_ref().map(words).filter(|said| !said.trim().is_empty());
    match said {
        Some(said) => answered::output(app, &said),
        None => col().child(line::prose(t(app, "No output", &[]), c.text_faint)),
    }
}

/// A tool result as text, without the pointer to its app.
fn words(output: &Value) -> String {
    if let Some(text) = output.as_str() {
        return text.to_owned();
    }
    let content = output.get("content").unwrap_or(output);
    if let Some(blocks) = content.as_array() {
        let texts: Vec<&str> = blocks.iter().filter_map(|block| block["text"].as_str()).collect();
        if !texts.is_empty() {
            return texts.join("\n");
        }
    }
    let mut rest = output.clone();
    if let Some(fields) = rest.as_object_mut() {
        fields.remove(FIELD);
        if fields.is_empty() {
            return String::new();
        }
    }
    serde_json::to_string_pretty(&rest).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn results_leave_the_pointer_out() {
        let pointer = json!({ "resourceUri": "ui://a", "attachmentId": "1" });
        assert_eq!(words(&json!({ "t3McpApp": pointer })), "");
        let both =
            json!({ "content": [{ "type": "text", "text": "3 rows" }], "t3McpApp": pointer });
        assert_eq!(words(&both), "3 rows");
        assert_eq!(words(&json!({ "a": 1, "t3McpApp": pointer })), "{\n  \"a\": 1\n}");
    }
}
