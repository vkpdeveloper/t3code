//! Tables, figures and warnings the diagnostics sections are made of.

use rune::{Color, El, ScrollSpec, Side, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_ui::{Button, ButtonSize, Icon, Tone, font, icon, is_copied, separator, text_button};

use crate::pages::Pages;

pub struct Column {
    label: String,
    /// Its part of the table's width.
    share: f32,
    right: bool,
}

pub fn left(app: &App, label: &str, share: f32) -> Column {
    Column { label: t(app, label, &[]), share, right: false }
}

pub fn right(app: &App, label: &str, share: f32) -> Column {
    Column { right: true, ..left(app, label, share) }
}

/// Rows past this height scroll inside the table.
const TALL: f32 = 560.0;

/// A table that scrolls sideways below `width`. Without rows it says `empty`.
pub fn table(
    app: &App,
    key: &str,
    width: f32,
    columns: &[Column],
    rows: Vec<(String, Vec<El>)>,
    empty: String,
) -> El {
    let c = &app.colors;
    let cell = |column: &Column, inside: El| {
        let cell = row().w_frac(column.share).min_w(0.0).px(12.0).items_center();
        let cell = if column.right { cell.justify_end() } else { cell };
        cell.role("cell").child(inside)
    };
    let head = columns.iter().map(|column| {
        let label = text(column.label.clone()).font(font::TINY_MEDIUM).color(c.text_faint);
        cell(column, label.truncate().shrink())
    });
    let head = row().w_full().h(32.0).items_center().px(4.0).children(head);
    let nothing = rows.is_empty();
    let tall = rows.len() > 14;
    let mut body = col().w_full();
    for (id, cells) in rows {
        let cells = columns.iter().zip(cells).map(|(column, inside)| cell(column, inside));
        let line = row().key(id).w_full().min_h(36.0).py(6.0).px(4.0).items_center();
        let line = line.hover_fill(c.row_hover).role("row").children(cells);
        body = body.child(separator(app)).child(line);
    }
    if nothing {
        let line = text(empty).px(16.0).py(14.0).font(font::SMALL).color(c.text_muted).wrap();
        return col().key(key.to_owned()).w_full().child(line);
    }
    if tall {
        body = col()
            .key(format!("{key}-rows"))
            .w_full()
            .max_h(TALL)
            .scroll(ScrollSpec::default())
            .child(body);
    }
    // Inside a sideways scroller a share of the width would follow the longest line instead.
    let room = rune::memo::layout_with(key, |rect| rect[2].floor()).unwrap_or(width);
    let table = col().w(room.max(width)).role("table").child(head).child(body);
    row().key(key.to_owned()).w_full().scroll_x().child(table)
}

pub fn number(app: &App, value: String) -> El {
    text(value).font(font::MONO).color(app.colors.text_muted).truncate().shrink()
}

/// Text cut to one line, with all of it on hover.
pub fn cut(app: &App, value: &str) -> El {
    let shown = text(value.to_owned()).font(font::SMALL).color(app.colors.text_muted);
    shown.truncate().shrink().help_when_truncated(value)
}

pub fn strong(app: &App, value: &str) -> El {
    let shown = text(value.to_owned()).font(font::SMALL_MEDIUM).color(app.colors.text);
    shown.truncate().shrink().help_when_truncated(value)
}

/// Long text shortened to a few lines, with a button to read the rest.
pub fn long(app: &App, key: String, value: &str, lines: usize, more: &str) -> El {
    let open = app.get::<Pages>().unfolded.contains(&key);
    let folds = value.chars().count() > 180 || value.contains('\n');
    let shown = text(value.to_owned()).font(font::SMALL).color(app.colors.text_muted).wrap();
    let shown = if folds && !open { shown.max_lines(lines) } else { shown };
    let label = t(app, if open { "Show less" } else { more }, &[]);
    let toggle = folds.then(|| {
        text_button(app, key.clone(), &label, move |app, _| {
            let unfolded = &mut app.get_mut::<Pages>().unfolded;
            if !unfolded.remove(&key) {
                unfolded.insert(key.clone());
            }
        })
    });
    col().min_w(0.0).shrink().gap(4.0).items_start().child(shown.selectable(true)).children(toggle)
}

pub fn ago(app: &App, at: &str) -> El {
    let when = parse_time(at).map(|at| tr(app).ago(at, now_ms())).unwrap_or_default();
    text(when).font(font::SMALL).color(app.colors.text_muted).nowrap()
}

pub fn trace_id(app: &App, key: &str, id: &str) -> El {
    let key = format!("trace-{key}");
    let copied = is_copied(app, &key);
    let shown = match id.chars().count() {
        ..=32 => id.to_owned(),
        count => {
            let start: String = id.chars().take(18).collect();
            let end: String = id.chars().skip(count - 10).collect();
            format!("{start}...{end}")
        }
    };
    let whole = id.to_owned();
    let copy =
        Button::icon(if copied { Icon::Check } else { Icon::Copy }, t!(app, "Copy trace ID"))
            .key(format!("{key}-copy"))
            .size(ButtonSize::Micro)
            .tooltip(if copied { t!(app, "Copied") } else { t!(app, "Copy full trace ID") })
            .on_press(move |app, tx| t3_ui::copy_marked(app, tx, &key, whole.clone()));
    let words = text(shown).font(font::MONO).color(app.colors.text_muted).truncate().shrink();
    row().min_w(0.0).gap(4.0).items_center().child(words.help(id)).child(copy.build(app))
}

/// One number of a section's summary.
pub struct Figure {
    label: String,
    value: String,
    mark: Option<Icon>,
    about: Option<String>,
    below: Option<String>,
    tone: Tone,
}

impl Figure {
    pub fn new(app: &App, label: &str, value: Option<String>) -> Self {
        Self {
            label: t(app, label, &[]),
            value: value.unwrap_or_else(|| "...".into()),
            mark: None,
            about: None,
            below: None,
            tone: Tone::Neutral,
        }
    }

    pub fn mark(mut self, mark: Icon) -> Self {
        self.mark = Some(mark);
        self
    }

    /// Shown when the pointer rests on the information mark.
    pub fn about(mut self, about: String) -> Self {
        self.about = Some(about);
        self
    }

    pub fn below(mut self, below: Option<String>) -> Self {
        self.below = below;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    fn build(self, app: &App) -> El {
        let c = &app.colors;
        let ink = if self.tone == Tone::Neutral { c.text } else { self.tone.color(app) };
        let about = self.about.map(|about| {
            icon(Icon::Info, 12.0)
                .color(c.text_faint)
                .role("img")
                .label(t!(app, "{label} details", label = self.label.clone()))
                .help(about)
                .help_side(Side::Top)
        });
        let label = text(self.label).font(font::SMALL).color(c.text_muted).truncate().shrink();
        let label = row()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .children(self.mark.map(|mark| icon(mark, 14.0).color(c.text_faint)))
            .child(label)
            .children(about);
        let below = self
            .below
            .map(|line| text(line).font(font::TINY).color(c.text_faint).truncate().shrink());
        col()
            .min_w(0.0)
            .px(16.0)
            .py(12.0)
            .gap(4.0)
            .child(label)
            .child(text(self.value).font(font::HEADING).color(ink).truncate())
            .children(below)
    }
}

/// Cells side by side with lines between them, on as many rows as the width needs.
pub fn tiles(app: &App, key: &str, wide: usize, narrow: usize, cells: Vec<El>) -> El {
    const NARROW: f32 = 560.0;
    let is_narrow =
        rune::memo::layout_with(key, |rect| rect[2] > 0.0 && rect[2] < NARROW).unwrap_or(false);
    let across = if is_narrow { narrow } else { wide };
    let hairline = app.colors.hairline;
    let mut grid = col().key(key.to_owned()).w_full();
    let mut cells = cells.into_iter().peekable();
    let mut first = true;
    while cells.peek().is_some() {
        if !first {
            grid = grid.child(separator(app));
        }
        first = false;
        let mut line = row().w_full().items_stretch();
        for at in 0..across {
            if let Some(cell) = cells.next() {
                let edge = if at == 0 { 0.0 } else { 1.0 };
                let cell = cell.w_frac(1.0 / across as f32);
                line = line.child(cell.border_sides([0.0, 0.0, 0.0, edge], hairline));
            }
        }
        grid = grid.child(line);
    }
    grid
}

pub fn figures(app: &App, key: &str, wide: usize, figures: Vec<Figure>) -> El {
    let cells = figures.into_iter().map(|figure| figure.build(app)).collect();
    tiles(app, key, wide, 2, cells)
}

pub fn warnings<'a>(app: &App, lines: impl IntoIterator<Item = Option<&'a str>>) -> Option<El> {
    let ink = app.colors.error;
    let lines: Vec<El> = lines
        .into_iter()
        .flatten()
        .map(|line| {
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(icon(Icon::TriangleAlert, 14.0).color(ink).mt(1.5))
                .child(text(line.to_owned()).font(font::SMALL).color(ink).wrap().shrink())
        })
        .collect();
    (!lines.is_empty()).then(|| col().w_full().px(16.0).py(12.0).gap(6.0).children(lines))
}

pub fn faint(app: &App, words: String) -> El {
    text(words).font(font::TINY).color(app.colors.text_faint).nowrap()
}

pub fn checked(app: &App, at: Option<&str>) -> El {
    let words = match at.and_then(parse_time) {
        Some(at) => t!(app, "Checked {time}", time = tr(app).ago(at, now_ms())),
        None => t_in(app, "diagnostics status", "Checking", &[]),
    };
    faint(app, words)
}

pub fn refresh(
    app: &App,
    key: &str,
    label: &str,
    pending: bool,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    Button::icon(Icon::RefreshCw, t(app, label, &[]))
        .key(key.to_owned())
        .size(ButtonSize::Micro)
        .disabled(pending)
        .on_press(press)
        .build(app)
}

/// A process name set in by how deep it sits, with an arrow when it can fold.
pub struct Branch<'a> {
    pub key: String,
    pub name: &'a str,
    pub command: &'a str,
    pub depth: usize,
    pub color: Color,
    /// Whether what is inside shows. `None` when nothing is.
    pub open: Option<bool>,
}

impl Branch<'_> {
    pub fn build(self, app: &App, toggle: impl Fn(&mut App, &mut Tx) + 'static) -> El {
        let arrow = match self.open {
            None => el().size(20.0, 20.0),
            Some(open) => {
                let label = match open {
                    true => t!(app, "Collapse {name}", name = self.name),
                    false => t!(app, "Expand {name}", name = self.name),
                };
                let mark = if open { Icon::ChevronDown } else { Icon::ChevronRight };
                Button::icon(mark, label)
                    .key(format!("{}-fold", self.key))
                    .size(ButtonSize::Micro)
                    .expanded(open)
                    .on_press(toggle)
                    .build(app)
            }
        };
        let name = text(self.name.to_owned()).font(font::SMALL_MEDIUM).color(app.colors.text);
        let command = if self.command.is_empty() { self.name } else { self.command };
        row()
            .min_w(0.0)
            .pl(self.depth as f32 * 10.0)
            .gap(6.0)
            .items_center()
            .child(arrow)
            .child(t3_ui::status_dot(self.color, 6.0))
            .child(name.truncate().shrink().help(command))
    }
}
