//! What a row is, apart from how it is drawn.

use std::ops::Range;
use std::rc::Rc;

use rune::Tx;
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_store::Id;
use t3_ui::Icon;

use crate::threads::Hint;

pub type Run = Rc<dyn Fn(&mut App, &mut Tx)>;

#[derive(Clone)]
pub enum Lead {
    Icon(Icon),
    /// A code host's mark, by kind.
    Host(&'static str),
    Machine(EnvironmentId),
    Project(EnvironmentId, Id),
    File(String),
}

/// What stands below the title.
#[derive(Clone, Default)]
pub enum Under {
    #[default]
    Nothing,
    Note(String),
    Thread {
        thread: ThreadRef,
        hint: Option<Hint>,
    },
    Message {
        thread: ThreadRef,
        from_user: bool,
        snippet: String,
        marks: Vec<Range<usize>>,
    },
}

#[derive(Clone)]
pub struct Button {
    pub label: String,
    pub run: Run,
}

#[derive(Clone)]
pub struct Pin {
    pub pinned: bool,
    pub toggle: Run,
}

#[derive(Clone)]
pub struct Item {
    pub key: String,
    pub title: String,
    /// The part of the title that matters most.
    pub bold: Option<Range<usize>>,
    pub terms: Vec<String>,
    pub lead: Lead,
    /// Beside the title, muted.
    pub note: Option<String>,
    pub under: Under,
    pub command: Option<&'static str>,
    pub trail: Option<String>,
    pub theme: Option<std::sync::Arc<t3_settings_appearance::theme::Theme>>,
    /// Leads to another page of the palette.
    pub more: bool,
    pub stays: bool,
    pub disabled: bool,
    pub pin: Option<Pin>,
    pub button: Option<Button>,
    pub marks: Vec<Range<usize>>,
    pub run: Run,
}

impl Item {
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        lead: Lead,
        run: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            bold: None,
            terms: Vec::new(),
            lead,
            note: None,
            under: Under::Nothing,
            command: None,
            trail: None,
            theme: None,
            more: false,
            stays: false,
            disabled: false,
            pin: None,
            button: None,
            marks: Vec::new(),
            run: Rc::new(run),
        }
    }

    pub fn terms(mut self, terms: &[&str]) -> Self {
        self.terms = terms.iter().map(|term| (*term).to_owned()).collect();
        self
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn command(mut self, id: &'static str) -> Self {
        self.command = Some(id);
        self
    }

    /// Opens another page, so the palette stays.
    pub fn more(mut self) -> Self {
        (self.more, self.stays) = (true, true);
        self
    }

    pub fn stays(mut self) -> Self {
        self.stays = true;
        self
    }
}

/// A line of a file with a match in it.
#[derive(Clone)]
pub struct Line {
    pub key: String,
    pub path: String,
    pub number: u32,
    pub text: String,
    pub marks: Vec<Range<usize>>,
}

#[derive(Clone)]
pub enum Row {
    Heading { key: String, label: String },
    Item(Box<Item>),
    File { path: String, count: usize },
    Line(Line),
}

impl Row {
    pub fn key(&self) -> &str {
        match self {
            Row::Heading { key, .. } => key,
            Row::Item(item) => &item.key,
            Row::File { path, .. } => path,
            Row::Line(line) => &line.key,
        }
    }

    /// Whether the highlight can rest on it.
    pub fn is_choice(&self) -> bool {
        match self {
            Row::Item(item) => !item.disabled || item.button.is_some(),
            Row::Line(_) => true,
            Row::Heading { .. } | Row::File { .. } => false,
        }
    }

    pub fn height(&self) -> f32 {
        match self {
            Row::Heading { .. } => 32.0,
            Row::File { .. } => 32.0,
            Row::Line(_) => 26.0,
            Row::Item(item) if matches!(item.under, Under::Nothing) => 32.0,
            Row::Item(_) => 48.0,
        }
    }
}

/// Items under a heading. An empty label draws none.
pub struct Group {
    pub key: &'static str,
    pub label: String,
    pub items: Vec<Item>,
}

impl Group {
    pub fn new(key: &'static str, label: impl Into<String>, items: Vec<Item>) -> Self {
        Self { key, label: label.into(), items }
    }
}

pub fn rows(groups: Vec<Group>) -> Vec<Row> {
    let mut rows = Vec::new();
    for group in groups.into_iter().filter(|group| !group.items.is_empty()) {
        if !group.label.is_empty() {
            rows.push(Row::Heading { key: format!("group:{}", group.key), label: group.label });
        }
        rows.extend(group.items.into_iter().map(Box::new).map(Row::Item));
    }
    rows
}
