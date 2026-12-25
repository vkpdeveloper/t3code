//! The page's state, and what it works out to: the lines on screen.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use rune::{TextEdit, Tx};
use t3_core::{App, EnvironmentId, Subscription};
use t3_prefs::{now_ms, ui_state};

use crate::changes::{self, Changes};
use crate::merge::{HostReads, Merged};
use crate::model::{Actor, Entry, Involvement, Label, Row, Sort};
use crate::order::{self, Group, Priority, Scene};
use crate::prefs::{self, Preferences, SavedViews};
use crate::query::{self, Filters, Parsed};
use crate::read::{Kind, Read};

pub enum Line {
    Heading(Group, usize),
    Row(Row),
    /// Loading more, or the end of a long list.
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub environment: EnvironmentId,
    pub url: String,
}

/// The author or label picker of the Filters menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picker {
    Authors,
    Labels,
}

#[derive(Default)]
pub struct Picking {
    pub search: TextEdit,
    pub which: Option<Picker>,
    /// What the hosts found, kept so a chosen one still has its name and colour later.
    pub authors: Vec<Actor>,
    pub labels: Vec<Label>,
    pub waiting: usize,
    pub failed: bool,
    pub turn: u64,
}

pub struct Watch {
    pub _stream: Option<Subscription>,
    pub last: Option<(u64, Option<String>)>,
}

pub struct PrList {
    pub prefs: Preferences,
    pub search: TextEdit,
    /// The search last sent to the hosts. The field runs ahead of it while someone types.
    pub sent: String,
    pub turn: u64,
    pub views: SavedViews,
    pub reads: HashMap<Kind, Read>,
    pub hosts: HostReads,
    pub stats: HashMap<String, (i64, i64)>,
    pub stats_asked: HashSet<String>,
    pub changes: Changes,
    pub watching: HashMap<EnvironmentId, Watch>,
    pub requests: u64,
    pub open: bool,
    /// The refresh button was pressed, and its answers are on their way.
    pub refreshing: bool,
    pub visible: Range<usize>,
    /// What the servers' projects were when they were last looked at.
    pub projects: u64,

    pub lines: Vec<Line>,
    /// Changes with `lines`.
    pub revision: u64,
    pub shown: usize,

    pub selected: Option<Selection>,
    /// The row the arrow keys are on.
    pub at: Option<String>,
    pub maximized: bool,
    pub detail_width: f32,
    /// The row the context menu was opened on.
    pub menu_row: Option<Row>,
    pub picking: Picking,
    pub naming: Naming,
    /// Rows with an action on its way.
    pub working: HashSet<String>,
}

#[derive(Default)]
pub struct Naming {
    pub name: TextEdit,
    /// The view being renamed; otherwise a new one is saved.
    pub renames: Option<String>,
    pub tried: bool,
}

pub const DETAIL_WIDTH: f32 = 620.0;

impl PrList {
    pub fn load(app: &App) -> Self {
        let prefs = prefs::load(app);
        Self {
            search: TextEdit::new(&prefs.q),
            sent: prefs.q.clone(),
            prefs,
            turn: 0,
            views: SavedViews::load(app),
            reads: HashMap::new(),
            hosts: HostReads::default(),
            stats: HashMap::new(),
            stats_asked: HashSet::new(),
            changes: Changes::new(),
            watching: HashMap::new(),
            requests: 0,
            open: false,
            visible: 0..0,
            projects: 0,
            lines: Vec::new(),
            revision: 0,
            shown: 0,
            selected: None,
            at: None,
            maximized: false,
            detail_width: ui_state::get(app, prefs::WIDTH).unwrap_or(DETAIL_WIDTH),
            refreshing: false,
            menu_row: None,
            picking: Picking::default(),
            naming: Naming::default(),
            working: HashSet::new(),
        }
    }

    pub fn typed(&self) -> Parsed {
        query::parse(&self.search.text)
    }

    /// Everything the rows have to fit: the menu and what is typed.
    pub fn filters(&self) -> Filters {
        query::combine(&self.prefs.menu(), &self.typed().filters)
    }

    /// The read whose rows show now, and whether it answers exactly what is asked.
    pub fn current(&self) -> Option<(&Merged, bool)> {
        let settled = self.search.text.trim() == self.sent.trim();
        if !self.sent.trim().is_empty() {
            let search = self.reads.get(&Kind::Search).filter(|read| read.is_answered());
            if let Some(merged) = search.and_then(Read::shown) {
                return Some((merged, settled));
            }
        }
        let browse = self.reads.get(&Kind::Browse)?;
        Some((browse.shown()?, settled && self.sent.trim().is_empty() && browse.is_answered()))
    }

    /// The read the list pages through and reports on.
    pub fn active(&self) -> Option<&Read> {
        self.reads.get(&self.active_kind())
    }

    pub fn active_kind(&self) -> Kind {
        if self.sent.trim().is_empty() { Kind::Browse } else { Kind::Search }
    }

    /// What the hosts say about themselves, from the read that covers all of them.
    pub fn overview(&self) -> Option<&Merged> {
        let browse = self.reads.get(&Kind::Browse).and_then(Read::shown);
        browse.or_else(|| self.current().map(|(merged, _)| merged))
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        self.rows().find(|row| row.key() == key)
    }

    pub fn rows(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.lines.iter().filter_map(|line| match line {
            Line::Row(row) => Some(row),
            _ => None,
        })
    }

    pub fn is_selected(&self, row: &Entry) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|held| held.url == row.url && held.environment == row.environment)
    }

    pub fn stats_key(row: &Entry) -> String {
        stats_key(&row.environment, &row.project_id, Some(&row.host), &row.repository, row.number)
    }

    fn stat(&self, row: &Entry) -> Option<(i64, i64)> {
        let any_host =
            || stats_key(&row.environment, &row.project_id, None, &row.repository, row.number);
        self.stats.get(&Self::stats_key(row)).or_else(|| self.stats.get(&any_host())).copied()
    }

    /// Line counts the list came without, and the changes the hosts have not confirmed yet.
    fn dress(&self, row: &Row) -> Row {
        let row = changes::apply(row, &self.changes);
        match self.stat(&row).filter(|_| row.size() == 0) {
            Some((additions, deletions)) => {
                Entry { additions, deletions, ..Entry::clone(&row) }.into()
            }
            None => row,
        }
    }

    pub fn lacks_stats(&self, row: &Entry) -> bool {
        row.size() == 0
            && self.stat(row).is_none()
            && !self.stats_asked.contains(&Self::stats_key(row))
    }

    fn work_out(&self) -> (Vec<Line>, usize) {
        let Some((known, answered)) = self.current() else { return (Vec::new(), 0) };
        let (typed, filters) = (self.typed(), self.filters());
        let rows = |kind| {
            let read = self.reads.get(&kind).and_then(Read::shown);
            read.map(|merged| merged.rows.as_slice())
        };
        let priority = rows(Kind::Authored)
            .zip(rows(Kind::Reviewing))
            .map(|(authored, reviewing)| Priority { authored, reviewing })
            .filter(|_| self.search.text.trim().is_empty());
        let mut groups = order::groups(&Scene {
            known,
            // It was read without what is typed, and a row cannot always be checked for checks.
            baseline: rows(Kind::Browse).filter(|_| typed.filters.checks.is_none()),
            priority,
            involvement: self.prefs.involvement,
            filters: &filters,
            text: &typed.text,
            answered,
        });
        for (_, rows) in &mut groups {
            for row in rows.iter_mut() {
                *row = self.dress(row);
            }
            rows.retain(|row| {
                let moved = self.changes.contains_key(&row.key());
                order::in_state(row.state, self.prefs.state)
                    && (!moved || query::fits(row, &filters, known.viewer(row).as_deref()))
            });
        }
        let searching = !typed.text.is_empty();
        order::sort(&mut groups, self.prefs.sort, searching, self.prefs.involvement, |row| {
            row.size() > 0 || self.stat(row).is_some()
        });
        let shown = groups.iter().map(|(_, rows)| rows.len()).sum();
        let mut lines = Vec::new();
        for (group, rows) in groups.into_iter().filter(|(_, rows)| !rows.is_empty()) {
            if self.prefs.involvement == Involvement::All {
                lines.push(Line::Heading(group, rows.len()));
            }
            lines.extend(rows.into_iter().map(Line::Row));
        }
        if shown > 0 {
            lines.push(Line::End);
        }
        (lines, shown)
    }

    /// Sorting by size needs every row's counts; otherwise only those on screen are asked for.
    pub fn measures_all(&self) -> bool {
        matches!(self.prefs.sort, Sort::Ready | Sort::Largest | Sort::Smallest)
    }
}

pub fn stats_key(
    environment: &str,
    project: &str,
    host: Option<&str>,
    repository: &str,
    number: i64,
) -> String {
    let (host, repository) = (host.unwrap_or_default().to_lowercase(), repository.to_lowercase());
    format!("{environment} {project} {host} {repository} {number}")
}

pub fn state(app: &App) -> &PrList {
    app.get::<PrList>()
}

pub fn state_mut(app: &mut App) -> &mut PrList {
    app.get_mut::<PrList>()
}

/// Works the lines out again. Call after anything they are made from has changed.
pub fn rebuild(app: &mut App) {
    let list = state_mut(app);
    let (lines, shown) = list.work_out();
    list.lines = lines;
    list.shown = shown;
    list.revision += 1;
}

/// Changes what the list shows, remembers it and asks for what is missing.
pub fn set_prefs(app: &mut App, tx: &mut Tx, edit: impl FnOnce(&mut Preferences)) {
    edit(&mut state_mut(app).prefs);
    let prefs = state(app).prefs.clone();
    prefs::store(app, &prefs);
    crate::load::sync(app, tx);
}

pub fn settle_changes(app: &mut App, rows: &[Row]) {
    changes::settle(&mut state_mut(app).changes, rows, now_ms());
}
