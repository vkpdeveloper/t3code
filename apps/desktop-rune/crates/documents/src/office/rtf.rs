//! Rich text files: words, their looks, tables and pictures.

use std::collections::HashMap;
use std::sync::Arc;

use encoding_rs::Encoding;
use rune::{Align, Color};

use super::word::{Line, Pages, Para, Run, Sheet, Text, bullet};
use super::{BROKEN, CUT, paged};
use crate::flow::{Block, Paragraph, Shift, Table, TableCell};
use crate::picture::Budget;
use crate::state::Failure;
use crate::text::is_web;

const DEPTH: usize = 500;
const PAGES: usize = 2_000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Into {
    #[default]
    Words,
    Colours,
    Fonts,
    Picture,
    Order,
    Styles,
    /// The number or bullet of a list item, already worked out.
    Marker,
    Nowhere,
}

/// What a group may change and its end puts back.
#[derive(Clone, Default)]
struct State {
    into: Into,
    run: Run,
    para: Para,
    /// Letters that stand in for one written as a number.
    skip: usize,
    table: bool,
    link: Option<String>,
    style: Option<i32>,
}

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Open,
    Close,
    Word(&'a str, Option<i32>),
    Byte(u8),
    /// A mark of its own, such as `\~`.
    Mark(u8),
}

struct Tokens<'a> {
    source: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let first = *self.source.get(self.at)?;
            self.at += 1;
            match first {
                b'{' => return Some(Token::Open),
                b'}' => return Some(Token::Close),
                b'\r' | b'\n' => continue,
                b'\\' => break,
                byte => return Some(Token::Byte(byte)),
            }
        }
        let start = self.at;
        let rest = self.source.get(start..)?;
        let letters = rest.iter().take(32).take_while(|byte| byte.is_ascii_alphabetic()).count();
        if letters == 0 {
            let mark = *rest.first()?;
            self.at += 1;
            if mark == b'\'' {
                let code = rest.get(1..3).and_then(|code| std::str::from_utf8(code).ok());
                self.at = (self.at + 2).min(self.source.len());
                let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
                return Some(Token::Byte(code.unwrap_or(b'?')));
            }
            return Some(Token::Mark(mark));
        }
        let minus = usize::from(rest.get(letters) == Some(&b'-'));
        let digits = rest[letters + minus..].iter().take(10);
        let digits = digits.take_while(|byte| byte.is_ascii_digit()).count();
        let end = if digits > 0 { letters + minus + digits } else { letters };
        let word = std::str::from_utf8(&rest[..letters]).ok()?;
        let number = std::str::from_utf8(&rest[letters..end]).ok().and_then(|it| it.parse().ok());
        self.at = start + end + usize::from(rest.get(end) == Some(&b' '));
        Some(Token::Word(word, number))
    }
}

struct Reader {
    state: State,
    stack: Vec<State>,
    coding: &'static Encoding,
    /// Letters not yet decoded, since some take two bytes.
    bytes: Vec<u8>,
    colours: Vec<Option<Color>>,
    colour: [u8; 3],
    fonts: HashMap<i32, String>,
    font: i32,
    next: Paragraph,
    blocks: Vec<Block>,
    row: Vec<TableCell>,
    edges: Vec<f32>,
    left: f32,
    /// The rows of the table being read, each with the right edges of its cells.
    rows: Vec<(Vec<f32>, Vec<TableCell>)>,
    pages: Pages,
    picture: Vec<u8>,
    half: Option<u8>,
    known: bool,
    goal: [f32; 2],
    budget: Budget,
    order: String,
    marker: String,
    styles: HashMap<i32, (Run, Para)>,
    cut: bool,
}

pub fn open(bytes: &Arc<[u8]>) -> Result<Text, Failure> {
    if !bytes.starts_with(b"{\\rtf") {
        return Err(BROKEN.into());
    }
    let mut reader = Reader {
        state: State { run: plain(), ..State::default() },
        stack: Vec::new(),
        coding: encoding_rs::WINDOWS_1252,
        bytes: Vec::new(),
        colours: Vec::new(),
        colour: [0; 3],
        fonts: HashMap::new(),
        font: 0,
        next: Paragraph::default(),
        blocks: Vec::new(),
        row: Vec::new(),
        edges: Vec::new(),
        left: 0.0,
        rows: Vec::new(),
        pages: Pages::new(Sheet::default(), false),
        picture: Vec::new(),
        half: None,
        known: false,
        goal: [0.0; 2],
        budget: Budget::default(),
        order: String::new(),
        marker: String::new(),
        styles: HashMap::new(),
        cut: false,
    };
    let mut tokens = Tokens { source: bytes, at: 0 };
    while let Some(token) = tokens.next() {
        if let Token::Word("bin", Some(length)) = token {
            // What follows is not text, whatever it looks like.
            let end = (tokens.at + length.max(0) as usize).min(bytes.len());
            if reader.state.into == Into::Picture {
                reader.picture.extend_from_slice(&bytes[tokens.at..end]);
            }
            tokens.at = end;
            continue;
        }
        reader.take(token);
        if reader.pages.pages.len() > PAGES {
            reader.cut = true;
            reader.pages.pages.truncate(PAGES);
            break;
        }
    }
    reader.end_paragraph(false);
    reader.end_table();
    let said = "Text and images. Layout and embedded objects may differ from the original.";
    let notice = Some(if reader.cut { CUT } else { said });
    Ok(Text { pages: reader.pages.pages, fit: paged::Fit::default(), notice })
}

fn pixels(twips: i32) -> f32 {
    (twips as f32 / 15.0).clamp(-10_000.0, 10_000.0)
}

/// Text nobody set a size for is twelve points here.
fn plain() -> Run {
    Run { size: Some(16.0), ..Run::default() }
}

impl Reader {
    fn take(&mut self, token: Token<'_>) {
        match token {
            Token::Byte(byte) => self.byte(byte),
            Token::Open => {
                self.settle();
                self.stack.push(self.state.clone());
                if self.stack.len() > DEPTH {
                    self.state.into = Into::Nowhere;
                }
            }
            Token::Close => {
                self.settle();
                let was = self.state.into;
                let done = std::mem::replace(&mut self.state, self.stack.pop().unwrap_or_default());
                if (was, self.state.into) == (Into::Styles, Into::Styles) {
                    self.styles.insert(done.style.unwrap_or(0), (done.run, done.para));
                }
                if was == Into::Picture && self.state.into != Into::Picture {
                    self.end_picture();
                }
                if was == Into::Order && self.state.into != Into::Order {
                    let mut words = self.order.split_whitespace();
                    let link = words.next().filter(|word| *word == "HYPERLINK");
                    let link = link.and_then(|_| words.next()).map(|link| link.trim_matches('"'));
                    self.state.link = link.filter(|link| is_web(link)).map(str::to_owned);
                    self.order.clear();
                }
            }
            Token::Mark(mark) => match mark {
                b'*' => self.state.into = Into::Nowhere,
                b'~' => self.say("\u{a0}"),
                b'_' => self.say("\u{2011}"),
                b'\\' | b'{' | b'}' => self.byte(mark),
                b'\r' | b'\n' => self.word("par", None),
                _ => {}
            },
            Token::Word(word, number) => {
                self.settle();
                self.word(word, number);
            }
        }
    }

    fn byte(&mut self, byte: u8) {
        if self.state.skip > 0 {
            self.state.skip -= 1;
            return;
        }
        match self.state.into {
            Into::Words | Into::Order | Into::Marker => self.bytes.push(byte),
            Into::Colours if byte == b';' => {
                let [r, g, b] = std::mem::take(&mut self.colour);
                let set = std::mem::take(&mut self.known);
                self.colours.push(set.then(|| Color::srgb_u8(r, g, b)));
            }
            Into::Fonts if byte != b';' => {
                let name = self.fonts.entry(self.font).or_default();
                if name.len() < 100 {
                    name.push(char::from(byte));
                }
            }
            Into::Picture => {
                let Some(digit) = char::from(byte).to_digit(16) else { return };
                match self.half.take() {
                    Some(high) => self.picture.push(high << 4 | digit as u8),
                    None => self.half = Some(digit as u8),
                }
            }
            _ => {}
        }
    }

    /// Decodes the letters read so far.
    fn settle(&mut self) {
        if !self.bytes.is_empty() {
            let bytes = std::mem::take(&mut self.bytes);
            let (text, _) = self.coding.decode_without_bom_handling(&bytes);
            self.say(&text);
        }
    }

    fn say(&mut self, text: &str) {
        self.settle();
        match self.state.into {
            Into::Order => self.order.push_str(text),
            Into::Marker => self.marker.push_str(text),
            Into::Words if !self.state.run.is_hidden() => {
                if self.next.words.text.is_empty() {
                    let marker = std::mem::take(&mut self.marker);
                    let marker = marker.trim();
                    let marker = (!marker.is_empty()).then(|| bullet(marker));
                    let size = self.state.run.size();
                    self.next = Paragraph { marker, ..self.state.para.paragraph(size) };
                }
                let look = self.state.run.look(self.next.size);
                let caps = self.state.run.is_caps().then(|| text.to_uppercase());
                let text = caps.as_deref().unwrap_or(text);
                self.next.words.push(text, &look, self.state.link.as_deref());
            }
            _ => {}
        }
    }

    fn word(&mut self, word: &str, number: Option<i32>) {
        let on = number != Some(0);
        let amount = number.unwrap_or(0);
        let ink =
            |colours: &[Option<Color>]| colours.get(amount.max(0) as usize).copied().flatten();
        let run = &mut self.state.run;
        let para = &mut self.state.para;
        match word {
            "fonttbl" => self.state.into = Into::Fonts,
            "colortbl" => self.state.into = Into::Colours,
            "pict" => {
                self.state.into = Into::Picture;
                self.picture.clear();
                (self.half, self.goal) = (None, [0.0; 2]);
            }
            "fldinst" => {
                self.state.into = Into::Order;
                self.order.clear();
            }
            "shppict" if self.state.into == Into::Nowhere => {
                self.state.into = self.stack.last().map_or(Into::Words, |state| state.into);
            }
            "stylesheet" => (self.state.into, *run) = (Into::Styles, Run::default()),
            "info" | "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl"
            | "footerr" | "footerf" | "footnote" | "nonshppict" | "object" | "themedata"
            | "listtable" | "listoverridetable" | "generator" | "xe" | "tc" => {
                self.state.into = Into::Nowhere;
            }
            "listtext" | "pntext" => {
                self.state.into = Into::Marker;
                self.marker.clear();
            }
            "red" => (self.colour[0], self.known) = (amount.clamp(0, 255) as u8, true),
            "green" => (self.colour[1], self.known) = (amount.clamp(0, 255) as u8, true),
            "blue" => (self.colour[2], self.known) = (amount.clamp(0, 255) as u8, true),
            "ansicpg" => self.coding = page(amount).unwrap_or(self.coding),
            "f" => {
                self.font = amount;
                let name = self.fonts.get(&amount).map(String::as_str);
                run.mono =
                    name.filter(|_| self.state.into == Into::Words).map(super::word::is_mono);
            }
            "u" => {
                self.state.skip = 0;
                let code = if amount < 0 { amount + 65_536 } else { amount };
                let letter = char::from_u32(code as u32).unwrap_or('\u{fffd}');
                self.say(letter.encode_utf8(&mut [0; 4]));
                // The byte or so after this is for programs that cannot read it.
                self.state.skip = 1;
            }
            "picwgoal" => self.goal[0] = pixels(amount),
            "pichgoal" => self.goal[1] = pixels(amount),
            _ if matches!(self.state.into, Into::Nowhere | Into::Fonts | Into::Colours) => {}
            "s" => {
                self.state.style = number;
                if let Some((own, set)) = self.styles.get(&amount) {
                    (*run, *para) = (own.clone(), set.clone());
                }
            }
            "sbasedon" => {
                if let Some((own, set)) = self.styles.get(&amount) {
                    *run = std::mem::take(run).over(own);
                    *para = std::mem::take(para).over(set);
                }
            }
            "plain" => *run = plain(),
            "b" => run.bold = Some(on),
            "i" => run.italic = Some(on),
            "ul" | "uld" | "uldb" | "ulw" => run.underline = Some(on),
            "ulnone" => run.underline = Some(false),
            "strike" => run.strike = Some(on),
            "caps" => run.caps = Some(on),
            "v" => run.hidden = Some(on),
            "super" => run.shift = Some(if on { Shift::Up } else { Shift::None }),
            "sub" => run.shift = Some(if on { Shift::Down } else { Shift::None }),
            "nosupersub" => run.shift = Some(Shift::None),
            "fs" => run.size = Some((amount as f32 * 2.0 / 3.0).clamp(2.0, 400.0)),
            "cf" => run.ink = ink(&self.colours),
            "highlight" | "cb" | "chcbpat" => run.mark = ink(&self.colours),
            "pard" => (*para, self.state.table) = (Para::default(), false),
            "ql" | "qj" => para.align = Some(Align::Start),
            "qc" => para.align = Some(Align::Center),
            "qr" => para.align = Some(Align::End),
            "li" | "lin" => para.left = Some(pixels(amount)),
            "ri" | "rin" => para.right = Some(pixels(amount)),
            "fi" => para.first = Some(pixels(amount)),
            "sb" => para.before = Some(pixels(amount)),
            "sa" => para.after = Some(pixels(amount)),
            "sl" => {
                para.line = match amount {
                    0 => None,
                    exact if exact < 0 => Some(Line::Exact(pixels(-exact))),
                    share => Some(Line::Share(share as f32 / 240.0)),
                }
            }
            "slmult" if !on => {
                if let Some(Line::Share(share)) = para.line {
                    para.line = Some(Line::AtLeast(share * 16.0));
                }
            }
            "outlinelevel" => para.outline = Some((amount.clamp(0, 5) + 1) as u8),
            "cbpat" => para.fill = ink(&self.colours),
            "intbl" => self.state.table = true,
            "par" => self.end_paragraph(self.state.table),
            "line" => self.say("\n"),
            "tab" => self.say("\t"),
            "emdash" => self.say("\u{2014}"),
            "endash" => self.say("\u{2013}"),
            "bullet" => self.say("•"),
            "lquote" => self.say("\u{2018}"),
            "rquote" => self.say("\u{2019}"),
            "ldblquote" => self.say("\u{201c}"),
            "rdblquote" => self.say("\u{201d}"),
            "page" => {
                self.end_paragraph(false);
                self.end_table();
                if !self.pages.is_empty() {
                    self.pages.turn();
                }
            }
            "trowd" => (self.left, _) = (0.0, self.edges.clear()),
            "trleft" => self.left = pixels(amount),
            "cellx" => self.edges.push(pixels(amount)),
            "cell" => {
                self.end_paragraph(true);
                let mut blocks = std::mem::take(&mut self.blocks);
                if let Some(Block::Paragraph(last)) = blocks.last_mut() {
                    last.after = 0.0;
                }
                self.row.push(TableCell { blocks, cols: 1, ..TableCell::default() });
            }
            "row" => {
                let row = std::mem::take(&mut self.row);
                if !row.is_empty() && row.len() <= self.edges.len() {
                    let left = self.left;
                    let edges = self.edges.iter().map(|edge| (edge - left).max(1.0)).collect();
                    self.rows.push((edges, row));
                }
            }
            "paperw" => self.sheet(|sheet| sheet.size[0] = pixels(amount).clamp(100.0, 6000.0)),
            "paperh" => self.sheet(|sheet| sheet.size[1] = pixels(amount).clamp(100.0, 6000.0)),
            "margt" => self.sheet(|sheet| sheet.margins[0] = pixels(amount).clamp(0.0, 600.0)),
            "margr" => self.sheet(|sheet| sheet.margins[1] = pixels(amount).clamp(0.0, 600.0)),
            "margb" => self.sheet(|sheet| sheet.margins[2] = pixels(amount).clamp(0.0, 600.0)),
            "margl" => self.sheet(|sheet| sheet.margins[3] = pixels(amount).clamp(0.0, 600.0)),
            _ => {}
        }
    }

    fn sheet(&mut self, change: impl FnOnce(&mut Sheet)) {
        change(&mut self.pages.sheet);
        let sheet = self.pages.sheet;
        self.pages.last().sheet = sheet;
    }

    fn end_paragraph(&mut self, inside: bool) {
        self.settle();
        let blank = self.next.words.text.is_empty();
        let empty = self.state.para.paragraph(self.state.run.size());
        let done = std::mem::replace(&mut self.next, Paragraph::default());
        let done = if blank { empty } else { done };
        if inside {
            self.blocks.push(Block::Paragraph(Box::new(done)));
            return;
        }
        self.end_table();
        for block in self.blocks.drain(..) {
            self.pages.add(block);
        }
        self.pages.add(Block::Paragraph(Box::new(done)));
    }

    fn end_table(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        if rows.is_empty() {
            return;
        }
        let mut edges: Vec<f32> = rows.iter().flat_map(|(edges, _)| edges).copied().collect();
        edges.sort_by(f32::total_cmp);
        edges.dedup_by(|next, edge| *next - *edge < 2.0);
        let column = |edge: f32| edges.iter().take_while(|other| **other < edge - 2.0).count();
        let rows = rows.into_iter().map(|(own, mut cells)| {
            let mut at = 0;
            for (cell, edge) in cells.iter_mut().zip(own) {
                let end = column(edge) + 1;
                cell.cols = end.saturating_sub(at).max(1);
                at = end;
            }
            cells
        });
        let rows = rows.collect();
        let lefts = std::iter::once(&0.0).chain(&edges);
        let widths = edges.iter().zip(lefts).map(|(edge, left)| edge - left).collect();
        self.pages.add_table(Table { widths, ..Table::sized(rows) });
    }

    fn end_picture(&mut self) {
        let bytes = std::mem::take(&mut self.picture);
        let Some(picture) = self.budget.read(&bytes) else {
            self.cut = true;
            return;
        };
        let good = self.goal.iter().all(|side| *side >= 1.0);
        let size = if good { self.goal } else { picture.size };
        let align = self.state.para.align.unwrap_or(Align::Start);
        let block = Block::Picture { picture, size, align };
        if self.state.table {
            self.blocks.push(block);
        } else {
            self.end_table();
            self.pages.add(block);
        }
    }
}

fn page(number: i32) -> Option<&'static Encoding> {
    let name = match number {
        932 => "shift_jis".into(),
        936 => "gbk".into(),
        949 => "euc-kr".into(),
        950 => "big5".into(),
        874 | 1250..=1258 => format!("windows-{number}"),
        65001 => "utf-8".into(),
        10000 => "macintosh".into(),
        _ => return None,
    };
    Encoding::for_label(name.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_words_looks_and_letters() {
        let source =
            br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}}{\colortbl;\red255\green0\blue0;}
\pard\qc Caf\'e9 {\b bold} \u8364?5 {\cf1 red}\par{\*\generator x;}Next\par}";
        let text = open(&source.to_vec().into()).ok().unwrap();
        let blocks = &text.pages[0].blocks;
        let Block::Paragraph(first) = &blocks[0] else { panic!() };
        assert_eq!(first.words.text, "Café bold €5 red");
        assert_eq!(first.align, Align::Center);
        assert_eq!(first.words.looks.len(), 2);
        assert_eq!(first.words.looks[1].1.ink, Some(Color::srgb(0xff0000)));
        let Block::Paragraph(second) = &blocks[1] else { panic!() };
        assert_eq!(second.words.text, "Next");
    }
}
