//! The one-line row most cards are made of: a mark, a label, something at the end, and details
//! that open below.

use std::rc::Rc;

use rune::{Color, El, IntoMemoKey, TextStyle, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_store::{Id, Item};
use t3_ui::{Icon, disclosure_chevron, font, icon, motion};

use crate::state;

/// How tall a line is. Its mark starts where the prose around it does.
pub(crate) const LINE: f32 = 28.0;
pub(crate) const MARK: f32 = 16.0;
pub(crate) const GAP: f32 = 8.0;
/// Where text under a line starts.
pub(crate) const INDENT: f32 = MARK + GAP;
pub(crate) const TEXT: TextStyle = TextStyle::new(13.5, 400.0).lh(22.0);
pub(crate) const TEXT_MEDIUM: TextStyle = TextStyle::new(13.5, 500.0).lh(22.0);

type Press = Rc<dyn Fn(&mut App, &mut Tx)>;

pub(crate) struct Line {
    key: String,
    mark: El,
    label: El,
    name: String,
    end: Vec<El>,
    press: Option<Press>,
    below: Vec<El>,
    detail: Option<El>,
    expands: bool,
    loads: Option<(ThreadRef, Id)>,
}

/// A line's own mark in the timeline's quiet colour.
pub(crate) fn mark(app: &App, glyph: Icon) -> El {
    icon(glyph, 16.0).color(app.colors.text_faint)
}

/// One line of quiet text that brightens with its row.
pub(crate) fn words(app: &App, value: impl Into<String>) -> El {
    text(value.into())
        .font(TEXT)
        .color(app.colors.text_muted)
        .group_color(app.colors.text)
        .truncate()
        .shrink()
}

/// Text that takes as many lines as it needs.
pub(crate) fn prose(value: impl Into<String>, color: Color) -> El {
    text(value.into()).font(TEXT).color(color).wrap().shrink().selectable(true)
}

/// A small word or time at the end of a line.
pub(crate) fn note(app: &App, value: impl Into<String>) -> El {
    let style = font::SMALL.features("'tnum' 1");
    text(value.into()).font(style).color(app.colors.text_muted)
}

impl Line {
    /// `name` is what a screen reader says for the whole line.
    pub fn new(key: impl Into<String>, mark: El, label: El, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            mark,
            label,
            name: name.into(),
            end: Vec::new(),
            press: None,
            below: Vec::new(),
            detail: None,
            expands: false,
            loads: None,
        }
    }

    pub fn end(mut self, content: El) -> Self {
        self.end.push(content);
        self
    }

    pub fn end_opt(mut self, content: Option<El>) -> Self {
        self.end.extend(content);
        self
    }

    pub fn on_press(mut self, press: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.press = Some(Rc::new(press));
        self
    }

    /// Always shown under the line, level with its text.
    pub fn below(mut self, content: El) -> Self {
        self.below.push(content);
        self
    }

    /// Shown under the line once it is pressed. `build` runs only from then on.
    pub fn detail(mut self, app: &App, build: impl FnOnce() -> El) -> Self {
        self.expands = true;
        self.detail = state::was_opened(app, &self.key, false).then(build);
        self
    }

    /// Fetches what the server held back of the item when the line is opened.
    pub fn loads(mut self, thread: &ThreadRef, item: &Item) -> Self {
        self.loads = item.is_partial().then(|| (thread.clone(), item.id.clone()));
        self
    }

    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let open = self.expands && state::is_open(app, &self.key, false);
        let chevron = self.expands.then(|| {
            let chevron = disclosure_chevron(app, open, 12.0);
            let group = format!("{}-line", self.key);
            if open { chevron } else { motion::reveal_on_hover(chevron, group) }
        });
        let words = row().min_h(LINE).grow(1.0).w(0.0).items_center().gap(8.0);
        let words = words.child(self.label).children(chevron);
        let mut head = row()
            .key(format!("{}-line", self.key))
            .w_full()
            .min_h(LINE)
            .gap(GAP)
            .items_start()
            .radius(6.0)
            .child(row().size(MARK, LINE).center().child(self.mark))
            .child(words);
        if !self.end.is_empty() {
            head = head.child(row().h(LINE).items_center().gap(8.0).children(self.end));
        }
        let press = match self.press {
            Some(press) => Some(press),
            None if self.expands => {
                let (key, loads) = (self.key.clone(), self.loads);
                let toggle: Press = Rc::new(move |app, tx| {
                    let open = state::is_open(app, &key, false);
                    state::set_open(app, tx, &key, !open);
                    if let (false, Some((thread, item))) = (open, &loads) {
                        t3_store::load_item(app, thread, item);
                    }
                });
                Some(toggle)
            }
            None => None,
        };
        if let Some(press) = press {
            head = head
                .hover_group()
                .role("button")
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 0.0, c.focus)
                .on_press(move |app: &mut App, tx: &mut Tx| press(app, tx));
            if self.expands {
                head = head.expanded(open);
            }
        }
        let head = head.label(self.name);
        let below =
            self.below.into_iter().map(|part| col().w_full().pl(INDENT).pb(4.0).child(part));
        let mut line = col().key(self.key.clone()).w_full().child(head).children(below);
        if self.expands {
            let detail = self.detail.unwrap_or_else(el);
            let detail = col().w_full().pl(INDENT).py(4.0).child(detail);
            line = line.child(motion::expand(format!("{}-detail", self.key), open, detail));
        }
        line
    }
}

/// A note about the conversation itself, such as a fork, with an optional place to go.
pub(crate) struct Note {
    pub key: String,
    pub glyph: Icon,
    pub label: String,
    pub failed: bool,
    pub detail: Option<El>,
    pub action: Option<(String, Press)>,
}

pub(crate) fn note_row(app: &App, note: Note) -> El {
    let c = &app.colors;
    let ink = if note.failed { c.error } else { c.text_muted };
    let glyph = icon(note.glyph, 16.0).color(if note.failed { c.error } else { c.text_faint });
    let label = text(note.label.clone()).font(TEXT).color(ink).wrap().shrink();
    let label = if note.failed { label } else { label.group_color(c.text) };
    let mut content = row().w_full().gap(8.0).items_center().flex_wrap().child(label);
    content = content.children(note.detail);
    let mut line = Line::new(note.key, glyph, content, note.label);
    let help = note.action.as_ref().map(|(label, _)| label.clone());
    if let Some((_, press)) = note.action {
        line = line.on_press(move |app, tx| press(app, tx));
    }
    let line = line.build(app);
    match help {
        Some(help) => line.help(help),
        None => line,
    }
}

/// The one card of the conversation: a mark and a title over its content.
/// `end` sits at the end of the title's line.
pub(crate) fn card(
    app: &App,
    key: impl IntoMemoKey,
    glyph: Icon,
    title: El,
    name: &str,
    end: Option<El>,
    body: Option<El>,
) -> El {
    let c = &app.colors;
    let head = row()
        .w_full()
        .min_h(LINE)
        .gap(GAP)
        .items_center()
        .child(icon(glyph, MARK).color(c.text_faint))
        .child(row().grow(1.0).w(0.0).child(title.font(font::BODY_MEDIUM).color(c.text_strong)))
        .children(end);
    t3_ui::card(app)
        .key(key)
        .role("group")
        .label(name)
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .child(head)
        .children(body)
}

/// A card for something that waits on the person.
pub(crate) fn sheet(app: &App, key: impl IntoMemoKey, glyph: Icon, title: &str, body: El) -> El {
    let named = text(title).wrap().shrink();
    card(app, key, glyph, named, title, None, Some(body.pb(4.0)))
}
