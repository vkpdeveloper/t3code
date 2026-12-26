//! Which list is open in which thread, what it holds and which row is lit.

use std::collections::HashMap;

use rune::{Key, KeyEvent, Tx};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::Store;

use crate::catalog::{self, Place, Scans};
use crate::edit::{Accepted, Edit, skill_instructions};
use crate::files::{self, Files};
use crate::fold::fold;
use crate::items::{self, Around, Item, Pick};
use crate::links::{self, Links};
use crate::pulls::{self, Pulls};
use crate::trigger::{Kind, Trigger, at_prompt_start, detect};
use crate::view;

#[derive(Default)]
pub struct Menus {
    by_thread: HashMap<ThreadRef, Menu>,
    pub links: Links,
    pub scans: Scans,
}

/// What the composer knows about its thread and draft that the store does not. The first three
/// come from the thread when they are None, so only a draft of a new thread has to say them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    /// The folder the agent works in.
    pub cwd: Option<String>,
    pub project: Option<String>,
    /// The provider instance that will answer.
    pub provider: Option<String>,
    /// The text answers an agent's question, which cannot tag tools, bots or machines.
    pub answering: bool,
    /// The draft holds more than text: files, images or other context.
    pub attached: bool,
    /// Whether `/secret`, `/fork`, `/clear` and the agent's `/compact` can run now.
    pub secret: bool,
    pub fork: bool,
    pub clear: bool,
    pub compact: bool,
    pub side_chat: SideChat,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SideChat {
    #[default]
    Unavailable,
    Available,
    /// `/side` is listed with why it cannot start one.
    Disabled(String),
}

#[derive(Default)]
pub struct Menu {
    context: Context,
    /// The text of the last update, to cut the edit from.
    text: String,
    pub open: Option<Trigger>,
    /// Closed with Escape, so typing on in the same word keeps it closed.
    dismissed: Option<(Kind, usize)>,
    pub items: Vec<Item>,
    /// Shown in place of the items when there are none.
    pub note: String,
    /// The lit item, when it is not the first.
    lit: Option<String>,
    catalog: Option<catalog::Catalog>,
    pub files: Files,
    pub pulls: Pulls,
    /// How many rows there is room for. It only shrinks once the server has answered, so the list
    /// stays put while results arrive.
    pub room: usize,
    /// Counts the times the list opened, so each has its own rows and scroll position.
    pub opened: u64,
    /// A skill's file is being read; its instructions replace this text.
    reading: bool,
}

impl Menu {
    pub fn shown(&self) -> bool {
        self.open.as_ref().is_some_and(|trigger| !self.items.is_empty() || !trigger.multiword())
    }

    pub fn lit(&self) -> usize {
        let at = |id: &String| self.items.iter().position(|item| item.id == *id);
        self.lit.as_ref().and_then(at).unwrap_or(0)
    }

    fn same_trigger(&self, trigger: &Trigger) -> bool {
        self.open.as_ref().is_some_and(|open| spot(open) == spot(trigger))
    }

    fn close(&mut self) {
        self.open = None;
        self.lit = None;
        self.catalog = None;
        self.pulls.close();
    }
}

fn spot(trigger: &Trigger) -> (Kind, usize) {
    (trigger.kind, trigger.range.start)
}

impl Menus {
    pub fn find(&mut self, thread: &ThreadRef) -> Option<&mut Menu> {
        self.by_thread.get_mut(thread)
    }

    /// The thread's list while it is open.
    pub fn open(&self, thread: &ThreadRef) -> Option<&Menu> {
        self.by_thread.get(thread).filter(|menu| menu.open.is_some())
    }
}

/// Tells the list what the thread and its draft allow. Cheap when nothing changed.
pub fn set_context(app: &mut App, thread: &ThreadRef, context: Context) {
    let menu = app.get_mut::<Menus>().by_thread.entry(thread.clone()).or_default();
    if menu.context == context {
        return;
    }
    menu.context = context;
    menu.catalog = None;
    if menu.open.is_some() {
        search(app, thread, false);
        rebuild(app, thread);
    }
}

/// Call after every change of the text or the caret (byte offsets). `edited` is false when only
/// the caret moved, which can close the list but never opens it.
pub fn update(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    text: &str,
    caret: usize,
    edited: bool,
) {
    let menus = app.get_mut::<Menus>();
    let found = detect(text, caret);
    if found.is_none() && !menus.by_thread.contains_key(thread) {
        return;
    }
    let menu = menus.by_thread.entry(thread.clone()).or_default();
    let found = found.or_else(|| menu.open.as_ref()?.continued(&menu.text, text, caret));
    if menu.text != text {
        text.clone_into(&mut menu.text);
    }
    let next = if edited {
        let dismissed = found.as_ref().map(spot).filter(|spot| menu.dismissed == Some(*spot));
        menu.dismissed = dismissed;
        found.filter(|_| dismissed.is_none())
    } else {
        found.filter(|trigger| menu.same_trigger(trigger))
    };
    let Some(next) = next else {
        menu.close();
        return;
    };
    if menu.open.as_ref() == Some(&next) && !edited {
        return;
    }
    let opened = !menu.same_trigger(&next);
    let searched = |trigger: &Trigger| trigger.query.trim().to_lowercase();
    if opened || menu.open.as_ref().map(searched) != Some(searched(&next)) {
        menu.lit = None;
    }
    if opened {
        menu.opened += 1;
        menu.catalog = None;
        menu.items.clear();
        // Files nearly always fill the list, so it opens at its full height.
        menu.room = if next.kind == Kind::Mention { view::ROWS } else { 0 };
    }
    menu.open = Some(next);
    if opened {
        load(app, thread);
    }
    search(app, thread, opened);
    rebuild(app, thread);
    view::reveal(app, tx, thread);
}

/// Forgets what Escape closed. Call when the draft is replaced or sent.
pub fn reset(app: &mut App, thread: &ThreadRef) {
    if let Some(menu) = app.get_mut::<Menus>().find(thread) {
        menu.close();
        menu.dismissed = None;
        menu.text.clear();
    }
}

/// Closes the list until another one is started, as Escape or a click elsewhere does.
pub fn dismiss(app: &mut App, thread: &ThreadRef) {
    if let Some(menu) = app.get_mut::<Menus>().find(thread) {
        menu.dismissed = menu.open.as_ref().map(spot).or(menu.dismissed);
        menu.close();
    }
}

pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Menus>().open(thread).is_some_and(Menu::shown)
}

/// A search can still be waiting for a matching name while the list is hidden.
pub fn active_kind(app: &App, thread: &ThreadRef) -> Option<Kind> {
    Some(app.get::<Menus>().open(thread)?.open.as_ref()?.kind)
}

/// Lights the row `by` places further, going round at the ends.
pub fn move_highlight(app: &mut App, tx: &mut Tx, thread: &ThreadRef, by: isize) {
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    if menu.open.is_none() || menu.items.is_empty() {
        return;
    }
    let next = (menu.lit() as isize + by).rem_euclid(menu.items.len() as isize);
    menu.lit = Some(menu.items[next as usize].id.clone());
    view::reveal(app, tx, thread);
}

/// Lights the row under a moving pointer.
pub fn light(app: &mut App, thread: &ThreadRef, id: &str) {
    if let Some(menu) = app.get_mut::<Menus>().find(thread)
        && menu.lit.as_deref() != Some(id)
    {
        menu.lit = Some(id.to_owned());
    }
}

/// Give the editor's keys here first. True when the list used the key.
pub fn on_key(app: &mut App, tx: &mut Tx, thread: &ThreadRef, event: &KeyEvent) -> bool {
    let Some(menu) = app.get::<Menus>().open(thread) else { return false };
    if !menu.shown() {
        return false;
    }
    let any = !menu.items.is_empty();
    let mods = event.mods;
    let plain = !(mods.shift || mods.cmd || mods.alt || mods.ctrl || mods.logo);
    match event.key {
        Key::Escape => dismiss(app, thread),
        Key::Up if plain && any => move_highlight(app, tx, thread, -1),
        Key::Down if plain && any => move_highlight(app, tx, thread, 1),
        Key::Enter | Key::Tab if !mods.shift && any => accept(app, tx, thread),
        _ => return false,
    }
    true
}

/// Takes the lit suggestion: emits [`Accepted`] with the edit to make.
pub fn accept(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(menu) = app.get::<Menus>().open(thread) else { return };
    if let Some(item) = menu.items.get(menu.lit()) {
        let id = item.id.clone();
        accept_item(app, tx, thread, &id);
    }
}

pub fn accept_item(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &str) {
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    let Some(trigger) = &menu.open else { return };
    let Some(item) = menu.items.iter().find(|item| item.id == id) else { return };
    let mut range = trigger.range.clone();
    let (text, pill, action) = match item.pick.clone() {
        Pick::Nothing => return,
        Pick::Text { text, pill } => (text, pill, None),
        Pick::Action(action) => (String::new(), None, Some(action)),
        Pick::Instructions(path) => return read_skill(app, thread, path),
    };
    // The space that is already there is used rather than doubled.
    if text.ends_with(' ') && menu.text[range.end..].starts_with(' ') {
        range.end += 1;
    }
    let edit = Edit { replaces: menu.text[range.clone()].to_owned(), range, text, pill, action };
    menu.close();
    app.emit(tx, Accepted { thread: thread.clone(), edit });
}

/// `:skill` types out the skill's file. The list stays until it is read, so a failure loses
/// nothing.
fn read_skill(app: &mut App, thread: &ThreadRef, path: String) {
    let Some((cwd, ..)) = place(app, thread) else { return };
    let connected = app.environments.contains_key(&thread.environment);
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    let Some(range) = menu.open.as_ref().map(|open| open.range.clone()) else { return };
    let (Some(cwd), false, true) = (cwd, menu.reading, connected) else { return };
    menu.reading = true;
    let replaces = menu.text[range.clone()].to_owned();
    let payload = json!({ "cwd": cwd, "relativePath": path });
    let asked = thread.clone();
    app.call(&thread.environment, "projects.readFile", payload, move |app, tx, reply| {
        let whole = reply.ok().filter(|file| file["truncated"] != true && file["exists"] != false);
        let text = whole.and_then(|file| skill_instructions(file["contents"].as_str()?));
        let Some(menu) = app.get_mut::<Menus>().find(&asked) else { return };
        menu.reading = false;
        let Some(text) = text else {
            let words = "Couldn't insert skill instructions. Choose a complete, readable local \
                         skill file.";
            let toast = t3_ui::Toast::error(t(app, words, &[]));
            return t3_ui::toast(app, tx, toast);
        };
        // Typed over since then.
        if menu.text.get(range.clone()) != Some(&*replaces) {
            return;
        }
        menu.close();
        let edit = Edit { range, replaces, text, pill: None, action: None };
        app.emit(tx, Accepted { thread: asked, edit });
    });
}

/// The thread's folder, project and provider instance.
fn place(
    app: &App,
    thread: &ThreadRef,
) -> Option<(Option<String>, Option<String>, Option<String>)> {
    let context = &app.get::<Menus>().by_thread.get(thread)?.context;
    let store = app.get::<Store>();
    let found = store.thread(thread);
    let project = context.project.clone().or_else(|| Some(found?.project_id.to_string()));
    let cwd = context.cwd.clone().or_else(|| found?.worktree_path.clone()).or_else(|| {
        let project = store.project(&thread.environment, project.as_ref()?)?;
        Some(project.workspace_root.clone())
    });
    let provider = context.provider.clone().or_else(|| {
        let found = found?;
        let chosen = &found.model_selection.instance_id;
        let id = if chosen.is_empty() { &found.provider_instance_id } else { chosen };
        Some(id.to_string())
    });
    Some((cwd, project, provider))
}

/// What a list needs from the server once, when it opens.
fn load(app: &mut App, thread: &ThreadRef) {
    let Some(kind) = app.get::<Menus>().open(thread).and_then(|m| Some(m.open.as_ref()?.kind))
    else {
        return;
    };
    match kind {
        Kind::Mention => links::load(app, &thread.environment),
        Kind::Command | Kind::Skill => {
            if let Some((Some(cwd), _, Some(provider))) = place(app, thread) {
                let environment = thread.environment.clone();
                catalog::scan(app, Place { environment, provider, cwd });
            }
        }
        Kind::PullRequest => {}
    }
}

/// Asks the server for what the query needs.
fn search(app: &mut App, thread: &ThreadRef, opened: bool) {
    let Some(trigger) = app.get::<Menus>().open(thread).and_then(|menu| menu.open.clone()) else {
        return;
    };
    let Some((cwd, project, _)) = place(app, thread) else { return };
    match trigger.kind {
        Kind::Mention => files::search(app, thread, cwd, trigger.search(), opened),
        Kind::PullRequest => {
            let repository =
                project.and_then(|project| pulls::repository(app, &thread.environment, &project));
            pulls::search(app, thread, repository, &trigger.query, opened);
        }
        Kind::Command | Kind::Skill => {}
    }
}

/// Builds every open list of this kind again, after what it draws from changed.
pub fn refresh(app: &mut App, kind: Kind) {
    let mut stale = Vec::new();
    for (thread, menu) in &mut app.get_mut::<Menus>().by_thread {
        if menu.open.as_ref().is_some_and(|open| open.kind == kind) {
            menu.catalog = None;
            stale.push(thread.clone());
        }
    }
    for thread in stale {
        rebuild(app, &thread);
    }
}

pub fn rebuild(app: &mut App, thread: &ThreadRef) {
    let Some(trigger) = app.get::<Menus>().open(thread).and_then(|menu| menu.open.clone()) else {
        return;
    };
    if matches!(trigger.kind, Kind::Command | Kind::Skill) {
        read_catalog(app, thread);
    }
    let (mut items, note) = build(app, thread, &trigger);
    let connected = app.environments.contains_key(&thread.environment);
    if let Some(menu) = app.get_mut::<Menus>().find(thread) {
        let waiting = connected
            && match trigger.kind {
                Kind::Mention => menu.files.is_pending(),
                Kind::PullRequest => menu.pulls.is_pending(),
                Kind::Command | Kind::Skill => false,
            };
        if trigger.multiword() {
            let Some(active) = menu.open.as_mut() else { return };
            let named = |words: &str| {
                let folded = fold(words);
                items.iter().any(|item| item.matches_name(&folded))
            };
            if !active.settle(waiting, named) {
                menu.close();
                return;
            }
            if active.search() != trigger.search() {
                search(app, thread, false);
                return rebuild(app, thread);
            }
            let typed = fold(&trigger.query);
            items.retain(|item| item.matches_name(&typed));
        }
        menu.room = if waiting { menu.room.max(items.len()) } else { items.len() };
        menu.items = items;
        menu.note = note;
    }
}

fn read_catalog(app: &mut App, thread: &ThreadRef) {
    if app.get::<Menus>().by_thread.get(thread).is_none_or(|menu| menu.catalog.is_some()) {
        return;
    }
    let Some((cwd, _, provider)) = place(app, thread) else { return };
    let provider = provider.unwrap_or_default();
    let found = catalog::read(app, &thread.environment, &provider, cwd.as_deref());
    if let Some(menu) = app.get_mut::<Menus>().find(thread) {
        menu.catalog = Some(found);
    }
}

fn build(app: &App, thread: &ThreadRef, trigger: &Trigger) -> (Vec<Item>, String) {
    let Some(menu) = app.get::<Menus>().open(thread) else { return Default::default() };
    let query = trigger.search().trim();
    let none = catalog::Catalog::default();
    let catalog = menu.catalog.as_ref().unwrap_or(&none);
    let or_waiting =
        |waiting: bool, wait: &str, empty: &str| t(app, if waiting { wait } else { empty }, &[]);
    let scanning = "Searching workspace skills...";
    match trigger.kind {
        Kind::Mention => {
            let items = items::mentions(app, thread, &menu.context, &menu.files.entries(), query);
            let wait = "Searching workspace files...";
            let empty = "No matching files or folders.";
            (items, or_waiting(menu.files.is_pending(), wait, empty))
        }
        Kind::Command => {
            let rest = menu.text.get(trigger.range.end..).unwrap_or_default();
            let at_start = at_prompt_start(&menu.text, trigger);
            let around = Around { at_start, alone: at_start && rest.trim().is_empty() };
            let items = items::commands(app, &menu.context, catalog, around, query);
            (items, or_waiting(catalog.scanning, scanning, "No matching command."))
        }
        Kind::Skill => {
            let typed_out = menu.text[trigger.range.start..].starts_with(':');
            let items = items::skills(app, catalog, typed_out, query);
            let empty = "No skills found. Try / to browse provider commands.";
            (items, or_waiting(catalog.scanning, scanning, empty))
        }
        Kind::PullRequest => {
            let repository = place(app, thread)
                .and_then(|(_, project, _)| pulls::repository(app, &thread.environment, &project?));
            let Some(repository) = repository else {
                let none = "Pull requests are not available for this project.";
                return (Vec::new(), t(app, none, &[]));
            };
            let linked = pulls::linked(app.get::<Store>().thread(thread).map(|t| &**t));
            let items = items::pull_requests(menu.pulls.matches(&linked), &repository.name);
            let note = if menu.pulls.is_pending() {
                t(app, "Finding pull request...", &[])
            } else if menu.pulls.failed() {
                t(app, "Pull requests could not be read for this project.", &[])
            } else if query.is_empty() {
                t(app, "No pull requests found in this repository.", &[])
            } else {
                t!(app, "No pull request matches {query}.", query = query)
            };
            (items, note)
        }
    }
}

pub fn disconnected(app: &mut App, environment: &t3_core::EnvironmentId) {
    links::disconnected(app, environment);
    catalog::disconnected(app, environment);
    for (thread, menu) in &mut app.get_mut::<Menus>().by_thread {
        if thread.environment == *environment {
            menu.files.lost();
            menu.pulls.lost();
            menu.reading = false;
        }
    }
    refresh(app, Kind::Mention);
}
