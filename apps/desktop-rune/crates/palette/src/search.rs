//! The first page: actions, then threads, projects, settings and messages for what was typed.

use std::sync::Arc;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::{Navigate, RevealItem};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{now_ms, parse_time, server, t, tr};
use t3_store::{Project, Store, quiet, visit};
use t3_ui::Icon;

use crate::item::{Group, Item, Lead, Pin, Row, Under, rows};
use crate::rank::{Field, Folded, Match, Query, class, match_fields, match_terms};
use crate::settings_table::{On, SETTINGS};
use crate::state::{palette, palette_mut, refresh, settled};
use crate::threads::{Hint, MessageHit, rank_messages};
use crate::{actions, new_thread as start};

const RECENT: usize = 12;
const THREADS: usize = 20;
const MESSAGES: usize = 10;
/// Rows of a group that stands beside matching threads.
const FEW: usize = 3;
const TYPING_PAUSE: u64 = 120;

pub fn page(app: &App, typed: &str) -> Vec<Row> {
    if let Some(command) = typed.strip_prefix('>') {
        let found = filter(&Query::new(command), actions::all(app), true);
        let items = found.into_iter().map(|(_, item)| item).collect();
        return rows(vec![Group::new("actions", t(app, "Actions", &[]), items)]);
    }
    let query = Query::new(typed);
    if query.is_empty() {
        return rows(vec![
            Group::new("actions", t(app, "Actions", &[]), actions::all(app)),
            Group::new("recent", t(app, "Recent Threads", &[]), recent(app)),
        ]);
    }
    let mut found = search(app, &query, false);
    if !found.iter().any(|(strong, ..)| *strong) {
        found = search(app, &query, true);
    }
    rows(found.into_iter().map(|(_, _, group)| group).collect())
}

type Ranked = (bool, u8, Group);

fn search(app: &App, query: &Query, typos: bool) -> Vec<Ranked> {
    let label = |text| t(app, text, &[]);
    let mut groups: Vec<Ranked> = Vec::new();
    let mut add = |key, text, found: Vec<(Match, Item)>, limit: usize| {
        let best = found.iter().map(|(found, _)| found.quality).fold(0.0, f32::max);
        let strong = found.iter().any(|(found, _)| found.strong);
        let items = found.into_iter().take(limit).map(|(_, item)| item).collect();
        groups.push((strong, class(best), Group::new(key, label(text), items)));
    };

    let hits = palette(app).index.search(app, query, typos);
    let any_threads = hits.iter().any(|hit| !hit.found.context_only);
    let shown: Vec<ThreadRef> = hits.iter().take(THREADS).map(|hit| hit.thread.clone()).collect();
    let threads: Vec<_> = hits
        .into_iter()
        .take(THREADS)
        .filter_map(|mut hit| {
            hit.found.quality = hit.found.quality.min(1.49);
            let mut item = thread(app, &hit.thread, "thread", hit.hint, Some(&query.text))?;
            item.marks = hit.found.marks.clone();
            Some((hit.found, item))
        })
        .collect();

    add("actions", "Actions", filter(query, actions::all(app), typos), usize::MAX);
    add("suggestions", "Suggestions", suggestions(app, query), FEW);
    add("threads", "Threads", threads, THREADS);
    let limit = if any_threads { FEW } else { THREADS };
    add("projects", "Projects", projects(app, query, typos), limit);
    add("settings", "Settings", settings(app, query, typos), limit);

    // Messages come last: they load after the rest, and must not push rows away under the pointer.
    groups.sort_by_key(|(_, class, _)| std::cmp::Reverse(*class));
    let messages = messages(app, query, &shown);
    groups.push((false, 0, Group::new("messages", label("In messages"), messages)));
    groups
}

/// The items that match, best first.
pub fn filter(query: &Query, items: Vec<Item>, typos: bool) -> Vec<(Match, Item)> {
    if query.is_empty() {
        return items.into_iter().map(|item| (Match::default(), item)).collect();
    }
    let mut found: Vec<(Match, Item)> = items
        .into_iter()
        .filter_map(|mut item| {
            let terms: Vec<Folded> = item.terms.iter().map(|term| Folded::new(term)).collect();
            let found = match_terms(query, &Folded::new(&item.title), &terms, typos)?;
            item.marks = found.marks.clone();
            Some((found, item))
        })
        .collect();
    found.sort_by(|(a, _), (b, _)| b.quality.total_cmp(&a.quality));
    found
}

/// The machine's name, when there is more than one to tell apart.
pub fn machine(app: &App, environment: &str) -> Option<String> {
    let several = app.environments.len() > 1;
    let environment = app.environments.get(environment).filter(|_| several)?;
    Some(environment.label.clone())
}

pub fn thread(
    app: &App,
    id: &ThreadRef,
    group: &str,
    hint: Option<Hint>,
    typed: Option<&str>,
) -> Option<Item> {
    let row = app.get::<Store>().thread(id)?;
    let (to, typed) = (id.clone(), typed.map(str::to_owned));
    let open = move |app: &mut App, tx: &mut Tx| {
        if let Some(typed) = &typed {
            visit(app, tx, &to, true, Some(typed), quiet);
        }
        app.emit(tx, Navigate(Route::Thread(to.clone())));
    };
    let key = format!("{group}:{}:{}", id.environment, id.thread);
    let mut item = Item::new(key, row.title.clone(), Lead::Icon(Icon::MessageSquare), open);
    item.under = Under::Thread { thread: id.clone(), hint };
    item.trail = Some(tr(app).ago_short(row.active_at().0, now_ms()));
    Some(item)
}

fn recent(app: &App) -> Vec<Item> {
    let open = match &app.route {
        Route::Thread(thread) => Some(thread),
        _ => None,
    };
    let threads = app.get::<Store>().threads().filter(|(environment, thread)| {
        open.is_none_or(|open| open.environment != **environment || open.thread != thread.id)
    });
    let mut threads: Vec<_> = threads
        .map(|(environment, thread)| {
            let opened = thread.opens.as_ref().map_or(0, |opens| opens.opened_at as i64);
            (thread.active_at().0.max(opened), environment, thread)
        })
        .collect();
    threads.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    let refs = threads.into_iter().take(RECENT).map(|(_, environment, thread)| ThreadRef {
        environment: environment.clone(),
        thread: thread.id.clone(),
    });
    refs.filter_map(|id| thread(app, &id, "recent", None, None)).collect()
}

/// A project's folder without the part everyone's home has in common.
fn below_home(path: &str) -> &str {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let skip = match parts.as_slice() {
        ["", "home" | "Users", _, _, ..] => 3,
        ["", "var", "home", _, _, ..] => 4,
        ["", "mnt", _, "Users", _, _, ..] => 5,
        [drive, "Users", _, _, ..] if drive.ends_with(':') => 3,
        ["", "root", _, ..] => 2,
        _ => return path,
    };
    let start: usize = parts[..skip].iter().map(|part| part.len() + 1).sum();
    &path[start..]
}

pub fn project(
    app: &App,
    environment: &EnvironmentId,
    project: &Arc<Project>,
    group: &str,
    run: fn(&mut App, &mut Tx, &EnvironmentId, &str),
) -> Item {
    let lead = Lead::Project(environment.clone(), project.id.clone());
    let key = format!("{group}:{environment}:{}", project.id);
    let (home, id) = (environment.clone(), project.id.clone());
    let mut item = Item::new(key, project.title.clone(), lead, move |app, tx| {
        run(app, tx, &home, &id);
    });
    let folder = below_home(&project.workspace_root);
    item.terms = vec![folder.to_owned()];
    let machine = machine(app, environment);
    item.note = Some(match machine {
        Some(machine) => format!("{machine} · {folder}"),
        None => folder.to_owned(),
    });
    let (home, id, pinned) = (environment.clone(), project.id.clone(), project.pinned_at.is_some());
    item.pin = Some(Pin {
        pinned,
        toggle: std::rc::Rc::new(move |app, tx| {
            actions::pin_project(app, tx, &home, &id, !pinned);
        }),
    });
    item
}

fn projects(app: &App, query: &Query, typos: bool) -> Vec<(Match, Item)> {
    let projects = start::projects_by_use(app);
    let row = |(home, it): &(_, _)| project(app, home, it, "project", start::open_project);
    filter(query, projects.iter().map(row).collect(), typos)
}

/// Rows of the "New thread in..." page that can be run without opening it.
fn suggestions(app: &App, query: &Query) -> Vec<(Match, Item)> {
    let items = start::projects_by_use(app).into_iter().filter_map(|(environment, it)| {
        let title = t(app, "New thread in {project}", &[("project", (&it.title).into())]);
        let name = title.find(&it.title)?;
        let found = match_fields(query, &[Field::new(&Folded::new(&title), 1.0)], false)?;
        // The project has to be named, and more than the project, or its own row is enough.
        let named = found.marks.iter().any(|mark| mark.start >= name);
        let asked = found.marks.iter().any(|mark| mark.start < name);
        if !named || !asked {
            return None;
        }
        let mut item = project(app, &environment, &it, "new-in", start::new_thread);
        (item.title, item.marks, item.pin) = (title, found.marks.clone(), None);
        Some((found, item))
    });
    items.collect()
}

fn settings(app: &App, query: &Query, typos: bool) -> Vec<(Match, Item)> {
    let mac = cfg!(target_os = "macos");
    let all = SETTINGS.iter().enumerate().filter(|(_, setting)| setting.on == On::All || mac);
    let mut found: Vec<(Match, Item)> = all
        .filter_map(|(i, setting)| {
            let title = t(app, setting.title, &[]);
            let found =
                match_terms(query, &Folded::new(&title), &[Folded::new(setting.terms)], typos)?;
            let to = Route::Settings(setting.section);
            let mut item = Item::new(
                format!("setting:{i}"),
                title,
                Lead::Icon(Icon::Settings),
                move |app, tx| app.emit(tx, Navigate(to.clone())),
            );
            item.note = Some(t(app, section_label(setting.section), &[]));
            item.marks = found.marks.clone();
            Some((found, item))
        })
        .collect();
    found.sort_by(|(a, _), (b, _)| b.quality.total_cmp(&a.quality));
    found
}

fn section_label(section: &str) -> &'static str {
    match section {
        "diagnostics" => "Diagnostics",
        "projects" => "Projects",
        "appearance" => "Appearance",
        "chat" => "Chat",
        "diffs" => "Diffs & pull requests",
        "keybindings" => "Keybindings",
        "snap-shot" => "SnapShots",
        "pet" => "Desktop pet",
        "drift" => "Drift",
        "providers" => "Providers",
        "threads" => "Threads",
        "browser" => "Browser",
        "devices" => "Devices",
        "scheduled-tasks" => "Scheduled tasks",
        "tools" => "Tools",
        "source-control" => "Source control & issues",
        "worktrees" => "Worktrees",
        "connections" => "Environments",
        "access" => "Sharing & access",
        "secrets" => "Secrets",
        "maintenance" => "Maintenance",
        "labs" => "Labs",
        "about" => "About",
        "voice" => "Voice",
        "archived" => "Archive",
        _ => "General",
    }
}

fn messages(app: &App, query: &Query, listed: &[ThreadRef]) -> Vec<Item> {
    let hits = palette(app).messages.iter().filter_map(|hit| {
        let marks = query.marks_in(&hit.snippet);
        // Hits of the words before stay until the new ones come, where they still fit.
        if marks.is_empty() || listed.contains(&hit.thread) && !query.is_phrase_in(&hit.snippet) {
            return None;
        }
        let row = app.get::<Store>().thread(&hit.thread)?;
        let (to, reveal, typed) = (hit.thread.clone(), hit.item.clone(), query.text.clone());
        let open = move |app: &mut App, tx: &mut Tx| {
            visit(app, tx, &to, true, Some(&typed), quiet);
            app.emit(tx, Navigate(Route::Thread(to.clone())));
            if let Some(item) = reveal.clone() {
                app.emit(tx, RevealItem { thread: to.clone(), item });
            }
        };
        let key = format!("message:{}:{}", hit.thread.environment, hit.thread.thread);
        let lead = Lead::Icon(Icon::MessageSquare);
        let mut item = Item::new(key, row.title.clone(), lead, open);
        item.trail = Some(tr(app).ago_short(hit.at, now_ms()));
        item.under = Under::Message {
            thread: hit.thread.clone(),
            from_user: hit.from_user,
            snippet: hit.snippet.clone(),
            marks,
        };
        Some(item)
    });
    hits.take(MESSAGES).collect()
}

/// Asks every machine for messages with the typed words, once typing pauses.
pub fn ask(app: &mut App) {
    let typed = palette(app).typed().to_owned();
    let query = Query::new(&typed);
    let state = palette_mut(app);
    state.searching = 0;
    if typed.starts_with('>') || !query.has_long_word() {
        return state.messages.clear();
    }
    let machines: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    palette_mut(app).searching = machines.len();
    settled(app, TYPING_PAUSE, move |app, _| {
        let turn = palette(app).turn;
        let words: String = typed.trim().chars().take(200).collect();
        for environment in machines {
            let home = environment.clone();
            let input = json!({ "query": words, "limit": 50 });
            app.call(&environment, "orchestration.searchThreads", input, move |app, _, answer| {
                if palette(app).turn == turn {
                    heard(app, &home, answer.ok());
                }
            });
        }
    });
}

fn heard(app: &mut App, environment: &EnvironmentId, answer: Option<Value>) {
    let matches = answer.and_then(|mut answer| match answer["matches"].take() {
        Value::Array(matches) => Some(matches),
        _ => None,
    });
    let query = Query::new(palette(app).typed());
    let state = palette_mut(app);
    state.searching = state.searching.saturating_sub(1);
    let mut messages = std::mem::take(&mut state.messages);
    messages.retain(|hit| hit.thread.environment != *environment);
    messages.extend(matches.into_iter().flatten().filter_map(|found| message(environment, &found)));
    rank_messages(app, &query, &mut messages);
    palette_mut(app).messages = messages;
    refresh(app, false);
}

fn message(environment: &EnvironmentId, found: &Value) -> Option<MessageHit> {
    let thread = found["threadId"].as_str()?.into();
    Some(MessageHit {
        thread: ThreadRef { environment: environment.clone(), thread },
        from_user: found["source"] == "user",
        snippet: found["snippet"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" "),
        at: found["messageCreatedAt"].as_str().and_then(parse_time).unwrap_or(0),
        quality: found["quality"].as_f64().unwrap_or(1.0) as f32,
        hits: found["hits"].as_f64().unwrap_or(1.0) as f32,
        item: found["messageId"].as_str().map(Into::into),
    })
}

/// The machine a page without a thread works on.
pub fn home_machine(app: &App) -> Option<EnvironmentId> {
    let here = match &app.route {
        Route::Thread(thread) => Some(thread.environment.clone()),
        _ => server::primary_environment(app),
    };
    let open = |id: &EnvironmentId| app.environments.contains_key(id);
    here.filter(open).or_else(|| app.environments.keys().min().cloned())
}
