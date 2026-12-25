//! Jupyter notebooks: cells and the outputs saved with them. Code is only ever shown.

use std::borrow::Cow;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use rune::{Cx, El, GrowthSpec, ScrollSpec, TextStyle, Tx, col, row, text};
use rune_kit::syntax::{Highlight, Highlighter};
use serde_json::{Map, Value};
use t3_core::App;
use t3_prefs::t;
use t3_settings_appearance::library::syntax_theme;
use t3_ui::{Button, ButtonKind, ButtonSize, font};

use crate::flow::{self, Block, Paper, from_markdown};
use crate::picture::{Budget, Picture};
use crate::state::{self, Entry, Failure, Id};
use crate::{chrome, html};

const CELLS: usize = 500;
/// Characters in one cell or output.
const TEXT: usize = 256_000;
const OUTPUTS: usize = 100;
/// Base64 of one picture.
const PICTURE: usize = 4 << 20;
const STEP: usize = 20;
const WIDTH: f32 = 896.0;

pub struct Document {
    cells: Vec<Cell>,
    language: String,
    shown: usize,
}

struct Cell {
    body: Body,
    outputs: Vec<Output>,
}

enum Body {
    Markdown(Vec<Block>),
    Code { text: String, highlights: Vec<Highlight> },
    Raw(String),
}

enum Output {
    Text(String),
    Page(Vec<Block>),
    Picture(Picture),
}

pub fn open(bytes: &[u8]) -> Result<Document, Failure> {
    let broken = || Failure::from("This file is not a valid notebook.");
    let source = crate::text::decode(bytes)?;
    let notebook: Value = serde_json::from_str(&source).map_err(|_| broken())?;
    let cells = notebook.get("cells").and_then(Value::as_array);
    let supported = notebook.get("nbformat").and_then(Value::as_u64) == Some(4);
    let Some(cells) = cells.filter(|cells| supported && cells.len() <= CELLS) else {
        return Err("Preview supports version 4 notebooks with up to 500 cells.".into());
    };
    let language = language(&notebook);
    let mut budget = Budget::default();
    let highlighter = Highlighter::builtin();
    let mut read = Vec::with_capacity(cells.len());
    for cell in cells {
        let source = lines(cell.get("source"))?.into_owned();
        let body = match cell.get("cell_type").and_then(Value::as_str) {
            Some("markdown") => {
                let attached = cell.get("attachments");
                Body::Markdown(from_markdown(&source, &mut |address| {
                    let encoded = match address.strip_prefix("attachment:") {
                        Some(name) => {
                            let types = attached?.get(name)?.as_object()?;
                            types.values().find_map(Value::as_str)?
                        }
                        None => data_address(address)?,
                    };
                    budget.read(&unpack(encoded)?)
                }))
            }
            Some("raw") => Body::Raw(source),
            _ => {
                let highlights = highlighter.highlight(Some(&language), &source).to_vec();
                Body::Code { text: source, highlights }
            }
        };
        let mut outputs = Vec::new();
        // What a stream printed so far, by its name.
        let mut stream: Option<(&str, String)> = None;
        let saved = cell.get("outputs").and_then(Value::as_array);
        for output in saved.into_iter().flatten() {
            if output.get("output_type").and_then(Value::as_str) == Some("stream") {
                let name = output.get("name").and_then(Value::as_str).unwrap_or_default();
                let printed = lines(output.get("text"))?;
                match &mut stream {
                    Some((last, text)) if *last == name => text.push_str(&printed),
                    _ => {
                        push_text(&mut outputs, stream.take().map(|(_, text)| text));
                        stream = Some((name, printed.into_owned()));
                    }
                }
                if stream.as_ref().is_some_and(|(_, text)| text.len() > 4 * TEXT) {
                    return Err(LONG.into());
                }
                continue;
            }
            push_text(&mut outputs, stream.take().map(|(_, text)| text));
            outputs.extend(saved_output(output, &mut budget)?);
            if outputs.len() > OUTPUTS {
                return Err("A notebook cell has too many outputs to preview.".into());
            }
        }
        push_text(&mut outputs, stream.take().map(|(_, text)| text));
        read.push(Cell { body, outputs });
    }
    Ok(Document { cells: read, language, shown: STEP })
}

const LONG: &str = "A notebook cell is too large to preview.";

fn language(notebook: &Value) -> String {
    let named = |path: &str| notebook.pointer(path).and_then(Value::as_str);
    let kernel = named("/metadata/kernelspec/name").map(|name| match name {
        name if name.starts_with("python") => "python",
        name if name.starts_with("julia") => "julia",
        name => name,
    });
    let name = named("/metadata/language_info/name")
        .or_else(|| named("/metadata/kernelspec/language"))
        .or(kernel)
        .unwrap_or_default();
    let kept = name.to_lowercase();
    let kept = kept.chars().filter(|c| c.is_ascii_alphanumeric() || "+#-".contains(*c));
    let name: String = kept.take(40).collect();
    if name.is_empty() { "text".into() } else { name }
}

/// Text a notebook keeps whole or as a list of lines.
fn lines(value: Option<&Value>) -> Result<Cow<'_, str>, Failure> {
    let text = match value {
        Some(Value::String(text)) => Cow::Borrowed(text.as_str()),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => Cow::Borrowed(""),
    };
    if text.len() > 4 * TEXT || text.chars().count() > TEXT {
        return Err(LONG.into());
    }
    Ok(text)
}

fn push_text(outputs: &mut Vec<Output>, text: Option<String>) {
    let text = text.map(|text| plain(&text).trim_end().to_owned());
    outputs.extend(text.filter(|text| !text.is_empty()).map(Output::Text));
}

/// The best form an output was saved in: a picture, then a page, then its text.
fn saved_output(output: &Value, budget: &mut Budget) -> Result<Option<Output>, Failure> {
    let empty = Map::new();
    let data = output.get("data").and_then(Value::as_object).unwrap_or(&empty);
    for kind in ["image/png", "image/jpeg", "image/gif", "image/webp"] {
        let picture = data.get(kind).and_then(|encoded| {
            let encoded = match encoded {
                Value::String(encoded) => encoded.clone(),
                Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
                _ => return None,
            };
            budget.read(&unpack(&encoded)?)
        });
        if let Some(picture) = picture {
            return Ok(Some(Output::Picture(picture)));
        }
    }
    if data.contains_key("text/html") {
        let page = lines(data.get("text/html"))?;
        let mut picture = |address: &str| budget.read(&unpack(data_address(address)?)?);
        let blocks = html::blocks(&html::parse(&page), 13.0, &mut picture);
        if !blocks.is_empty() {
            return Ok(Some(Output::Page(blocks)));
        }
    }
    if data.contains_key("image/svg+xml") {
        let drawing = lines(data.get("image/svg+xml"))?;
        if let Some(picture) = budget.read(drawing.as_bytes()) {
            return Ok(Some(Output::Picture(picture)));
        }
    }
    let trace = match output.get("traceback").and_then(Value::as_array) {
        Some(lines) if !lines.is_empty() => {
            let lines: Vec<_> = lines.iter().filter_map(Value::as_str).collect();
            lines.join("\n").into()
        }
        _ => Cow::Borrowed(""),
    };
    let named = |name| output.get(name).and_then(Value::as_str);
    let error = match (named("ename"), named("evalue")) {
        (Some(name), Some(value)) => format!("{name}: {value}").into(),
        _ => Cow::Borrowed(""),
    };
    let printed = [
        lines(output.get("text"))?,
        lines(data.get("text/plain"))?,
        lines(data.get("text/markdown"))?,
        trace,
        error,
    ];
    let mut found = Vec::new();
    push_text(&mut found, printed.into_iter().find(|text| !text.is_empty()).map(Cow::into_owned));
    Ok(found.pop())
}

/// The payload of a `data:` address. Any other would have to be fetched.
fn data_address(address: &str) -> Option<&str> {
    let (kind, data) = address.strip_prefix("data:image/")?.split_once(',')?;
    kind.ends_with(";base64").then_some(data)
}

fn unpack(encoded: &str) -> Option<Vec<u8>> {
    if encoded.len() > PICTURE {
        return None;
    }
    let packed: Vec<u8> = encoded.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
    BASE64_STANDARD.decode(packed).ok()
}

/// What a terminal would have been left showing: no colour codes, and lines that were written
/// over keep their last text.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut line = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    let _ = chars.by_ref().find(|c| ('\u{40}'..='\u{7e}').contains(c));
                }
                Some(']') => {
                    let mut last = ' ';
                    let _ = chars.by_ref().find(|c| {
                        let ends = *c == '\u{7}' || (last == '\u{1b}' && *c == '\\');
                        last = *c;
                        ends
                    });
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' if chars.peek().is_some() => out.truncate(line),
            '\n' => {
                out.push('\n');
                line = out.len();
            }
            '\u{8}' if out.len() > line => drop(out.pop()),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn view(app: &App, _cx: &mut Cx<App>, id: Id, entry: &Entry, doc: &Document) -> El {
    let count = chrome::count(app, "{count} cell", "{count} cells", doc.cells.len());
    let status = format!("{count} · {} · {}", doc.language, chrome::size(app, entry.size()));
    let page = col()
        .key(format!("document-{id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(chrome::bar(app).child(chrome::status(app, status)))
        .child(chrome::notice(app, "Saved outputs only. Code is never executed."));
    if doc.cells.is_empty() {
        return page.child(chrome::empty(app, "This notebook is empty."));
    }
    let shown = doc.shown.min(doc.cells.len());
    let left = doc.cells.len() - shown;
    // The button is the last row while cells are held back.
    let rows = shown + usize::from(left > 0);
    let list = col()
        .key("cells")
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows,
            220.0,
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| {
                let Some(doc) = state::notebook(app, id) else {
                    return row();
                };
                let inner = match doc.cells.get(index).filter(|_| index < shown) {
                    Some(cell) => draw(app, cell, &doc.language, index),
                    None => more(app, id, left),
                };
                let last = if index + 1 == rows { 24.0 } else { 0.0 };
                let top = if index == 0 { 24.0 } else { 20.0 };
                let place = row().w_full().px(20.0).pt(top).pb(last).justify_center();
                place.child(col().w_full().max_w(WIDTH).shrink().child(inner))
            },
        )
        .virtual_rows_version(shown);
    let scroller = col()
        .key("notebook")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .focusable(true)
        .fill(app.colors.canvas)
        .child(list);
    page.child(scroller)
}

fn more(app: &App, id: Id, left: usize) -> El {
    let label = t(app, "Show more cells ({count} remaining)", &[("count", left.into())]);
    let press = move |app: &mut App, _: &mut Tx| {
        if let Some(doc) = state::notebook_mut(app, id) {
            doc.shown += STEP;
        }
    };
    let button = Button::new(label).key("more").kind(ButtonKind::Outline).size(ButtonSize::Sm);
    row().w_full().justify_center().child(button.on_press(press).build(app))
}

fn draw(app: &App, cell: &Cell, language: &str, index: usize) -> El {
    let c = &app.colors;
    let label = match &cell.body {
        Body::Markdown(_) => "markdown",
        Body::Raw(_) => "raw",
        Body::Code { .. } => language,
    };
    let header = row().w_full().px(12.0).py(6.0).fill(c.surface).child(
        text(format!("{label} · {}", index + 1))
            .font(font::SMALL.features("'tnum' 1"))
            .color(c.text_muted),
    );
    let mono = |words: &str| {
        text(words.to_owned())
            .font(TextStyle::new(12.0, 400.0).lh(18.0).mono())
            .color(c.text_prose)
            .selectable(true)
            .wrap()
            .w_full()
            .shrink()
    };
    let paper = Paper::app(app, 1.0);
    let follow = flow::open_web();
    let blocks = |blocks: &[Block]| {
        let drawn = blocks.iter().map(|block| flow::draw(block, &paper, WIDTH - 34.0, &follow));
        col().w_full().px(16.0).pt(12.0).pb(4.0).children(drawn.collect::<Vec<_>>())
    };
    let body = match &cell.body {
        Body::Markdown(page) => blocks(page),
        Body::Raw(words) => col().w_full().padding(16.0).child(mono(words)),
        Body::Code { text, highlights } => {
            let spans = syntax_theme(app).spans(highlights, 0);
            let code = col().w_full().padding(16.0).child(mono(text).spans(spans));
            col()
                .key(format!("code-{index}"))
                .w_full()
                .max_h(360.0)
                .scroll(ScrollSpec::default())
                .child(code)
        }
    };
    let outputs = cell.outputs.iter().map(|output| {
        let inner = match output {
            Output::Text(words) => col().w_full().padding(16.0).child(mono(words)),
            Output::Page(page) => blocks(page),
            Output::Picture(picture) => {
                let [width, height] = picture.size;
                let shrink = (384.0 / height).min((WIDTH - 34.0) / width).min(1.0);
                let image = row()
                    .w(width * shrink)
                    .max_w_full()
                    .aspect_ratio(width.max(1.0) / height.max(1.0))
                    .pixels(&picture.pixels);
                // Plots are drawn for a white page.
                col().w_full().padding(16.0).items_start().child(image.fill(rune::Color::WHITE))
            }
        };
        inner.border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
    });
    col()
        .w_full()
        .radius(8.0)
        .clip_rounded(8.0)
        .border(1.0, c.hairline)
        .child(header)
        .child(body)
        .children(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_what_the_terminal_would_show() {
        assert_eq!(plain("\u{1b}[0;31mred\u{1b}[0m\r\n10%\r100%\rdone\n"), "red\ndone\n");
        assert_eq!(plain("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}"), "link");
    }

    #[test]
    fn joins_streams_and_picks_the_best_output() {
        let notebook = serde_json::json!({
            "nbformat": 4,
            "metadata": {"kernelspec": {"name": "python3"}},
            "cells": [{"cell_type": "code", "source": ["a = 1\n", "a"], "outputs": [
                {"output_type": "stream", "name": "stdout", "text": "one "},
                {"output_type": "stream", "name": "stdout", "text": ["two\n"]},
                {"output_type": "stream", "name": "stderr", "text": "  "},
                {"output_type": "execute_result", "data": {
                    "text/plain": "table", "text/html": "<table><tr><td>1</table>"
                }},
                {"output_type": "error", "ename": "E", "evalue": "why", "traceback": []}
            ]}]
        });
        let doc = open(notebook.to_string().as_bytes()).unwrap();
        assert_eq!(doc.language, "python");
        let outputs = &doc.cells[0].outputs;
        assert!(matches!(&outputs[0], Output::Text(text) if text == "one two"));
        assert!(matches!(&outputs[1], Output::Page(blocks) if blocks.len() == 1));
        assert!(matches!(&outputs[2], Output::Text(text) if text == "E: why"));
        assert_eq!(outputs.len(), 3);
        assert!(open(b"{\"nbformat\":3,\"cells\":[]}").is_err());
    }
}
