//! A message as plain text, for the clipboard.

use rune_kit::markdown::{Block, Inline, parse};

use crate::document::{Doc, Part};
use crate::formats;
use crate::inline::Rules;

/// The words of `markdown` without its marks: links keep their text, lists their bullets, code
/// and diagrams their source, and tables their columns.
pub fn plain_text(markdown: &str) -> String {
    let mut doc = Doc::default();
    let rules = Rules { math: false, files: false, root: None, folder: None, threads: &|_| None };
    doc.update(markdown, false, &rules, 0);
    let mut out = Vec::new();
    parts(&doc.parts, &mut out);
    for (number, name) in (1..).zip(&doc.found.notes) {
        if let Some((_, note)) = doc.notes.iter().find(|(note, _)| note == name) {
            out.push(format!("{number}. {}", blocks(parse(note.as_str()))));
        }
    }
    out.join("\n\n")
}

fn parts(parts_of: &[Part], out: &mut Vec<String>) {
    for part in parts_of {
        match part {
            Part::Text(piece) => out.push(blocks(parse(piece.text.as_str()))),
            Part::Details(details) => {
                out.push(blocks(parse(details.summary.as_str())));
                parts(&details.body, out);
            }
            Part::Alert(alert) => parts(&alert.body, out),
        }
    }
    out.retain(|text| !text.is_empty());
}

fn blocks(all: Vec<Block>) -> String {
    all.into_iter().map(block).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n")
}

fn words(inline: &Inline) -> String {
    formats::written(inline, 0..inline.text.len()).trim().to_owned()
}

fn block(block: Block) -> String {
    match block {
        Block::Para(inline) | Block::Heading(_, inline) => words(&inline),
        Block::Code(code) | Block::Diff(code) | Block::Mermaid(code) => code.trim_end().to_owned(),
        Block::List { start, items } => {
            let mark = |index: usize| match start {
                Some(first) => format!("{}. ", first as usize + index),
                None => "- ".to_owned(),
            };
            let item = |(index, item): (usize, Vec<Block>)| {
                let mark = mark(index);
                let inner = item.into_iter().map(self::block).collect::<Vec<_>>().join("\n");
                format!("{mark}{}", inner.replace('\n', &format!("\n{}", " ".repeat(mark.len()))))
            };
            items.into_iter().enumerate().map(item).collect::<Vec<_>>().join("\n")
        }
        Block::Quote(inner) => blocks(inner),
        Block::Rule => "---".to_owned(),
        Block::Table(table) => formats::plain(&table),
        Block::Image { alt, .. } => alt,
    }
}

#[cfg(test)]
mod tests {
    use super::plain_text;

    #[test]
    fn marks_go_and_structure_stays() {
        let source = "# Title\n\nSee [docs](https://a.dev) and `src/main.rs:4`, **now**.\n\n\
                      - one\n  - two\n- three\n\n```rs\nlet a = 1;\n```\n\n| a | b |\n|---|--:|\n| 1 | 22 |\n";
        let expected = "Title\n\nSee docs and src/main.rs:4, now.\n\n- one\n  - two\n- three\n\n\
                        let a = 1;\n\na   b\n-  --\n1  22";
        assert_eq!(plain_text(source), expected);
    }
}
