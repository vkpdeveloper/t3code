//! The part of a file a read returned, without the line numbers and notes tools wrap it in.

use serde_json::Value;
use t3_store::{Item, ItemBody, Status};

use crate::output::blocks_text;
use crate::paths;

const MOST_LINES: usize = 2000;

#[derive(Debug, PartialEq)]
pub struct Excerpt {
    pub path: String,
    /// The number of the first line. None when the whole file was read.
    pub first: Option<u64>,
    pub lines: Vec<String>,
    /// What the tool said about the rest of the file.
    pub note: Option<String>,
}

pub fn of(item: &Item) -> Option<Excerpt> {
    let ItemBody::DynamicTool(body) = &item.body else { return None };
    if item.status != Status::Completed || body.output_omitted {
        return None;
    }
    read(body.tool_name.as_deref(), &body.input, body.output.as_ref()?)
}

fn read(tool: Option<&str>, input: &Value, output: &Value) -> Option<Excerpt> {
    let named = paths::in_tool_input(input);
    let path = match named.as_slice() {
        [path] => Some(path.clone()),
        _ => None,
    };
    let number = |key: &str| input[key].as_u64().filter(|number| *number > 0);
    let start =
        ["offset", "startLine", "start_line", "line"].into_iter().find_map(number).unwrap_or(1);
    let bounded = start > 1
        || ["limit", "endLine", "end_line", "line_count"]
            .into_iter()
            .any(|key| number(key).is_some());

    // Grok and Claude send the file apart from the words about it.
    let grok = &output["FileContent"];
    if let (Some(path), Some(content)) =
        (grok["absolute_path"].as_str(), grok["raw_output"].as_str())
    {
        let first = grok["offset"].as_u64().filter(|n| *n > 0).unwrap_or(start);
        let returned = content.split('\n').count() as u64;
        let partial = match grok["total_lines"].as_u64() {
            _ if first > 1 => true,
            Some(total) => returned < total,
            None => bounded,
        };
        return excerpt(path.to_owned(), content, partial.then_some(first), None);
    }
    let file = &output["file"];
    if let (Some(path), Some(content)) = (file["filePath"].as_str(), file["content"].as_str()) {
        let first = file["startLine"].as_u64().filter(|n| *n > 0)?;
        let partial = match (file["numLines"].as_u64(), file["totalLines"].as_u64()) {
            _ if first > 1 => true,
            (Some(count), Some(total)) => count < total,
            _ => bounded,
        };
        return excerpt(path.to_owned(), content, partial.then_some(first), None);
    }
    if output["totalLines"].is_number() && output["fileSize"].is_number() {
        return excerpt(path?, output["content"].as_str()?, None, None);
    }

    let raw = match output["message"].as_str() {
        Some(message) => message.to_owned(),
        None => blocks_text(output, 0)?,
    };
    if let Some(rest) = raw.strip_prefix("<file name=\"") {
        let (name, rest) = rest.split_once('"')?;
        let (_, rest) = rest.split_once("<content>\n")?;
        let (content, _) = rest.rsplit_once("\n</content>")?;
        let path = path.unwrap_or_else(|| name.to_owned());
        return excerpt(path, content, bounded.then_some(start), None);
    }
    if let Some(rest) = raw.strip_prefix("Read file ") {
        let (header, content) = rest.split_once('\n')?;
        let (name, range) = header.rsplit_once(", lines ")?;
        let first = range.split_once('-')?.0.parse().ok()?;
        let content = without_numbers(content, first)?;
        return excerpt(name.to_owned(), &content, (first > 1 || bounded).then_some(first), None);
    }
    if let Some(rest) = raw.strip_prefix("<path>") {
        let (name, rest) = rest.split_once("</path>")?;
        let body = rest.trim_start().strip_prefix("<content>")?.trim_start_matches(['\r', '\n']);
        let closed = body.trim_end().strip_suffix("</content>");
        let is_whole = closed.is_some();
        let (content, note) = without_note(closed.unwrap_or(body));
        let first = first_number(content).unwrap_or(start);
        let content = without_numbers(content, first).unwrap_or_else(|| content.to_owned());
        let partial = first > 1 || !is_whole || note.is_some();
        let path = path.unwrap_or_else(|| name.to_owned());
        return excerpt(path, &content, partial.then_some(first), note);
    }

    let path = path?;
    let (content, note) = without_note(&raw);
    let numbered = note.is_some()
        || raw.len() != content.len()
        || tool == Some("Read") && input["file_path"].is_string()
        || ["Path", "AbsolutePath", "absolute_path"].iter().any(|key| input[*key].is_string());
    let first = first_number(content).filter(|_| numbered);
    let code = first.and_then(|first| without_numbers(content, first));
    let first = first.filter(|_| code.is_some()).unwrap_or(start);
    let partial = first > 1 || note.is_some() || bounded;
    excerpt(path, code.as_deref().unwrap_or(content), partial.then_some(first), note)
}

fn excerpt(
    path: String,
    content: &str,
    first: Option<u64>,
    note: Option<String>,
) -> Option<Excerpt> {
    let content = content.strip_suffix('\n').unwrap_or(content);
    let lines: Vec<_> = content
        .split('\n')
        .take(MOST_LINES + 1)
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
        .collect();
    (lines.len() <= MOST_LINES).then_some(Excerpt { path, first, lines, note })
}

/// Splits off "Showing lines 1-50 of 90." and its like. An end-of-file note says nothing, so it
/// only goes.
fn without_note(text: &str) -> (&str, Option<String>) {
    let trimmed = text.trim_end();
    let Some((content, last)) = trimmed.rsplit_once('\n') else { return (text, None) };
    let content = content.strip_suffix('\r').unwrap_or(content);
    if last.starts_with("(End of file - total ") {
        return (content.trim_end_matches(['\r', '\n']), None);
    }
    let inside = last.trim_matches(['[', ']', '(', ')']);
    let tells = inside.contains("Use offset=") && inside.ends_with("to continue.")
        || last.starts_with("... [showing ");
    match tells {
        true => (content.trim_end_matches(['\r', '\n']), Some(last.to_owned())),
        false => (text, None),
    }
}

/// `   12\tcode`, `   12→code` or `12: code`.
fn numbered(line: &str) -> Option<(u64, &str)> {
    let line = line.trim_start_matches(' ');
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let number = line[..digits].parse().ok()?;
    let rest = &line[digits..];
    let code = rest.strip_prefix('\t').or_else(|| rest.strip_prefix('→')).or_else(|| {
        let code = rest.strip_prefix(':')?;
        Some(code.strip_prefix(' ').unwrap_or(code))
    })?;
    Some((number, code))
}

fn first_number(text: &str) -> Option<u64> {
    Some(numbered(text.lines().next()?)?.0)
}

/// None unless every line has the number it should.
fn without_numbers(text: &str, first: u64) -> Option<String> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let lines: Option<Vec<_>> = text
        .split('\n')
        .zip(first..)
        .map(|(line, expected)| {
            numbered(line).filter(|(number, _)| *number == expected).map(|(_, code)| code)
        })
        .collect();
    Some(lines?.join("\n"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn line_numbers_leave_the_code() {
        let input = json!({ "file_path": "/a.rs", "offset": 9, "limit": 2 });
        let output = json!("     9\tfn a() {\n    10\t}\n");
        let read = read(Some("Read"), &input, &output).unwrap();
        assert_eq!(
            (read.first, read.lines.as_slice()),
            (Some(9), &["fn a() {".into(), "}".into()][..])
        );
    }

    #[test]
    fn code_that_merely_starts_with_digits_is_left_alone() {
        let input = json!({ "file_path": "/a.txt" });
        let output = json!("1\tone\n7\tseven");
        let read = read(Some("Read"), &input, &output).unwrap();
        assert_eq!(read.lines, ["1\tone", "7\tseven"]);
        assert_eq!(read.first, None);
    }

    #[test]
    fn notes_about_the_rest_are_kept_apart() {
        let input = json!({ "path": "/a.txt" });
        let output =
            json!("1: one\n2: two\n\n(Showing lines 1-2 of 90. Use offset=3 to continue.)");
        let read_out = read(Some("read"), &input, &output).unwrap();
        assert_eq!(read_out.lines, ["one", "two"]);
        assert!(read_out.note.unwrap().contains("1-2 of 90"));
        let whole = json!("1: one\n\n(End of file - total 1 lines)");
        let whole = read(Some("read"), &input, &whole).unwrap();
        assert_eq!((whole.lines, whole.first, whole.note), (vec!["one".into()], None, None));
    }

    #[test]
    fn a_structured_read_knows_where_it_starts() {
        let file = json!({ "filePath": "/a.rs", "content": "x\ny", "startLine": 1, "numLines": 2,
            "totalLines": 2 });
        let read = read(None, &json!({}), &json!({ "type": "text", "file": file })).unwrap();
        assert_eq!((read.first, read.lines.len()), (None, 2));
    }
}
