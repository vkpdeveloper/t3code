//! Shares text out over pages.

use super::{Page, Sheet};
use crate::flow::{Block, Table};

pub struct Pages {
    pub sheet: Sheet,
    pub pages: Vec<Page>,
    used: f32,
    /// The file says where its pages ended.
    stored: bool,
}

impl Pages {
    pub fn new(sheet: Sheet, stored: bool) -> Self {
        let mut pages = Self { sheet, pages: vec![Page::default()], used: 0.0, stored };
        pages.begin();
        pages
    }

    fn begin(&mut self) {
        self.used = 0.0;
        self.last().sheet = self.sheet;
    }

    pub fn last(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always a page")
    }

    pub fn is_empty(&self) -> bool {
        self.pages.last().is_none_or(|page| page.blocks.is_empty())
    }

    pub fn turn(&mut self) {
        self.pages.push(Page::default());
        self.begin();
    }

    /// Makes sure `height` more fits, where the file did not say.
    fn fit(&mut self, height: f32) {
        if !self.stored && !self.is_empty() && self.used + height > self.sheet.height() {
            self.turn();
        }
        self.used += height;
    }

    pub fn add(&mut self, block: Block) {
        self.fit(block.height(self.sheet.width()));
        self.last().blocks.push(block);
    }

    pub fn add_table(&mut self, mut table: Table) {
        let width = self.sheet.width();
        for cells in std::mem::take(&mut table.rows) {
            let height = table.height(&cells, width);
            let page = self.pages.len();
            self.fit(height);
            if page != self.pages.len() && !table.rows.is_empty() {
                let next = Table {
                    widths: table.widths.clone(),
                    lines: table.lines,
                    ..Table::sized(vec![])
                };
                let above = std::mem::replace(&mut table, next);
                self.pages[page - 1].blocks.push(Block::Table(above));
            }
            table.rows.push(cells);
        }
        self.last().blocks.push(Block::Table(table));
    }
}
