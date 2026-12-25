//! One terminal's screen and history. Output is parsed off the UI thread, which only reads the
//! cells it is about to draw.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use serde_json::Value;

use crate::palette::Theme;
use crate::sequence::Cut;

const SCROLLBACK: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Size {
    pub const DEFAULT: Self = Self { cols: 80, rows: 24 };

    fn smaller(self, other: Option<Self>) -> Self {
        let other = other.unwrap_or(self);
        Self { cols: self.cols.min(other.cols), rows: self.rows.min(other.rows) }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Event>>>);

impl EventListener for Outbox {
    fn send_event(&self, event: Event) {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(event);
    }
}

/// What output asked for besides changing the screen.
#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    /// The emulator's answers to the program's questions.
    pub reply: String,
    pub bell: bool,
    pub copy: Option<String>,
}

pub struct Engine {
    pub term: Term<Outbox>,
    pub theme: Theme,
    /// Device pixels per cell, for programs that ask.
    pub cell: (u16, u16),
    pub title: Option<String>,
    parser: Processor,
    outbox: Outbox,
    cut: Cut,
    /// What this window has room for, and the smallest grid of everyone watching.
    room: Size,
    shared: Option<Size>,
    /// Where to resume after a lost connection.
    generation: Option<String>,
    sequence: Option<u64>,
}

fn new_term(size: Size, outbox: &Outbox) -> Term<Outbox> {
    let config =
        Config { scrolling_history: SCROLLBACK, kitty_keyboard: true, ..Config::default() };
    Term::new(config, &size, outbox.clone())
}

impl Engine {
    pub fn new(theme: Theme) -> Self {
        let outbox = Outbox::default();
        Self {
            term: new_term(Size::DEFAULT, &outbox),
            theme,
            cell: (8, 16),
            title: None,
            parser: Processor::new(),
            outbox,
            cut: Cut::Ground,
            room: Size::DEFAULT,
            shared: None,
            generation: None,
            sequence: None,
        }
    }

    pub fn size(&self) -> Size {
        Size { cols: self.term.columns(), rows: self.term.screen_lines() }
    }

    pub fn room(&self) -> Size {
        self.room
    }

    pub fn fit(&mut self, room: Size) {
        self.room = Size { cols: room.cols.clamp(2, 1000), rows: room.rows.clamp(1, 500) };
        self.term.resize(self.room.smaller(self.shared));
    }

    /// Follows the grid the server settled on, from a snapshot or an activity event.
    pub fn share(&mut self, event: &Value) {
        let side = |key: &str| event.get(key).and_then(Value::as_u64).map(|n| n as usize);
        if let (Some(cols @ 2..), Some(rows @ 1..)) = (side("cols"), side("rows")) {
            self.shared = Some(Size { cols, rows });
            self.term.resize(self.room.smaller(self.shared));
        }
    }

    pub fn cursor(&self) -> Option<(&str, u64)> {
        Some((self.generation.as_deref()?, self.sequence?))
    }

    /// Returns the history still to be printed. A full snapshot starts over; an incremental one
    /// carries on.
    pub fn begin<'a>(&mut self, snapshot: &'a Value) -> &'a str {
        let text = |key: &str| snapshot.get(key).and_then(Value::as_str);
        let sequence = snapshot.get("sequence").and_then(Value::as_u64);
        let history = text("history").unwrap_or_default();
        let continues = snapshot.get("incremental").and_then(Value::as_bool) == Some(true)
            && text("sessionGeneration").is_some()
            && text("sessionGeneration") == self.generation.as_deref();
        self.share(snapshot);
        if continues {
            let known = sequence.is_some() && sequence <= self.sequence;
            self.sequence = sequence.max(self.sequence);
            return if known { "" } else { history };
        }
        self.reset();
        self.generation = text("sessionGeneration").map(str::to_owned);
        self.sequence = sequence;
        let state = snapshot.get("historySequenceState").and_then(Value::as_u64);
        self.cut = Cut::from_wire(state.unwrap_or(0));
        history
    }

    pub fn reset(&mut self) {
        self.term = new_term(self.room.smaller(self.shared), &self.outbox);
        self.parser = Processor::new();
        self.cut = Cut::Ground;
        self.generation = None;
        self.sequence = None;
    }

    /// Whether output with this number is new.
    pub fn accept(&mut self, sequence: Option<u64>) -> bool {
        let Some(sequence) = sequence else { return true };
        if self.sequence.is_some_and(|last| sequence <= last) {
            return false;
        }
        self.sequence = Some(sequence);
        true
    }

    /// Output that continues a history cut inside a control sequence.
    pub fn uncut<'a>(&mut self, data: &'a str) -> std::borrow::Cow<'a, str> {
        if self.cut == Cut::Ground { data.into() } else { self.cut.skip(data) }
    }

    pub fn advance(&mut self, bytes: &[u8]) -> Effects {
        let selected = self.selected_tail();
        self.parser.advance(&mut self.term, bytes);
        self.settle(selected)
    }

    /// When a program holds back drawing (a synchronized update) and never says it is done.
    pub fn held_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn release(&mut self) -> Effects {
        let selected = self.selected_tail();
        self.parser.stop_sync(&mut self.term);
        self.settle(selected)
    }

    fn settle(&mut self, selected: Option<String>) -> Effects {
        if selected.is_some() && selected != self.selected_tail() {
            self.term.selection = None;
        }
        let events = {
            let mut outbox = self.outbox.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if outbox.is_empty() {
                return Effects::default();
            }
            std::mem::take(&mut *outbox)
        };
        let mut effects = Effects::default();
        for event in events {
            match event {
                Event::PtyWrite(text) => effects.reply += &text,
                Event::ColorRequest(index, answer) => {
                    effects.reply += &answer(self.theme.answer(index, self.term.colors()));
                }
                Event::TextAreaSizeRequest(answer) => {
                    let Size { cols, rows } = self.size();
                    effects.reply += &answer(WindowSize {
                        num_lines: rows as u16,
                        num_cols: cols as u16,
                        cell_width: self.cell.0,
                        cell_height: self.cell.1,
                    });
                }
                Event::Title(title) => self.title = Some(title).filter(|t| !t.trim().is_empty()),
                Event::ResetTitle => self.title = None,
                Event::Bell => effects.bell = true,
                Event::ClipboardStore(_, text) => effects.copy = Some(text),
                _ => {}
            }
        }
        effects
    }

    /// The end of the selected text, enough to notice output overwriting it.
    fn selected_tail(&self) -> Option<String> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        let first = Line(range.end.line.0 - self.term.screen_lines() as i32);
        let start =
            if range.start.line < first { Point::new(first, Column(0)) } else { range.start };
        Some(self.term.bounds_to_string(start, range.end))
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    pub fn scroll(&mut self, scroll: Scroll) {
        self.term.scroll_display(scroll);
    }

    /// The buffer's place for a visible cell.
    pub fn point(&self, col: usize, row: usize) -> Point {
        let Size { cols, rows } = self.size();
        let line = row.min(rows - 1) as i32 - self.offset() as i32;
        Point::new(Line(line), Column(col.min(cols - 1)))
    }

    pub fn select(&mut self, kind: SelectionType, point: Point, side: Side) {
        self.term.selection = Some(Selection::new(kind, point, side));
    }

    pub fn select_to(&mut self, point: Point, side: Side) {
        if let Some(selection) = &mut self.term.selection {
            selection.update(point, side);
        }
    }

    pub fn select_all(&mut self) {
        let (first, last) = (self.term.topmost_line(), self.term.bottommost_line());
        self.select(SelectionType::Simple, Point::new(first, Column(0)), Side::Left);
        self.select_to(Point::new(last, self.term.last_column()), Side::Right);
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.as_ref().is_some_and(|selection| !selection.is_empty())
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|text| !text.is_empty())
    }

    /// The selected rows, counted from the top of the history as people count them.
    pub fn selected_lines(&self) -> Option<(usize, usize)> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        let top = self.term.topmost_line().0;
        let number = |line: Line| (line.0 - top + 1) as usize;
        Some((number(range.start.line), number(range.end.line)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Color;
    use serde_json::json;

    fn engine() -> Engine {
        let c = Color::srgb(0xffffff);
        let theme = Theme { text: c, background: c, cursor: c, selection: c, found: c, link: c };
        Engine::new(theme)
    }

    fn text(engine: &Engine) -> String {
        let (first, last) = (engine.term.topmost_line(), engine.term.bottommost_line());
        let end = Point::new(last, engine.term.last_column());
        engine.term.bounds_to_string(Point::new(first, Column(0)), end).trim_end().to_owned()
    }

    #[test]
    fn resumes_where_it_left_off() {
        let mut engine = engine();
        let full = json!({ "history": "one ", "sequence": 4, "sessionGeneration": "g" });
        let history = engine.begin(&full).to_owned();
        engine.advance(history.as_bytes());
        assert!(engine.accept(Some(5)));
        assert!(!engine.accept(Some(5)));
        engine.advance(b"two ");
        assert_eq!(engine.cursor(), Some(("g", 5)));

        let more = json!({
            "history": "three", "sequence": 7, "sessionGeneration": "g", "incremental": true
        });
        let history = engine.begin(&more).to_owned();
        engine.advance(history.as_bytes());
        assert_eq!(text(&engine), "one two three");
        assert_eq!(engine.begin(&more), "");

        let restarted = json!({ "history": "new", "sequence": 1, "sessionGeneration": "h" });
        let history = engine.begin(&restarted).to_owned();
        engine.advance(history.as_bytes());
        assert_eq!(text(&engine), "new");
    }

    #[test]
    fn output_clears_a_selection_only_when_it_changes_the_selected_text() {
        let mut engine = engine();
        engine.advance(b"hello\r\n");
        engine.select(SelectionType::Lines, Point::new(Line(0), Column(1)), Side::Left);
        engine.advance(b"more\r\n");
        assert_eq!(engine.selected_text().as_deref(), Some("hello\n"));
        engine.advance(b"\x1b[Hjelly");
        assert!(!engine.has_selection());
    }

    #[test]
    fn answers_and_asks() {
        let mut engine = engine();
        assert_eq!(engine.advance(b"\x1b[6n").reply, "\x1b[1;1R");
        assert!(engine.advance(b"\x07").bell);
        engine.advance(b"\x1b]2;build\x07");
        assert_eq!(engine.title.as_deref(), Some("build"));
        let effects = engine.advance(b"\x1b]52;c;aGk=\x07");
        assert_eq!(effects.copy.as_deref(), Some("hi"));
    }

    #[test]
    fn the_smallest_window_sets_the_grid() {
        let mut engine = engine();
        engine.fit(Size { cols: 120, rows: 40 });
        engine.share(&json!({ "cols": 90, "rows": 50 }));
        assert_eq!(engine.size(), Size { cols: 90, rows: 40 });
    }
}
