//! Which rows each page has, and what its field says.

use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::Icon;

use crate::add_project::{self as add, Source};
use crate::item::{Group, Item, Lead, Row, rows as grouped};
use crate::rank::Query;
use crate::state::{Page, Purpose, palette, place};
use crate::{bots, browse, content, files, new_thread as start, search, snoozes};

/// A page was opened: ask for what it needs beyond what was typed.
pub fn arrive(app: &mut App) {
    match palette(app).page().clone() {
        Page::Root => bots::follow(app),
        Page::Sources(environment) => add::discover(app, &environment),
        _ => {}
    }
}

pub fn rows(app: &App) -> Vec<Row> {
    let state = palette(app);
    let typed = state.typed();
    match state.page() {
        Page::Root => search::page(app, typed),
        Page::NewThreadIn => list(app, typed, new_thread_in(app)),
        Page::Bots | Page::DesktopBots => {
            list(app, typed, bot_rows(app, *state.page() == Page::DesktopBots))
        }
        Page::Themes => list(app, typed, crate::themes::themes(app)),
        Page::Appearance => list(app, typed, crate::themes::appearance(app)),
        Page::Snooze(thread) => list(app, typed, snooze_rows(app, thread)),
        Page::Environments => list(app, typed, add::environments(app)),
        Page::Sources(environment) => list(app, typed, add::sources(app, environment)),
        Page::Folder(environment, purpose) => browse::rows(app, environment, purpose, typed),
        Page::Repository(..) => Vec::new(),
        Page::NewProject(environment) => add::new_project_rows(app, environment),
        Page::Files => files::rows(app),
        Page::Content => content::rows(app),
    }
}

/// A page's own rows that match, or a search of everything when none does.
fn list(app: &App, typed: &str, group: Group) -> Vec<Row> {
    let query = Query::new(typed);
    let Group { key, label, items } = group;
    let found = search::filter(&query, items, true);
    if found.is_empty() && !query.is_empty() {
        return search::page(app, typed);
    }
    let items = found.into_iter().map(|(_, item)| item).collect();
    grouped(vec![Group::new(key, label, items)])
}

const JUMPS: [&str; 9] = [
    "thread.jump.1",
    "thread.jump.2",
    "thread.jump.3",
    "thread.jump.4",
    "thread.jump.5",
    "thread.jump.6",
    "thread.jump.7",
    "thread.jump.8",
    "thread.jump.9",
];

/// Which numbered row a jump shortcut means.
pub fn jump_of(command: &str) -> Option<usize> {
    JUMPS.iter().position(|jump| *jump == command)
}

fn new_thread_in(app: &App) -> Group {
    let projects = start::projects_by_use(app);
    let mut items: Vec<Item> = projects
        .iter()
        .map(|(environment, it)| search::project(app, environment, it, "in", start::new_thread))
        .collect();
    if let Some(environment) = start::scratch_environment(app) {
        let icon = Lead::Icon(Icon::MessageSquareDashed);
        let title = t(app, "No project", &[]);
        items.push(Item::new("in:none", title, icon, move |app, tx| {
            start::new_thread_without_project(app, tx, &environment);
        }));
    }
    for (item, jump) in items.iter_mut().zip(JUMPS) {
        item.command = Some(jump);
    }
    if items.is_empty() {
        let icon = Lead::Icon(Icon::FolderPlus);
        items.push(Item::new("in:add", t(app, "Add project", &[]), icon, add::start).more());
    }
    Group::new("in", t(app, "Projects", &[]), items)
}

fn bot_rows(app: &App, desktop: bool) -> Group {
    let mut items = Vec::new();
    for (environment, bots) in &palette(app).bots {
        for bot in &bots.list {
            let (home, id) = (environment.clone(), bot.id.clone());
            let key = format!("bot:{environment}:{id}");
            items.push(Item::new(key, &bot.name, Lead::Icon(Icon::Bot), move |app, tx| {
                if desktop {
                    t3_pets::put_bot_on_desktop(app, tx, &home, &id);
                } else {
                    t3_bots::open(app, tx, &home, &id);
                }
            }));
        }
    }
    items.sort_by_cached_key(|item| item.title.to_lowercase());
    Group::new("bots", t(app, "Bots", &[]), items)
}

fn snooze_rows(app: &App, thread: &ThreadRef) -> Group {
    let choices = snoozes::choices(app, &thread.environment);
    let items = choices.into_iter().enumerate().map(|(i, choice)| {
        let (thread, until) = (thread.clone(), choice.until);
        let icon = Lead::Icon(Icon::Clock);
        let mut item = Item::new(format!("snooze:{i}"), choice.label, icon, move |app, tx| {
            t3_sidebar_row::snooze(app, tx, std::slice::from_ref(&thread), Some(until));
        });
        item.trail = Some(choice.when);
        item
    });
    Group::new("snooze", t(app, "Snooze thread", &[]), items.collect())
}

pub fn placeholder(app: &App) -> String {
    let t = |text| t(app, text, &[]);
    match palette(app).page() {
        Page::Root => t("Search commands, projects, and threads..."),
        Page::Folder(_, Purpose::AddProject | Purpose::Clone(_)) => {
            t("Enter project path (e.g. ~/projects/my-app)")
        }
        Page::Folder(..) => t("Choose a workspace folder"),
        Page::Repository(_, Source::Url) => t("Enter Git clone URL"),
        Page::Repository(_, Source::Host(host)) => t3_prefs::t(
            app,
            "Enter {source} repository ({hint})",
            &[("source", host.label.into()), ("hint", host.hint.into())],
        ),
        Page::NewProject(_) => t("Project name"),
        Page::Files => t("Search files…"),
        Page::Content => match place(app) {
            Some(place) => {
                t3_prefs::t(app, "Search in {project}", &[("project", (&place.title).into())])
            }
            None => t("Search project contents"),
        },
        _ => t("Search..."),
    }
}

/// The icon before the field.
pub fn icon(page: &Page) -> Icon {
    match page {
        Page::Root => Icon::Search,
        Page::NewThreadIn => Icon::SquarePen,
        Page::Bots | Page::DesktopBots => Icon::Bot,
        Page::Themes => Icon::Palette,
        Page::Appearance => Icon::Monitor,
        Page::Snooze(_) => Icon::Clock,
        Page::Environments | Page::Sources(_) => Icon::FolderPlus,
        Page::Folder(_, Purpose::AddProject) => Icon::FolderPlus,
        Page::Folder(..) => Icon::Folder,
        Page::Repository(..) => Icon::Link,
        Page::NewProject(_) => Icon::FolderGit2,
        Page::Files => Icon::FileSearch,
        Page::Content => Icon::TextSearch,
    }
}

/// What an empty list says.
pub fn empty(app: &App) -> String {
    let state = palette(app);
    let text = match state.page() {
        Page::Root if state.typed().starts_with('>') => "No matching actions.",
        Page::Root if state.searching > 0 => "Searching thread messages…",
        Page::Root if state.search_failed => "Couldn't search thread messages.",
        Page::Folder(environment, purpose) => return browse::empty(app, environment, purpose),
        Page::Repository(_, Source::Url) => "Enter a Git clone URL and press Enter to continue.",
        Page::Repository(..) => "Enter a repository path and press Enter to look it up.",
        Page::Files => return files::empty(app),
        Page::Content => return content::empty(app),
        _ => "No matching commands, projects, or threads.",
    };
    t(app, text, &[])
}
