//! Calls of tools T3 Code has no special view for, and web searches.

use rune::{El, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_store::{DynamicTool, Item, Store, WebSearch};
use t3_ui::{Button, ButtonKind, ButtonSize, copy_button, font, motion};

use super::Open;
use super::code::code;
use crate::content::Code;
use crate::labels::{arguments, filled};
use crate::look;
use crate::output::Argument;

const OUTPUT_HEIGHT: f32 = 320.0;
/// Long arguments, such as a whole script, scroll instead of pushing the answer away.
const ARGUMENTS_HEIGHT: f32 = 256.0;

pub fn call(
    app: &App,
    open: &Open,
    item: &Item,
    body: &DynamicTool,
    arguments: &[Argument],
    output: Option<&Code>,
) -> El {
    let mut parts = Vec::new();
    if !arguments.is_empty() {
        let given = rune::memo(
            format!("{}-given", open.key),
            (item.revision, look::code_font(app).size.to_bits()),
            || given(app, arguments),
        );
        parts.push(look::scroller(
            app,
            format!("{}-given-scroll", open.key),
            ARGUMENTS_HEIGHT,
            false,
            given,
        ));
    }
    if let Some(output) = output {
        parts.push(answer(app, open, item, output));
    } else if body.output_expired {
        parts.push(aside(app, "Output is no longer available."));
    } else if open.loading {
        parts.push(aside(app, "Loading output…"));
    } else if body.output_omitted {
        parts.push(aside(app, "Output is no longer available."));
    } else if !item.status.is_active() {
        parts.push(aside(app, "No output."));
    }
    let mut panel = look::panel(app);
    for (index, part) in parts.into_iter().enumerate() {
        if index > 0 {
            panel = panel.child(t3_ui::separator(app));
        }
        panel = panel.child(part);
    }
    match linked_thread(app, open.thread, body) {
        Some(thread) => {
            col().w_full().gap(6.0).items_start().child(panel).child(open_chat(app, open, thread))
        }
        None => panel,
    }
}

fn aside(app: &App, words: &str) -> El {
    row().w_full().px(12.0).py(8.0).child(look::aside(app, &t(app, words, &[])))
}

fn given(app: &App, arguments: &[Argument]) -> El {
    let c = &app.colors;
    let style = look::code_font(app);
    let line = |argument: &Argument| {
        let value = argument.text.trim_end();
        let words = rune::rich(value.to_owned(), look::syntax(app, argument.language, value))
            .font(style)
            .color(c.text_prose)
            .wrap_anywhere()
            .selectable(true);
        if argument.key.is_empty() {
            return row().w_full().child(words.w_full().shrink());
        }
        let name = text(argument.key.clone()).font(style).color(c.text_faint);
        // A value of several lines starts under its name, so its own indents line up.
        if value.contains('\n') {
            col().w_full().child(name).child(words.w_full())
        } else {
            row().w_full().gap(8.0).items_start().child(name).child(words.grow(1.0).w(0.0))
        }
    };
    col().w_full().px(12.0).py(8.0).gap(2.0).children(arguments.iter().map(line))
}

fn answer(app: &App, open: &Open, item: &Item, output: &Code) -> El {
    let group = format!("{}-answer", open.key);
    let words = output.text.clone();
    let copy = copy_button(
        app,
        &format!("{}-copy", open.key),
        &t(app, "Copy", &[]),
        ButtonSize::Tiny,
        move |_| words.to_string(),
    );
    col()
        .key(group.clone())
        .w_full()
        .hover_group()
        .child(code(app, open.key, item.revision, output, open.row, OUTPUT_HEIGHT))
        .child(motion::reveal_on_hover(
            row().absolute(0.0, 6.0).w_full().pr(10.0).justify_end().child(copy),
            group,
        ))
}

/// The other chat a tool of T3 Code's worked on.
fn linked_thread(app: &App, thread: &ThreadRef, body: &DynamicTool) -> Option<ThreadRef> {
    crate::t3_tools::find(body.tool_name.as_deref()?, &body.input)?;
    let output = body.output.as_ref();
    let made = output.and_then(|output| {
        output["threadId"].as_str().or_else(|| output["structuredContent"]["threadId"].as_str())
    });
    let given = arguments(&body.input);
    let id = filled(made.or_else(|| given["threadId"].as_str()))?;
    let environment = filled(given["environmentId"].as_str()).unwrap_or(&thread.environment);
    let linked = ThreadRef { environment: environment.into(), thread: id.into() };
    (linked != *thread && app.get::<Store>().thread(&linked).is_some()).then_some(linked)
}

fn open_chat(app: &App, open: &Open, thread: ThreadRef) -> El {
    let title = app.get::<Store>().thread(&thread).map(|found| found.title.clone());
    Button::new(t(app, "Open chat", &[]))
        .key(format!("{}-chat", open.key))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .tooltip(title.unwrap_or_default())
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(thread.clone())));
        })
        .build(app)
}

pub fn web_search(app: &App, body: &WebSearch) -> El {
    let c = &app.colors;
    let patterns = (!body.patterns.is_empty()).then(|| {
        text(body.patterns.join("\n"))
            .font(look::code_font(app))
            .color(c.text_prose)
            .wrap()
            .shrink()
            .selectable(true)
    });
    let results = body.results.iter().map(|result| {
        let title = filled(result.title.as_deref()).or(filled(result.url.as_deref()));
        let is_web = |url: &&str| url.starts_with("https://") || url.starts_with("http://");
        let heading = match (title, filled(result.url.as_deref()).filter(is_web)) {
            (Some(title), Some(url)) => t3_ui::link(app, title, url),
            (title, _) => text(title.map_or_else(|| t(app, "Search result", &[]), str::to_owned))
                .font(font::BODY_MEDIUM)
                .color(c.text),
        };
        let snippet = filled(result.snippet.as_deref()).map(|words| {
            text(words).font(font::ROW).color(c.text_muted).wrap().max_lines(3).w_full()
        });
        col().w_full().items_start().child(heading.shrink()).children(snippet)
    });
    col().w_full().gap(8.0).children(patterns).children(results)
}
