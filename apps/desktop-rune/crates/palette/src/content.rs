//! Text inside the files of the open project.

use std::ops::Range;

use rune::Tx;
use serde::Deserialize;
use serde_json::json;
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;

use crate::item::{Line, Row};
use crate::state::{edited, palette, palette_mut, place, refresh, settled};

const TYPING_PAUSE: u64 = 120;
const LIMIT: usize = 500;
/// How much of a line comes before its first match when the line is long.
const LEAD: usize = 32;
const LONGEST: usize = 240;

#[derive(Clone, Copy, PartialEq)]
pub enum Toggle {
    Case,
    Word,
    Regex,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Asked {
    environment: EnvironmentId,
    folder: String,
    text: String,
    case: bool,
    word: bool,
    regex: bool,
}

/// The switches stay as they were for as long as the window is open.
#[derive(Default)]
pub struct Content {
    case: bool,
    word: bool,
    regex: bool,
    of: Option<Asked>,
    rows: Vec<Row>,
    matches: usize,
    files: usize,
    truncated: bool,
    bad_regex: bool,
    waiting: bool,
    error: Option<String>,
}

impl Content {
    pub fn is_on(&self, toggle: Toggle) -> bool {
        match toggle {
            Toggle::Case => self.case,
            Toggle::Word => self.word,
            Toggle::Regex => self.regex,
        }
    }

    pub fn stop(&mut self) {
        self.waiting = false;
    }

    fn forget(&mut self) {
        self.rows.clear();
        (self.matches, self.files) = (0, 0);
        (self.truncated, self.bad_regex, self.waiting) = (false, false, false);
        (self.of, self.error) = (None, None);
    }
}

pub fn toggle(app: &mut App, tx: &mut Tx, toggle: Toggle) {
    let content = &mut palette_mut(app).content;
    let on = match toggle {
        Toggle::Case => &mut content.case,
        Toggle::Word => &mut content.word,
        Toggle::Regex => &mut content.regex,
    };
    *on = !*on;
    edited(app, tx);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    matches: Vec<Match>,
    truncated: bool,
    regex_fallback_error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Match {
    path: String,
    line_number: u32,
    line_content: String,
    match_ranges: Vec<Units>,
}

/// Counted the way JavaScript counts text.
#[derive(Deserialize)]
struct Units {
    start: usize,
    end: usize,
}

/// Looks for what is typed. Rows stay until the answer is here.
pub fn ask(app: &mut App) {
    let text = palette(app).typed().to_owned();
    let place = place(app);
    let content = &mut palette_mut(app).content;
    let Some(place) = place.filter(|_| !text.trim().is_empty()) else {
        return content.forget();
    };
    let asked = Asked {
        environment: place.environment.clone(),
        folder: place.folder,
        text,
        case: content.case,
        word: content.word,
        regex: content.regex,
    };
    if content
        .of
        .as_ref()
        .is_some_and(|of| of.environment != asked.environment || of.folder != asked.folder)
    {
        content.forget();
    }
    content.waiting = content.of.as_ref() != Some(&asked);
    if !content.waiting {
        return;
    }
    settled(app, TYPING_PAUSE, move |app, _| {
        let turn = palette(app).turn;
        let input = json!({
            "cwd": asked.folder,
            "query": asked.text,
            "limit": LIMIT,
            "caseSensitive": asked.case,
            "wholeWord": asked.word,
            "useRegex": asked.regex,
        });
        app.call(&place.environment, "projects.searchContents", input, move |app, _, answer| {
            if palette(app).turn != turn {
                return;
            }
            let content = &mut palette_mut(app).content;
            content.forget();
            let found = answer.map_err(|error| error.to_string()).and_then(|value| {
                serde_json::from_value::<Found>(value).map_err(|error| error.to_string())
            });
            match found {
                Ok(found) => take(content, found, asked),
                Err(why) => content.error = Some(why),
            }
            refresh(app, true);
        });
    });
}

fn take(content: &mut Content, found: Found, asked: Asked) {
    content.matches = found.matches.len();
    content.truncated = found.truncated;
    content.bad_regex = found.regex_fallback_error.is_some();
    // The header of the file being read, whose count is filled in as its lines go by.
    let mut header = 0;
    for (i, it) in found.matches.into_iter().enumerate() {
        let same =
            matches!(content.rows.get(header), Some(Row::File { path, .. }) if *path == it.path);
        if !same {
            header = content.rows.len();
            content.files += 1;
            content.rows.push(Row::File { path: it.path.clone(), count: 0 });
        }
        if let Row::File { count, .. } = &mut content.rows[header] {
            *count += 1;
        }
        let (text, marks) = shown(&it.line_content, &it.match_ranges);
        let key = format!("{}:{}:{i}", it.path, it.line_number);
        let line = Line { key, path: it.path, number: it.line_number, text, marks };
        content.rows.push(Row::Line(line));
    }
    content.of = Some(asked);
}

/// The part of a line worth drawing: without its indent, and near the first match if it is long.
fn shown(line: &str, ranges: &[Units]) -> (String, Vec<Range<usize>>) {
    let mut bytes: Vec<usize> = Vec::with_capacity(line.len() + 1);
    for (at, c) in line.char_indices() {
        bytes.extend(std::iter::repeat_n(at, c.len_utf16()));
    }
    bytes.push(line.len());
    let byte = |unit: usize| bytes.get(unit).copied().unwrap_or(line.len());
    let marks: Vec<Range<usize>> = ranges.iter().map(|it| byte(it.start)..byte(it.end)).collect();

    let indent = line.len() - line.trim_start().len();
    let first = marks.first().map_or(indent, |mark| mark.start);
    let back = |from: usize, count: usize| {
        line[..from].char_indices().rev().nth(count).map_or(0, |(at, _)| at)
    };
    let cut = if first > indent + LONGEST / 2 { back(first, LEAD) } else { indent.min(first) };
    let end =
        line[cut..].char_indices().nth(LONGEST).map_or(line.trim_end().len(), |(at, _)| cut + at);
    let end = end.max(cut);
    let lead = if cut > indent { "…" } else { "" };
    let text = format!("{lead}{}", &line[cut..end]);
    let within = |mark: &Range<usize>| {
        let mark = mark.start.max(cut)..mark.end.min(end);
        (mark.start < mark.end).then(|| mark.start - cut + lead.len()..mark.end - cut + lead.len())
    };
    (text, marks.iter().filter_map(within).collect())
}

pub fn rows(app: &App) -> Vec<Row> {
    palette(app).content.rows.clone()
}

pub fn open(app: &mut App, tx: &mut Tx, line: &Line) {
    let Some(place) = place(app) else { return };
    let panel = Panel::File { path: line.path.clone(), line: Some(line.number) };
    app.emit(tx, OpenPanel { thread: place.thread, panel });
}

/// The line above the results.
pub fn status(app: &App) -> Option<String> {
    let content = &palette(app).content;
    if content.waiting {
        // An empty list says so itself.
        if content.rows.is_empty() {
            return None;
        }
        return Some(t(app, "Searching…", &[]));
    }
    if content.bad_regex {
        return Some(t(app, "Invalid regular expression", &[]));
    }
    if content.matches == 0 {
        return None;
    }
    let more = if content.truncated { "+" } else { "" };
    let (results, files) = (format!("{}{more}", content.matches), content.files.to_string());
    let text = match (content.matches, content.files) {
        (1, _) => "1 result in 1 file",
        (_, 1) => "{results} results in 1 file",
        _ => "{results} results in {files} files",
    };
    Some(t(app, text, &[("results", (&results).into()), ("files", (&files).into())]))
}

pub fn empty(app: &App) -> String {
    let content = &palette(app).content;
    let text = match &content.error {
        _ if place(app).is_none() => "Open a project to search its files.",
        _ if palette(app).typed().trim().is_empty() => "Type to search across your project.",
        _ if content.waiting => "Searching…",
        Some(why) => return why.clone(),
        None => "No results found.",
    };
    t(app, text, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_follow_the_text_after_the_indent_and_past_emoji() {
        let (text, marks) = shown("    // 🦀 crab crab", &[Units { start: 10, end: 14 }]);
        assert_eq!(text, "// 🦀 crab crab");
        assert_eq!(&text[marks[0].clone()], "crab");
    }

    #[test]
    fn a_long_line_is_cut_close_to_its_match() {
        let line = format!("{}needle{}", "é".repeat(600), "x".repeat(600));
        let (text, marks) = shown(&line, &[Units { start: 600, end: 606 }]);
        assert!(text.starts_with('…') && text.chars().count() <= LONGEST + 1);
        assert_eq!(&text[marks[0].clone()], "needle");
    }
}
