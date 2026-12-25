//! What the palette shows, and moving between its pages.

use std::collections::HashMap;
use std::time::Duration;

use rune::{TextEdit, Tx};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_store::Id;

use crate::add_project::{CloneOf, Hosts, Source};
use crate::browse::Listing;
use crate::content::Content;
use crate::files::Files;
use crate::item::Row;
use crate::threads::{Index, MessageHit};
use crate::{browse, content, files, pages, paths, search};

pub const FIELD: &str = "palette-field";
pub const LIST: &str = "palette-list";

/// What a chosen folder is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    AddProject,
    Clone(CloneOf),
    /// The folder one thread works in.
    Thread(ThreadRef),
    /// The folder a project is.
    Project(Id),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Root,
    NewThreadIn,
    Bots,
    Snooze(ThreadRef),
    Environments,
    Sources(EnvironmentId),
    Repository(EnvironmentId, Source),
    Folder(EnvironmentId, Purpose),
    NewProject(EnvironmentId),
    Files,
    Content,
}

pub struct Level {
    pub page: Page,
    /// What was typed on it, for coming back.
    pub typed: String,
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub input: TextEdit,
    pub levels: Vec<Level>,
    pub rows: Vec<Row>,
    /// The highlighted row.
    pub at: Option<usize>,
    /// Someone put the highlight there, so rows that come later do not take it.
    pub moved: bool,
    /// Goes up with every edit and page, so late answers know they are late.
    pub turn: u64,
    /// Goes up with every page, so work that was sent ends where it began, whatever is typed since.
    pub visit: u64,
    pub index: Index,
    pub messages: Vec<MessageHit>,
    /// Machines still looking for messages.
    pub searching: usize,
    pub listing: Listing,
    pub files: Files,
    pub content: Content,
    pub hosts: HashMap<EnvironmentId, Hosts>,
    pub bots: HashMap<EnvironmentId, crate::bots::Bots>,
    /// Something was sent and its answer decides what comes next.
    pub working: bool,
}

pub fn palette(app: &App) -> &Palette {
    app.get::<Palette>()
}

pub fn palette_mut(app: &mut App) -> &mut Palette {
    app.get_mut::<Palette>()
}

impl Palette {
    pub fn page(&self) -> &Page {
        self.levels.last().map_or(&Page::Root, |level| &level.page)
    }

    pub fn typed(&self) -> &str {
        &self.input.text
    }

    pub fn has_parent(&self) -> bool {
        self.levels.len() > 1
    }

    fn write(&mut self, text: &str) {
        self.input.replace_text(text);
        self.input.set_caret(text.len());
    }

    fn choices(&self) -> impl DoubleEndedIterator<Item = usize> {
        let rows = self.rows.iter().enumerate();
        rows.filter(|(_, row)| row.is_choice()).map(|(at, _)| at)
    }

    /// Whether the first row is highlighted as soon as it is there. Not where Enter acts on what
    /// was typed.
    fn leads_with_first(&self) -> bool {
        !matches!(self.page(), Page::Folder(..) | Page::Repository(..) | Page::NewProject(_))
    }

    /// Takes new rows. The highlight goes to the first, or stays on the row someone chose.
    pub fn show_rows(&mut self, rows: Vec<Row>, edited: bool) {
        let held = self.at.and_then(|at| self.rows.get(at)).map(|row| row.key().to_owned());
        self.rows = rows;
        self.moved &= !edited;
        let kept = held
            .filter(|_| self.moved)
            .and_then(|key| self.choices().find(|at| self.rows[*at].key() == key));
        let first = || self.choices().next().filter(|_| self.leads_with_first());
        self.at = kept.or_else(first);
    }

    pub fn step(&mut self, by: isize) {
        let choices: Vec<usize> = self.choices().collect();
        if choices.is_empty() {
            return;
        }
        let count = choices.len() as isize;
        let now = self.at.and_then(|at| choices.iter().position(|choice| *choice == at));
        let next = match now {
            None if by > 0 => 0,
            None => count - 1,
            // One step wraps around, a page stops at the end.
            Some(now) if by.abs() == 1 => (now as isize + by).rem_euclid(count),
            Some(now) => (now as isize + by).clamp(0, count - 1),
        };
        self.at = Some(choices[next as usize]);
        self.moved = true;
    }
}

/// Opens the palette at a page, with `typed` in its field.
pub fn open_at(app: &mut App, tx: &mut Tx, page: Page, typed: &str) {
    let state = palette_mut(app);
    state.open = true;
    state.levels = vec![Level { page, typed: String::new() }];
    state.messages.clear();
    state.write(typed);
    arrive(app, tx);
}

/// Opens it, or closes it when this is the page it is on.
pub fn toggle(app: &mut App, tx: &mut Tx, page: Page) {
    let state = palette(app);
    if !state.open {
        return open_at(app, tx, page, "");
    }
    let searching_files = matches!(state.levels[0].page, Page::Files | Page::Content);
    if page == Page::Root && searching_files {
        return open_at(app, tx, page, "");
    }
    if *state.page() == page || page == Page::Root {
        return close(app, tx);
    }
    push(app, tx, page, "");
}

pub fn close(app: &mut App, tx: &mut Tx) {
    let state = palette_mut(app);
    state.open = false;
    state.turn += 1;
    state.visit += 1;
    state.searching = 0;
    state.working = false;
    state.content.stop();
    tx.animated();
}

pub fn push(app: &mut App, tx: &mut Tx, page: Page, typed: &str) {
    let state = palette_mut(app);
    let before = state.input.text.clone();
    if let Some(level) = state.levels.last_mut() {
        level.typed = before;
    }
    state.levels.push(Level { page, typed: String::new() });
    state.write(typed);
    arrive(app, tx);
}

/// Goes back a page, or closes from the first.
pub fn back(app: &mut App, tx: &mut Tx) {
    let state = palette_mut(app);
    if !state.has_parent() {
        return close(app, tx);
    }
    state.levels.pop();
    let typed = state.levels.last().map(|level| level.typed.clone()).unwrap_or_default();
    state.write(&typed);
    arrive(app, tx);
}

fn arrive(app: &mut App, tx: &mut Tx) {
    let state = palette_mut(app);
    state.visit += 1;
    state.working = false;
    state.at = None;
    pages::arrive(app);
    edited(app, tx);
    tx.focus_when_shown(FIELD, false);
    tx.animated();
}

/// Puts text in the field as if it was typed.
pub fn retype(app: &mut App, tx: &mut Tx, text: &str) {
    palette_mut(app).write(text);
    edited(app, tx);
}

/// The text or the page changed: new rows now, and whatever a server knows when it answers.
pub fn edited(app: &mut App, tx: &mut Tx) {
    if follow_text(app, tx) {
        return;
    }
    palette_mut(app).turn += 1;
    let page = palette(app).page().clone();
    match &page {
        Page::Root => search::ask(app),
        Page::Folder(environment, _) => browse::ask(app, environment),
        Page::Files => files::ask(app),
        Page::Content => content::ask(app),
        _ => {}
    }
    refresh(app, true);
    if palette(app).at.is_some() {
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    }
}

/// A path typed on the first page browses folders, and searching goes on once it is no path.
/// True when that opened the other page.
fn follow_text(app: &mut App, tx: &mut Tx) -> bool {
    let typed = palette(app).typed().to_owned();
    let is_path = paths::is_path(&typed);
    let state = palette_mut(app);
    let from_root = matches!(state.levels.as_slice(), [first, _] if first.page == Page::Root);
    match state.page() {
        Page::Root if is_path => {
            let Some(home) = search::home_machine(app) else { return false };
            palette_mut(app).write("");
            browse::forget(app);
            push(app, tx, Page::Folder(home, Purpose::AddProject), &typed);
        }
        Page::Folder(_, Purpose::AddProject) if !is_path && from_root => {
            state.levels.pop();
            arrive(app, tx);
        }
        _ => return false,
    }
    true
}

/// Draws the rows again from what is known now.
pub fn refresh(app: &mut App, edited: bool) {
    if !palette(app).open {
        return;
    }
    let mut index = std::mem::take(&mut palette_mut(app).index);
    index.update(app.get::<t3_store::Store>());
    palette_mut(app).index = index;
    let rows = pages::rows(app);
    palette_mut(app).show_rows(rows, edited);
}

/// Something is on its way whose answer decides what comes next. Hand the result to [`finish`].
pub fn begin(app: &mut App) -> u64 {
    let state = palette_mut(app);
    state.working = true;
    state.visit
}

/// Ends the wait for an answer. False when the page it was for is gone.
pub fn finish(app: &mut App, visit: u64) -> bool {
    let state = palette_mut(app);
    let here = state.open && state.visit == visit;
    state.working &= !here;
    here
}

/// Runs `then` once typing has paused, unless something else was typed or opened since.
pub fn settled(app: &App, delay: u64, then: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
    let turn = palette(app).turn;
    t3_ui::after(app, Duration::from_millis(delay), move |app, tx| {
        if palette(app).open && palette(app).turn == turn {
            then(app, tx);
        }
    });
}

/// The folder the open thread works in.
pub struct Place {
    pub environment: EnvironmentId,
    pub thread: ThreadRef,
    pub folder: String,
    pub title: String,
}

pub fn place(app: &App) -> Option<Place> {
    let Route::Thread(thread) = &app.route else { return None };
    let store = app.get::<t3_store::Store>();
    let row = store.thread(thread)?;
    let project = store.project(&thread.environment, &row.project_id)?;
    let folder = row.worktree_path.as_ref().map(|path| path.to_string());
    Some(Place {
        environment: thread.environment.clone(),
        thread: thread.clone(),
        folder: folder.unwrap_or_else(|| project.workspace_root.clone()),
        title: project.title.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Group, Item, Lead, rows};

    fn listed(keys: &[&str]) -> Vec<Row> {
        let item = |key: &&str| Item::new(*key, *key, Lead::Icon(t3_ui::Icon::Search), |_, _| {});
        rows(vec![Group::new("all", "All", keys.iter().map(item).collect())])
    }

    fn highlighted(state: &Palette) -> Option<&str> {
        state.at.map(|at| state.rows[at].key())
    }

    #[test]
    fn the_highlight_stays_only_where_someone_put_it() {
        let mut state = Palette::default();
        state.show_rows(listed(&["a", "b"]), true);
        assert_eq!(highlighted(&state), Some("a"));
        state.show_rows(listed(&["late", "a", "b"]), false);
        assert_eq!(highlighted(&state), Some("late"));
        state.step(-1);
        assert_eq!(highlighted(&state), Some("b"));
        state.show_rows(listed(&["b", "late", "a"]), false);
        assert_eq!(highlighted(&state), Some("b"));
        state.show_rows(listed(&["late", "b"]), true);
        assert_eq!(highlighted(&state), Some("late"));
        state.step(1);
        state.step(1);
        assert_eq!(highlighted(&state), Some("late"));
    }
}
