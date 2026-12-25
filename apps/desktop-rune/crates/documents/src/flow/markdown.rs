use rune::Align;
use rune_kit::markdown::{self, Block as Source, Inline, Style};

use super::{Block, Look, Paragraph, Table, TableCell, Words, heading_size};
use crate::picture::Picture;

const STEP: f32 = 22.0;

/// Markdown as blocks. `picture` finds an image the file itself holds.
pub fn from_markdown(source: &str, picture: &mut dyn FnMut(&str) -> Option<Picture>) -> Vec<Block> {
    let mut blocks = Vec::new();
    push(&markdown::parse(source), 0.0, picture, &mut blocks);
    blocks
}

fn push(
    source: &[Source],
    left: f32,
    picture: &mut dyn FnMut(&str) -> Option<Picture>,
    blocks: &mut Vec<Block>,
) {
    for block in source {
        let paragraph =
            |inline: &Inline| Paragraph { words: words(inline), left, ..Default::default() };
        let block = match block {
            Source::Para(inline) => Block::Paragraph(Box::new(paragraph(inline))),
            Source::Heading(level, inline) => {
                let mut heading = paragraph(inline);
                heading.heading = *level;
                heading.weight = 600.0;
                heading.size = heading_size(*level, heading.size);
                heading.line = 1.3;
                heading.before = if blocks.is_empty() { 0.0 } else { 10.0 };
                Block::Paragraph(Box::new(heading))
            }
            Source::Code(text) | Source::Diff(text) | Source::Mermaid(text) => {
                Block::Code { text: text.clone(), left }
            }
            Source::List { start, items } => {
                for (index, item) in items.iter().enumerate() {
                    let marker = match start {
                        Some(start) => format!("{}.", start + index as u64),
                        None => "•".to_owned(),
                    };
                    let first = blocks.len();
                    push(item, left + STEP, picture, blocks);
                    if let Some(Block::Paragraph(paragraph)) = blocks.get_mut(first) {
                        paragraph.marker.get_or_insert(marker);
                        paragraph.after = 4.0;
                    }
                }
                continue;
            }
            Source::Quote(inner) => {
                let mut quoted = Vec::new();
                push(inner, 0.0, picture, &mut quoted);
                Block::Quote(quoted)
            }
            Source::Rule => Block::Rule,
            Source::Table(table) => Block::Table(from_table(table)),
            Source::Image { src, alt, .. } => match picture(src) {
                Some(picture) => {
                    Block::Picture { size: picture.size, picture, align: Align::Start }
                }
                None if alt.trim().is_empty() => continue,
                None => {
                    let mut words = Words::default();
                    words.push(alt, &Look { italic: true, ..Look::default() }, None);
                    Block::Paragraph(Box::new(Paragraph { words, left, ..Default::default() }))
                }
            },
        };
        blocks.push(block);
    }
}

fn from_table(table: &markdown::Table) -> Table {
    let row = |inlines: &[Inline], head: bool| {
        let cell = |(col, inline): (usize, &Inline)| {
            let mut words = words(inline);
            if head {
                let whole = 0..words.text.len();
                words.looks.push((whole, Look { bold: true, ..Look::default() }));
            }
            let align = table.align.get(col).copied().unwrap_or_default();
            let paragraph =
                Paragraph { words, align, size: 13.0, after: 0.0, ..Default::default() };
            let blocks = vec![Block::Paragraph(Box::new(paragraph))];
            TableCell { blocks, cols: 1, ..Default::default() }
        };
        inlines.iter().enumerate().map(cell).collect()
    };
    let head = std::iter::once(row(&table.head, true));
    Table::sized(head.chain(table.rows.iter().map(|cells| row(cells, false))).collect())
}

fn words(inline: &Inline) -> Words {
    let looks = inline.spans.iter().filter_map(|(start, end, style)| {
        let mut look = Look::default();
        match style {
            Style::Code => (look.mono, look.code) = (true, true),
            Style::Strong => look.bold = true,
            Style::Em => look.italic = true,
            Style::Strike => look.strike = true,
            Style::Math => look.mono = true,
            Style::CodePad | Style::Link => return None,
        }
        Some((*start as usize..*end as usize, look))
    });
    let links = inline.links.iter().map(|(start, end, address)| (*start..*end, address.clone()));
    Words { text: inline.text.clone(), looks: looks.collect(), links: links.collect() }
}
