//! Running text: what Word files, books and notebooks are made of once read.

use std::ops::Range;

use rune::{Align, Color};

use crate::office::Chart;
use crate::picture::Picture;

mod markdown;
mod view;

pub use markdown::from_markdown;
pub use view::{Follow, Paper, draw, open_web};

/// How a stretch of words differs from its paragraph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub mono: bool,
    /// Set as inline code, on a faint ground.
    pub code: bool,
    pub shift: Shift,
    pub size: Option<f32>,
    pub ink: Option<Color>,
    pub mark: Option<Color>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    None,
    Up,
    Down,
}

#[derive(Clone, Debug, Default)]
pub struct Words {
    pub text: String,
    pub looks: Vec<(Range<usize>, Look)>,
    pub links: Vec<(Range<usize>, String)>,
}

impl Words {
    pub fn push(&mut self, text: &str, look: &Look, link: Option<&str>) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        match self.looks.last_mut() {
            Some((range, last)) if range.end == start && last == look => range.end = end,
            _ if *look == Look::default() => {}
            _ => self.looks.push((start..end, look.clone())),
        }
        let Some(link) = link else {
            return;
        };
        match self.links.last_mut() {
            Some((range, last)) if range.end == start && last == link => range.end = end,
            _ => self.links.push((start..end, link.to_owned())),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub words: Words,
    pub size: f32,
    /// Of the size.
    pub line: f32,
    pub align: Align,
    pub left: f32,
    pub right: f32,
    /// The first line's, on top of `left`.
    pub indent: f32,
    pub before: f32,
    pub after: f32,
    /// A bullet or number, set in the space left of the words.
    pub marker: Option<String>,
    pub fill: Option<Color>,
    /// 1 to 6 for headings.
    pub heading: u8,
    pub weight: f32,
}

impl Default for Paragraph {
    fn default() -> Self {
        Self {
            words: Words::default(),
            size: 14.0,
            line: 1.5,
            align: Align::Start,
            left: 0.0,
            right: 0.0,
            indent: 0.0,
            before: 0.0,
            after: 8.0,
            marker: None,
            fill: None,
            heading: 0,
            weight: 400.0,
        }
    }
}

pub enum Block {
    Paragraph(Box<Paragraph>),
    Picture { picture: Picture, size: [f32; 2], align: Align },
    Chart { chart: Box<Chart>, size: [f32; 2], align: Align },
    Code { text: String, left: f32 },
    Table(Table),
    Quote(Vec<Block>),
    Rule,
}

impl Block {
    /// About how tall this is set `width` wide, for sharing text out over pages.
    pub fn height(&self, width: f32) -> f32 {
        match self {
            Self::Paragraph(paragraph) => {
                let room = (width - paragraph.left - paragraph.right).max(20.0);
                let letters = room / (paragraph.size * 0.5);
                let lines = paragraph.words.text.split('\n');
                let lines =
                    lines.map(|line| (line.chars().count() as f32 / letters).ceil().max(1.0));
                let height = lines.sum::<f32>() * paragraph.size * paragraph.line;
                height + paragraph.before + paragraph.after
            }
            Self::Picture { size, .. } | Self::Chart { size, .. } => {
                size[1] * (width / size[0].max(1.0)).min(1.0) + 8.0
            }
            Self::Code { text, .. } => text.lines().count() as f32 * 18.0 + 30.0,
            Self::Table(table) => table.rows.iter().map(|row| table.height(row, width)).sum(),
            Self::Quote(blocks) => blocks.iter().map(|block| block.height(width - 16.0)).sum(),
            Self::Rule => 21.0,
        }
    }
}

pub struct Table {
    /// Shares of the width.
    pub widths: Vec<f32>,
    pub rows: Vec<Vec<TableCell>>,
    /// The least each row may be, where a file says.
    pub heights: Vec<f32>,
    pub lines: bool,
}

#[derive(Default)]
pub struct TableCell {
    pub blocks: Vec<Block>,
    pub cols: usize,
    /// Belongs to the cell above it.
    pub joined: bool,
    pub fill: Option<Color>,
}

impl Table {
    pub fn height(&self, row: &[TableCell], width: f32) -> f32 {
        let total = self.widths.iter().sum::<f32>().max(0.001);
        let mut at = 0;
        let cells = row.iter().map(|cell| {
            let end = (at + cell.cols.max(1)).min(self.widths.len());
            let share: f32 = self.widths[at.min(end)..end].iter().sum();
            at = end;
            let inner = (width * share / total - 14.0).max(8.0);
            cell.blocks.iter().map(|block| block.height(inner)).sum::<f32>() + 8.0
        });
        cells.fold(0.0, f32::max)
    }

    /// Shares out the width by how much each column has to say.
    pub fn sized(rows: Vec<Vec<TableCell>>) -> Self {
        let mut widths: Vec<f32> = Vec::new();
        for row in &rows {
            let mut col = 0;
            for cell in row {
                let cols = cell.cols.max(1);
                widths.resize(widths.len().max(col + cols), 4.0);
                let share = letters(&cell.blocks) as f32 / cols as f32;
                for width in &mut widths[col..col + cols] {
                    *width = width.max(share.min(40.0));
                }
                col += cols;
            }
        }
        Self { widths, rows, heights: Vec::new(), lines: true }
    }
}

/// The longest paragraph's length.
fn letters(blocks: &[Block]) -> usize {
    let longest = blocks.iter().map(|block| match block {
        Block::Paragraph(paragraph) => paragraph.words.text.chars().count(),
        Block::Code { text, .. } => {
            text.lines().map(|line| line.chars().count()).max().unwrap_or(0)
        }
        Block::Quote(blocks) => letters(blocks),
        Block::Picture { size, .. } | Block::Chart { size, .. } => (size[0] / 7.0) as usize,
        Block::Table(_) => 40,
        Block::Rule => 0,
    });
    longest.max().unwrap_or(0)
}

/// Text size for headings, from the body's.
pub fn heading_size(level: u8, body: f32) -> f32 {
    body * match level {
        1 => 1.7,
        2 => 1.4,
        3 => 1.2,
        _ => 1.05,
    }
}
