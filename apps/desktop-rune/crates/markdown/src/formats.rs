//! A table in the formats other apps take, as the web app writes them.

use rune::Align;
use rune_kit::markdown::{Inline, Style, Table};
use unicode_width::UnicodeWidthStr;

use crate::links::{self, Target};

const CELL: &str = "border:1px solid #d0d7de;padding:6px 12px;vertical-align:top";
const HEADER: &str = ";background-color:#f6f8fa;color:#1f2328;font-weight:600";

/// Part of what an author wrote: the reader pads inline code with marks of its own.
pub fn written(inline: &Inline, part: std::ops::Range<usize>) -> String {
    let padded = |at: usize| {
        inline.spans.iter().any(|&(a, b, style)| {
            matches!(style, Style::CodePad) && (a as usize..b as usize).contains(&at)
        })
    };
    let text = inline.text.get(part.clone()).unwrap_or_default();
    text.char_indices().filter(|(at, _)| !padded(part.start + at)).map(|(_, c)| c).collect()
}

/// The words of a cell. Spaces inside code are kept, others fold.
fn words(cell: &Inline) -> String {
    let mut out = String::new();
    for (at, letter) in cell.text.char_indices() {
        let within = |wanted: fn(&Style) -> bool| {
            cell.spans
                .iter()
                .any(|(a, b, style)| wanted(style) && (*a as usize..*b as usize).contains(&at))
        };
        match letter {
            _ if within(|style| matches!(style, Style::CodePad)) => {}
            _ if within(|style| matches!(style, Style::Code)) => out.push(letter),
            _ if !letter.is_whitespace() => out.push(letter),
            _ if out.is_empty() || out.ends_with(' ') => {}
            _ => out.push(' '),
        }
    }
    out.trim_end().to_owned()
}

fn grid(table: &Table) -> Vec<Vec<String>> {
    let width = table.head.len();
    let row = |cells: &Vec<Inline>| {
        let mut row: Vec<String> = cells.iter().map(words).collect();
        row.resize(width, String::new());
        row
    };
    std::iter::once(&table.head).chain(&table.rows).map(row).collect()
}

fn align(table: &Table, column: usize) -> Align {
    table.align.get(column).copied().unwrap_or(Align::Start)
}

/// A cell as it was written, with the app's own destinations left out.
pub fn marked(cell: &Inline) -> String {
    let mut marks: Vec<(usize, bool, String)> = Vec::new();
    for &(start, end, style) in &cell.spans {
        let mark = match style {
            Style::Code => "`",
            Style::Strong => "**",
            Style::Em => "*",
            Style::Strike => "~~",
            _ => continue,
        };
        marks.push((start as usize, true, mark.to_owned()));
        marks.push((end as usize, false, mark.to_owned()));
    }
    for (start, end, href) in &cell.links {
        if let Target::Web(url) = links::target(href)
            && written(cell, *start..*end) != url
        {
            marks.push((*start, true, "[".to_owned()));
            marks.push((*end, false, format!("]({url})")));
        }
    }
    // Marks that close go before ones that open at the same place.
    marks.sort_by_key(|(at, opens, _)| (*at, *opens));
    let mut out = String::new();
    let mut from = 0;
    for (at, _, mark) in marks {
        out.push_str(&written(cell, from..at));
        out.push_str(&mark);
        from = from.max(at);
    }
    out.push_str(&written(cell, from..cell.text.len()));
    out.trim().replace('\n', " ")
}

pub fn markdown(table: &Table) -> String {
    let line = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let row = |cells: &Vec<Inline>| {
        let mut row: Vec<String> =
            cells.iter().map(|cell| marked(cell).replace('|', "\\|")).collect();
        row.resize(table.head.len(), String::new());
        line(row)
    };
    let rule = (0..table.head.len()).map(|column| match align(table, column) {
        Align::Center => ":---:",
        Align::End => "---:",
        _ => "---",
    });
    let rule = line(rule.map(str::to_owned).collect());
    let mut lines = vec![row(&table.head), rule];
    lines.extend(table.rows.iter().map(row));
    lines.join("\n")
}

pub fn csv(table: &Table) -> String {
    let quoted = |cell: &String| {
        let edges = cell.starts_with(' ') || cell.ends_with(' ');
        if edges || cell.contains(['"', ',', '\n', '\r']) {
            format!("\"{}\"", cell.replace('"', "\"\""))
        } else {
            cell.clone()
        }
    };
    let line = |row: &Vec<String>| row.iter().map(quoted).collect::<Vec<_>>().join(",");
    grid(table).iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn html(table: &Table) -> String {
    let line = |cells: &Vec<String>, header: bool| {
        let cells = cells.iter().enumerate().map(|(column, cell)| {
            let (tag, look) = if header { ("th", HEADER) } else { ("td", "") };
            let side = match align(table, column) {
                Align::Center => ";text-align:center",
                Align::End => ";text-align:right",
                _ => "",
            };
            format!("<{tag} style=\"{CELL}{look}{side}\">{}</{tag}>", safe(cell))
        });
        format!("    <tr>{}</tr>", cells.collect::<String>())
    };
    let rows = grid(table);
    let (head, body) = rows.split_first().expect("a table has a header");
    let mut lines = vec![
        "<table dir=\"ltr\" style=\"border-collapse:collapse\">".to_owned(),
        "  <thead>".to_owned(),
        line(head, true),
        "  </thead>".to_owned(),
    ];
    if !body.is_empty() {
        lines.push("  <tbody>".to_owned());
        lines.extend(body.iter().map(|row| line(row, false)));
        lines.push("  </tbody>".to_owned());
    }
    lines.push("</table>".to_owned());
    lines.join("\n")
}

/// Columns lined up with spaces.
pub fn plain(table: &Table) -> String {
    let rows = grid(table);
    let widths: Vec<usize> = (0..table.head.len())
        .map(|column| rows.iter().map(|row| row[column].width()).max().unwrap_or(0))
        .collect();
    let line = |row: &Vec<String>| {
        let cells = row.iter().enumerate().map(|(column, cell)| {
            let gap = widths[column] - cell.width();
            let before = match align(table, column) {
                Align::Center => gap / 2,
                Align::End => gap,
                _ => 0,
            };
            format!("{}{cell}{}", " ".repeat(before), " ".repeat(gap - before))
        });
        cells.collect::<Vec<_>>().join("  ").trim_end().to_owned()
    };
    let mut lines: Vec<String> = rows.iter().map(line).collect();
    lines.insert(1, widths.iter().map(|width| "-".repeat(*width)).collect::<Vec<_>>().join("  "));
    lines.join("\n")
}

/// For apps that show code but no tables: plain text, then HTML.
pub fn chat(table: &Table) -> (String, String) {
    let aligned = plain(table);
    let ticks = aligned.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((ticks + 1).max(3));
    let html = format!("<meta charset=\"utf-8\"><pre>{}</pre>", safe(&aligned));
    (format!("{fence}\n{aligned}\n{fence}"), html)
}

fn safe(cell: &str) -> String {
    let cell = cell.replace('&', "&amp;").replace('<', "&lt;");
    cell.replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune_kit::markdown::{Block, parse};

    fn table(source: &str) -> Table {
        match parse(source).into_iter().next() {
            Some(Block::Table(table)) => table,
            _ => panic!("no table in {source}"),
        }
    }

    #[test]
    fn chat_apps_get_lined_up_columns() {
        let table = table("| Name | Amount |\n| --- | ---: |\n| Ada | 1,200 |\n| 東京 | 5 |\n");
        let (text, html) = chat(&table);
        let aligned = "Name  Amount\n----  ------\nAda    1,200\n東京       5";
        assert_eq!(text, format!("```\n{aligned}\n```"));
        assert_eq!(html, format!("<meta charset=\"utf-8\"><pre>{aligned}</pre>"));
    }

    #[test]
    fn cells_survive_markdown_and_csv() {
        let table = table("| A | B |\n| :-: | --- |\n| **x** `a\\|b` | say \"hi\", ok |\n");
        assert_eq!(
            markdown(&table),
            "| A | B |\n| :---: | --- |\n| **x** `a\\|b` | say \"hi\", ok |"
        );
        assert_eq!(csv(&table), "A,B\nx a|b,\"say \"\"hi\"\", ok\"");
    }
}
