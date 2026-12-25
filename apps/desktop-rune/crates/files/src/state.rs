//! Each workspace's browser: what is loaded, shown, selected and being named.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::time::Duration;

use rune::{TextEdit, Tx};
use rune_kit::list_nav::TypeAhead;
use t3_core::{App, EnvironmentId, Subscription, ThreadRef};
use t3_prefs::ui_state;
use t3_store::Store;

use crate::changes::Changes;
use crate::selection::Selection;
use crate::shift::{self, Shown};
use crate::tree::{Path, Row, Tree, position};
use crate::{load, path};

/// A folder on some machine whose files are shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Root {
    pub environment: EnvironmentId,
    pub cwd: Path,
}

#[derive(Default)]
pub struct Files {
    pub browsers: HashMap<Root, Browser>,
    /// The folder each breadcrumb menu was taken to, by the menu's key.
    pub drilled: HashMap<String, Path>,
}

#[derive(Default)]
pub struct Search {
    pub edit: TextEdit,
    /// What came back for the query, open all the way.
    pub found: Option<Tree>,
    pub truncated: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// Tells the latest question's answer from older ones.
    pub asked: u64,
}

impl Search {
    pub fn query(&self) -> String {
        self.edit.text.trim().chars().take(256).collect()
    }
}

pub enum Name {
    /// Of what is at this path.
    Existing(Path),
    New {
        parent: Path,
        folder: bool,
    },
}

/// A name being typed in the tree.
pub struct Naming {
    pub name: Name,
    pub edit: TextEdit,
    pub error: Option<String>,
    pub saving: bool,
}

/// Blocks of rows on the move, from the rows before to `Browser::rows`.
struct Shift {
    shown: Vec<Shown>,
    from: Vec<Row>,
    anchor: Option<Path>,
    /// False once it was turned around: what arrived is leaving again.
    forward: bool,
}

pub struct Browser {
    pub root: Root,
    /// The thread it was last shown for, which gets what is opened from it.
    pub thread: ThreadRef,
    /// How many panels show it. Nothing loads while none do.
    pub panels: usize,
    /// Whether the files are on this machine, so they can be changed directly.
    pub local: bool,
    pub tree: Tree,
    pub search: Search,
    pub rows: Vec<Row>,
    shift: Option<Shift>,
    /// Counts changes to the rows, so the list knows when to read its keys again.
    pub version: u64,
    /// The list items on screen. The first item is the space above the rows.
    pub visible: Range<usize>,
    pub selection: Selection,
    pub type_ahead: TypeAhead,
    /// None until the server has said.
    pub changes: Option<Changes>,
    pub naming: Option<Naming>,
    /// The folder a drag is over.
    pub drop_on: Option<Path>,
    /// Whether everything that could be opened is. None when there are no folders.
    pub all_open: Option<bool>,
    /// Folders open as they are found, after "Expand all folders".
    pub opens_all: bool,
    /// A path to select and scroll to once the folders above it are loaded.
    pub reveal: Option<Path>,
    pub requests: usize,
    pub waiting: VecDeque<Path>,
    pub status: Option<Subscription>,
    /// The last thing the agent did that may have changed files.
    pub last_work: Option<String>,
}

/// How changed rows get to their places.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Land {
    Glide,
    AtOnce,
}

/// The first list item: space above the rows, which holds still while the first row moves.
pub const TOP: &str = "files-top";

impl Browser {
    pub fn new(root: Root, thread: ThreadRef, local: bool, open: Vec<Path>) -> Self {
        let mut tree = Tree::default();
        tree.open.extend(open);
        Self {
            root,
            thread,
            panels: 0,
            local,
            tree,
            search: Search::default(),
            rows: Vec::new(),
            shift: None,
            version: 0,
            visible: 0..1,
            selection: Selection::default(),
            type_ahead: TypeAhead::default(),
            changes: None,
            naming: None,
            drop_on: None,
            all_open: None,
            opens_all: false,
            reveal: None,
            requests: 0,
            waiting: VecDeque::new(),
            status: None,
            last_work: None,
        }
    }

    /// The tree on screen: the search results while there are some.
    pub fn shown_tree(&self) -> &Tree {
        self.search.found.as_ref().unwrap_or(&self.tree)
    }

    pub fn shown_tree_mut(&mut self) -> &mut Tree {
        self.search.found.as_mut().unwrap_or(&mut self.tree)
    }

    pub fn item_count(&self) -> usize {
        1 + self.shift.as_ref().map_or(self.rows.len(), |shift| shift.shown.len())
    }

    /// What the list draws at `index`; None is the space at the top.
    pub fn item(&self, index: usize) -> Option<Item<'_>> {
        let index = index.checked_sub(1)?;
        match &self.shift {
            None => self.rows.get(index).map(Item::Row),
            Some(shift) => shift.shown.get(index).map(|shown| match shown {
                Shown::Row(row) => Item::Row(row),
                Shown::Block(block) => Item::Block {
                    rows: &block.rows,
                    open: block.open,
                    leaving: block.arriving != shift.forward,
                },
            }),
        }
    }

    pub fn cursor_row(&self) -> Option<&Row> {
        position(&self.rows, self.selection.cursor()?).map(|at| &self.rows[at])
    }
}

fn is_all_open(tree: &Tree) -> Option<bool> {
    let mut folders = tree.all_folders().peekable();
    folders.peek()?;
    Some(folders.all(|folder| tree.open.contains(folder) || is_link(tree, folder)))
}

/// Whether `folder` is drawn as part of its only child's row, so it is never opened itself.
fn is_link(tree: &Tree, folder: &Path) -> bool {
    tree.chain_end(folder, false) != *folder
}

pub enum Item<'a> {
    Row(&'a Row),
    /// Rows arriving or leaving together, and whether they take up room.
    Block {
        rows: &'a [Row],
        open: bool,
        leaving: bool,
    },
}

pub fn browser<'a>(app: &'a App, root: &Root) -> Option<&'a Browser> {
    app.get::<Files>().browsers.get(root)
}

pub fn browser_mut<'a>(app: &'a mut App, root: &Root) -> Option<&'a mut Browser> {
    app.get_mut::<Files>().browsers.get_mut(root)
}

/// The folder a thread works in, and its project's name.
pub fn root_of(app: &App, thread: &ThreadRef) -> Option<(Root, String)> {
    let store = app.try_get::<Store>()?;
    let shown = store.thread(thread)?;
    let project = store.project(&thread.environment, &shown.project_id)?;
    let cwd = shown.worktree_path.as_deref().unwrap_or(&project.workspace_root);
    let root = Root { environment: thread.environment.clone(), cwd: cwd.into() };
    Some((root, project.title.clone()))
}

/// How long a block takes to land: `motion::LAYOUT` plus a little.
const SETTLED: Duration = Duration::from_millis(480);
/// A block has to be drawn shut once before it can open from there.
const DRAWN: Duration = Duration::from_millis(20);

/// Works out the rows again and moves the list to them.
pub fn rebuild(app: &mut App, tx: &mut Tx, root: &Root, land: Land) {
    let Some(browser) = browser_mut(app, root) else { return };
    let draft = browser.naming.as_ref().and_then(|naming| match &naming.name {
        Name::New { parent, folder } => Some((&**parent, *folder)),
        Name::Existing(_) => None,
    });
    let rows = browser.shown_tree().rows(draft);
    browser.all_open = is_all_open(browser.shown_tree());
    browser.selection.follow(&rows);
    if rows == browser.rows {
        return;
    }
    browser.version += 1;
    let version = browser.version;
    let old = std::mem::replace(&mut browser.rows, rows);
    let rows = &browser.rows;

    let same_keys =
        |a: &[Row], b: &[Row]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.key == b.key);
    match &mut browser.shift {
        // The same folder again before it landed: turn around from where it is.
        Some(shift) if land == Land::Glide && same_keys(rows, &shift.from) => {
            shift.from = old;
            shift.forward = !shift.forward;
            refresh_rows(&mut shift.shown, rows);
            open_blocks(shift, tx);
            settle(app, root, version, SETTLED);
            return;
        }
        // The same rows with something new to say.
        Some(shift) if same_keys(rows, &old) => {
            refresh_rows(&mut shift.shown, rows);
            tx.animated();
            // The timer that would have landed them went by the version.
            open_blocks(shift, tx);
            settle(app, root, version, SETTLED);
            return;
        }
        _ => browser.shift = None,
    }
    let plan = (land == Land::Glide && !old.is_empty())
        .then(|| shift::plan(&old, rows, browser.visible.clone()))
        .flatten();
    let Some(mut plan) = plan else {
        match land {
            Land::Glide => tx.animated(),
            Land::AtOnce => tx.instant(),
        }
        return;
    };
    if plan.shown.iter().any(|shown| matches!(shown, Shown::Block(block) if !block.arriving)) {
        // The block takes the place of rows on screen, so for one frame everything looks as before.
        refresh_rows(&mut plan.shown, &old);
        tx.instant();
    } else {
        tx.animated();
    }
    // At the top of the list the top holds still, however many folders open at once.
    let anchor = plan.anchor.filter(|_| !browser.visible.contains(&0));
    browser.shift = Some(Shift { shown: plan.shown, from: old, anchor, forward: true });
    let at = root.clone();
    t3_ui::after(app, DRAWN, move |app, tx| {
        let Some(browser) = browser_mut(app, &at).filter(|browser| browser.version == version)
        else {
            return tx.live_only();
        };
        if let Some(shift) = &mut browser.shift {
            refresh_rows(&mut shift.shown, &browser.rows);
            open_blocks(shift, tx);
        }
    });
    settle(app, root, version, DRAWN + SETTLED);
}

fn open_blocks(shift: &mut Shift, tx: &mut Tx) {
    for shown in &mut shift.shown {
        if let Shown::Block(block) = shown {
            block.open = block.arriving == shift.forward;
        }
    }
    // Also what lets rows of a virtual list glide at all, rather than land.
    tx.keep_on_screen(shift.anchor.as_deref().unwrap_or(TOP));
    tx.animated();
}

/// Gives rows already on screen what the new ones say, such as that a folder is open.
fn refresh_rows(shown: &mut [Shown], rows: &[Row]) {
    let rows: HashMap<&str, &Row> = rows.iter().map(|row| (&*row.key, row)).collect();
    let on_screen = shown.iter_mut().flat_map(|shown| match shown {
        Shown::Row(row) => std::slice::from_mut(row),
        Shown::Block(block) => block.rows.as_mut_slice(),
    });
    for row in on_screen {
        if let Some(new) = rows.get(&*row.key) {
            *row = (*new).clone();
        }
    }
}

/// Swaps the blocks for separate rows once they have landed, which looks the same.
fn settle(app: &App, root: &Root, version: u64, delay: Duration) {
    let root = root.clone();
    t3_ui::after(app, delay, move |app, tx| {
        let browser = browser_mut(app, &root);
        let Some(browser) = browser.filter(|b| b.version == version && b.shift.is_some()) else {
            return tx.live_only();
        };
        browser.shift = None;
        browser.version += 1;
        tx.instant();
        load::load_visible(app, &root);
    });
}

/// Opens or closes a folder's row.
pub fn set_open(app: &mut App, tx: &mut Tx, root: &Root, folder: &str, open: bool) {
    let Some(browser) = browser_mut(app, root) else { return };
    let searching = browser.search.found.is_some();
    let tree = browser.shown_tree_mut();
    if open {
        tree.open.insert(folder.into());
        let ignored = tree.find(folder).is_some_and(|entry| entry.ignored);
        let end = tree.chain_end(&folder.into(), ignored);
        tree.open.insert(end);
        // Asking again is how a folder that failed is retried.
        if let Some(listing) = tree.folders.get_mut(folder) {
            listing.error = None;
        }
    } else {
        tree.open.remove(folder);
        browser.opens_all = false;
    }
    rebuild(app, tx, root, Land::Glide);
    if !searching {
        remember_open(app, root);
        if open {
            load::request_if_needed(app, root, folder);
        }
    }
}

pub fn set_all_open(app: &mut App, tx: &mut Tx, root: &Root, open: bool) {
    let Some(browser) = browser_mut(app, root) else { return };
    let searching = browser.search.found.is_some();
    browser.opens_all = open && !searching;
    let tree = browser.shown_tree_mut();
    if open {
        let folders: Vec<Path> = tree.all_folders().cloned().collect();
        tree.open.extend(folders);
    } else {
        tree.open.clear();
    }
    rebuild(app, tx, root, Land::Glide);
    load::load_visible(app, root);
    if !searching {
        remember_open(app, root);
    }
}

/// Selects `path` and brings it into view, opening and loading what is above it.
pub fn reveal(app: &mut App, tx: &mut Tx, root: &Root, target: &str) {
    let Some(browser) = browser_mut(app, root) else { return };
    if target.is_empty() || target.starts_with(['/', '~']) {
        return;
    }
    browser.search.edit = TextEdit::default();
    browser.search.found = None;
    browser.tree.open_above(target);
    browser.reveal = Some(target.into());
    rebuild(app, tx, root, Land::Glide);
    for folder in std::iter::once("").chain(path::ancestors(target)) {
        load::request_if_needed(app, root, folder);
    }
    finish_reveal(app, tx, root);
    remember_open(app, root);
}

/// Goes to the revealed path if its row is there by now.
pub fn finish_reveal(app: &mut App, tx: &mut Tx, root: &Root) {
    let Some(browser) = browser_mut(app, root) else { return };
    let Some(target) = &browser.reveal else { return };
    if let Some(at) = position(&browser.rows, target) {
        let row = &browser.rows[at];
        tx.scroll_center_in(crate::view::SCROLLER, &*row.key);
        let shown = row.path.clone();
        browser.selection.only(shown);
        browser.reveal = None;
    } else if browser.requests == 0 && browser.waiting.is_empty() {
        // Everything above it is loaded and it is not there.
        browser.reveal = None;
    }
}

const OPEN_KEY: &str = "files.open";
const MAX_ROOTS: usize = 20;
const MAX_OPEN: usize = 100;

/// Open folders by workspace, the latest last.
type Remembered = Vec<(String, Vec<String>)>;

fn storage_key(root: &Root) -> String {
    format!("{}:{}", root.environment, root.cwd)
}

pub fn remembered_open(app: &App, root: &Root) -> Vec<Path> {
    let key = storage_key(root);
    let all: Remembered = ui_state::get(app, OPEN_KEY).unwrap_or_default();
    let open = all.into_iter().find(|(root, _)| *root == key).map(|(_, open)| open);
    open.unwrap_or_default().into_iter().map(Path::from).collect()
}

fn remember_open(app: &mut App, root: &Root) {
    let Some(browser) = browser(app, root) else { return };
    let mut open: Vec<String> = browser.tree.open.iter().map(|path| path.to_string()).collect();
    // The ones nearest the workspace matter most.
    open.sort_by_cached_key(|path| (path.matches('/').count(), path.clone()));
    open.truncate(MAX_OPEN);
    let key = storage_key(root);
    let mut all: Remembered = ui_state::get(app, OPEN_KEY).unwrap_or_default();
    all.retain(|(root, _)| *root != key);
    if !open.is_empty() {
        all.push((key, open));
    }
    let extra = all.len().saturating_sub(MAX_ROOTS);
    all.drain(..extra);
    ui_state::set(app, OPEN_KEY, &all);
}
