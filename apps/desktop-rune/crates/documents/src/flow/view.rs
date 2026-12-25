use std::rc::Rc;

use rune::{
    Align, Color, El, Link, LinkPaint, Span, SpanStyle, TextDecoration, TextStyle, Tx, col, el,
    row, text,
};
use t3_core::App;

use super::{Block, Paragraph, Shift, Table};
use crate::text::is_web;

/// Opens a link's address.
pub type Follow = Rc<dyn Fn(&mut App, &str, &mut Tx)>;

/// What the text is set on, and how large.
#[derive(Clone, Copy)]
pub struct Paper {
    pub scale: f32,
    pub text: Color,
    pub line: Color,
    pub link: Color,
    pub code: Color,
    pub selection: Color,
}

impl Paper {
    pub fn app(app: &App, scale: f32) -> Self {
        let c = &app.colors;
        Self {
            scale,
            text: c.text_prose,
            line: c.hairline,
            link: c.link,
            code: c.code_background,
            selection: c.selection,
        }
    }

    /// Pages of a file whose colours were picked for print.
    pub fn white(scale: f32) -> Self {
        Self {
            scale,
            text: t3_ui::rgb(0x1a1a1a),
            line: t3_ui::rgb(0xbfbfbf),
            link: t3_ui::rgb(0x0b57d0),
            code: t3_ui::rgb(0xf3f3f3),
            selection: t3_ui::rgb(0xb4d5fe),
        }
    }
}

/// For files whose links can only lead out of them.
pub fn open_web() -> Follow {
    Rc::new(|app, address, tx| {
        if is_web(address) {
            t3_ui::open_link(app, tx, address);
        }
    })
}

/// One block, `width` wide before scaling.
pub fn draw(block: &Block, paper: &Paper, width: f32, follow: &Follow) -> El {
    let s = paper.scale;
    match block {
        Block::Paragraph(paragraph) => draw_paragraph(paragraph, paper, follow),
        Block::Picture { picture, size, align } => {
            let shrink = (width / size[0].max(1.0)).min(1.0) * s;
            let image = el()
                .w(size[0] * shrink)
                .max_w_full()
                .aspect_ratio(size[0].max(1.0) / size[1].max(1.0))
                .pixels(&picture.pixels);
            aligned(row().w_full().pb(8.0 * s).child(image), *align)
        }
        Block::Chart { chart, size, align } => {
            let shrink = (width / size[0].max(1.0)).min(1.0) * s;
            let chart = chart.draw(size.map(|side| side * shrink), shrink);
            aligned(row().w_full().pb(8.0 * s).child(chart), *align)
        }
        Block::Code { text: code, left } => {
            let words = text(code.trim_end().to_owned())
                .font(TextStyle::new(12.0 * s, 400.0).lh(18.0 * s).mono())
                .color(paper.text)
                .selectable(true)
                .selection_color(paper.selection)
                .wrap()
                .w_full()
                .shrink();
            let ground = row().w_full().padding(10.0 * s).radius(6.0).fill(paper.code).child(words);
            col().w_full().pl(left * s).pb(10.0 * s).child(ground)
        }
        Block::Table(table) => draw_table(table, paper, width, follow),
        Block::Quote(blocks) => {
            let inner = blocks.iter().map(|block| draw(block, paper, width - 16.0, follow));
            let inner = col().w_full().pl(14.0 * s).children(inner);
            let bar = inner.border_sides([0.0, 0.0, 0.0, 2.0], paper.line);
            col().w_full().pb(8.0 * s).child(bar)
        }
        Block::Rule => col().w_full().py(10.0 * s).child(el().w_full().h(1.0).fill(paper.line)),
    }
}

fn aligned(place: El, align: Align) -> El {
    match align {
        Align::Center => place.justify_center(),
        Align::End => place.justify_end(),
        Align::Start => place,
    }
}

fn draw_paragraph(paragraph: &Paragraph, paper: &Paper, follow: &Follow) -> El {
    let s = paper.scale;
    let size = paragraph.size * s;
    let weight = paragraph.weight;
    let words = &paragraph.words;
    let largest = words.looks.iter().filter_map(|(_, look)| look.size).fold(0.0, f32::max) * s;
    let mut line = text(words.text.clone())
        .font(TextStyle::new(size, weight).lh((size.max(largest) * paragraph.line).round()))
        .color(paper.text)
        .align(paragraph.align)
        .selectable(true)
        .selection_color(paper.selection)
        .wrap()
        .w_full()
        .shrink();
    if paragraph.indent != 0.0 && paragraph.marker.is_none() {
        line = line.text_indent(paragraph.indent * s);
    }
    let mut spans = Vec::with_capacity(words.looks.len() + words.links.len());
    let mut shifts = Vec::new();
    for (range, look) in &words.looks {
        let mut span = Span::new(range.start, range.end);
        if look.bold {
            span = span.bold();
        }
        if look.italic {
            span = span.italic();
        }
        if look.mono {
            span = span.mono();
        }
        let own = look.size.map_or(size, |size| size * s);
        if look.shift != Shift::None {
            span = span.size(own * 0.68);
            let up = if look.shift == Shift::Up { own * 0.34 } else { own * -0.14 };
            shifts.push(SpanStyle::new(range.start, range.end).baseline_offset(up));
        } else if look.code {
            span = span.size(own * 0.9);
        } else if look.size.is_some() {
            span = span.size(own);
        }
        if let Some(ink) = look.ink {
            span = span.color(ink);
        }
        if let Some(mark) = look.mark.or(look.code.then_some(paper.code)) {
            span = span.bg(mark, 0.0);
        }
        spans.push(span);
        if look.underline {
            line = line.text_decoration(TextDecoration::underline(range.clone()));
        }
        if look.strike {
            line = line.text_decoration(TextDecoration::strikethrough(range.clone()));
        }
    }
    for (range, address) in &words.links {
        spans.push(Span::new(range.start, range.end).color(paper.link));
        let hover = LinkPaint::new().underline(paper.link);
        let mut link = Link::new(range.clone(), address.clone()).hover(hover);
        if is_web(address) {
            link = link.href(address.clone()).help(address.clone());
        }
        line = line.link(link);
    }
    if !words.links.is_empty() {
        let follow = follow.clone();
        line = line.on_link(move |app: &mut App, address, tx| follow(app, address, tx));
    }
    if !spans.is_empty() {
        line = line.spans(spans);
    }
    if !shifts.is_empty() {
        line = line.span_styles(shifts);
    }
    if paragraph.heading > 0 {
        line = line.role("heading");
    }
    let mut place = row()
        .w_full()
        .items_start()
        .pt(paragraph.before * s)
        .pb(paragraph.after * s)
        .pr(paragraph.right * s);
    match &paragraph.marker {
        None => place = place.pl(paragraph.left * s),
        Some(marker) => {
            let room = paragraph.left.max(18.0) * s;
            let marker = text(marker.clone())
                .font(TextStyle::new(size, weight).lh((size.max(largest) * paragraph.line).round()))
                .color(paper.text)
                .nowrap();
            let marker = row().min_w(room).justify_end().pr(6.0 * s).child(marker);
            place = place.child(marker);
        }
    }
    let place = place.child(line);
    match paragraph.fill {
        Some(fill) => place.fill(fill),
        None => place,
    }
}

fn draw_table(table: &Table, paper: &Paper, width: f32, follow: &Follow) -> El {
    let s = paper.scale;
    let total: f32 = table.widths.iter().sum::<f32>().max(0.001);
    let edge = if table.lines { 1.0 } else { 0.0 };
    let rows = table.rows.iter().enumerate().map(|(index, cells)| {
        let mut col_at = 0;
        let cells = cells.iter().map(|cell| {
            let end = (col_at + cell.cols.max(1)).min(table.widths.len());
            let share: f32 = table.widths[col_at.min(end)..end].iter().sum();
            let first = col_at == 0;
            col_at = end;
            let inner = (width * share / total - 14.0).max(8.0);
            let top = index == 0 || !cell.joined;
            // Each line is drawn once, by the cell below or right of it.
            let sides = [if top { edge } else { 0.0 }, 0.0, 0.0, if first { 0.0 } else { edge }];
            col()
                .flex_basis_frac(share / total)
                .min_w(0.0)
                .shrink()
                .px(7.0 * s)
                .py(4.0 * s)
                .fill(cell.fill.unwrap_or(Color::TRANSPARENT))
                .border_sides(sides, paper.line)
                .children(cell.blocks.iter().map(|block| draw(block, paper, inner, follow)))
        });
        let least = table.heights.get(index).copied().unwrap_or(0.0);
        row().w_full().min_h(least * s).items_stretch().children(cells)
    });
    let rows = col().w_full().border_sides([0.0, edge, edge, edge], paper.line).children(rows);
    col().w_full().pb(10.0 * s).child(rows)
}
