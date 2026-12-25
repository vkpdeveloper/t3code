//! What an open row shows, worked out once when it opens or its item changes.

use std::rc::Rc;

use rune_kit::AnsiLog;
use rune_kit::syntax::lang_for_path;
use t3_store::{Item, ItemBody};

use crate::output::{self, Argument};
use crate::patch::{self, Edit};
use crate::read_excerpt;

pub enum Content {
    /// Drawn straight from the item.
    Plain,
    Command(AnsiLog),
    Edit(Edit),
    Read {
        path: String,
        code: Code,
        is_part: bool,
        note: Option<String>,
    },
    Tool {
        arguments: Vec<Argument>,
        output: Option<Code>,
    },
}

/// Text to show in a fixed-width font, a part at a time.
#[derive(Clone)]
pub struct Code {
    pub text: Rc<str>,
    pub language: Option<Rc<str>>,
    /// The first line's number, when lines are numbered.
    pub first: Option<u64>,
    /// Where each line ends.
    ends: Rc<[usize]>,
}

impl Code {
    pub fn new(text: String, language: Option<&str>, first: Option<u64>) -> Self {
        let trimmed = text.trim_end_matches(['\n', '\r']);
        let mut ends: Vec<_> = trimmed.match_indices('\n').map(|(at, _)| at).collect();
        ends.push(trimmed.len());
        Self { text: text.into(), language: language.map(Into::into), first, ends: ends.into() }
    }

    pub fn line_count(&self) -> usize {
        self.ends.len()
    }

    pub fn head(&self, lines: usize) -> &str {
        &self.text[..self.ends[lines.clamp(1, self.ends.len()) - 1]]
    }
}

impl Content {
    /// The server leaves an edit's text out of the thread and sends it when asked.
    pub fn lacks_diff(&self) -> bool {
        matches!(self, Self::Edit(edit) if edit.diff.is_empty() && edit.words.is_none())
    }

    pub fn of(item: &Item) -> Self {
        match &item.body {
            ItemBody::CommandExecution(body) => {
                let mut log = AnsiLog::new();
                log.set_overwrite_cr(true);
                if let Some(output) = body.output.as_deref().filter(|text| !text.trim().is_empty())
                {
                    log.push(output.trim_end());
                    log.finish();
                }
                Self::Command(log)
            }
            ItemBody::FileChange(body) => Self::Edit(patch::of(item, body)),
            ItemBody::DynamicTool(body) => {
                if let Some(read) = read_excerpt::of(item) {
                    let language = lang_for_path(&read.path);
                    let code =
                        Code::new(read.lines.join("\n"), language, Some(read.first.unwrap_or(1)));
                    let is_part = read.first.is_some();
                    return Self::Read { path: read.path, code, is_part, note: read.note };
                }
                let text = body.output.as_ref().and_then(output::value_text);
                Self::Tool {
                    arguments: output::tool_arguments(body.tool_name.as_deref(), &body.input),
                    output: text.map(|text| {
                        let language = output::is_json(&text).then_some("json");
                        Code::new(text, language, None)
                    }),
                }
            }
            _ => Self::Plain,
        }
    }
}
