//! The pickers that decide what the panel compares: scope, base branch and repository.

use rune::{El, Tx, el, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr, ui_state};
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, ComboboxOption, MenuItem, SearchSelect, font};

use crate::load;
use crate::model::{Diffs, Panel, Phase};
use crate::scope::{self, Query, Scope, Target};

const SCOPES: &str = "diff-scope";
const BASES: &str = "diff-base";
const AUTOMATIC: &str = "";

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Commits {
    commits: Vec<Commit>,
    truncated: bool,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Commit {
    sha: std::sync::Arc<str>,
    subject: String,
    committed_at: String,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ref {
    name: String,
    is_remote: bool,
}

/// Lists read when their menu opens. Each belongs to a folder.
#[derive(Default)]
pub struct Lists {
    commits: Option<(String, Result<Commits, String>)>,
    refs: Option<(String, Vec<Ref>)>,
}

pub fn scope_label(app: &App, thread: &ThreadRef, scope: &Scope) -> String {
    match scope {
        Scope::Branch => t(app, "Changes", &[]),
        Scope::Uncommitted => t(app, "Uncommitted", &[]),
        Scope::LatestTurn => t(app, "Latest turn", &[]),
        Scope::Thread => t(app, "All turns", &[]),
        Scope::Turn(run) => {
            let detail = app.get::<Store>().detail(thread);
            let turn = detail.and_then(|it| scope::turns(it).into_iter().find(|it| it.run == *run));
            turn.map_or_else(|| t(app, "Turn", &[]), |turn| turn_label(app, turn.count))
        }
        Scope::Commit(sha) => {
            let panel = app.get::<Diffs>().panel(thread);
            let listed = panel.and_then(|panel| {
                let (_, commits) = panel.lists.commits.as_ref()?;
                let commit = commits.as_ref().ok()?.commits.iter().find(|it| it.sha == *sha)?;
                Some(commit.subject.clone())
            });
            let subject = || panel?.ends.subject.clone();
            listed.or_else(subject).unwrap_or_else(|| short(sha).to_owned())
        }
    }
}

fn turn_label(app: &App, count: i64) -> String {
    t(app, "Turn {turnCount}", &[("turnCount", count.into())])
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

pub fn choose(app: &mut App, thread: &ThreadRef, scope: Scope) {
    scope::remember_default(app, &scope);
    app.get_mut::<Diffs>().panel_mut(thread).scope = Some(scope);
    load::ensure(app, thread);
}

/// The menu that picks which changes show, and the commit it is on.
pub fn scopes(app: &App, thread: &ThreadRef, target: &Target) -> El {
    let label = scope_label(app, thread, &target.scope);
    let trigger = Button::new(label.clone())
        .key("diff-scope-button")
        .kind(ButtonKind::Secondary)
        .size(ButtonSize::Xs)
        .chevron()
        .build(app)
        .label(t(app, "Diff scope: {scope}", &[("scope", label.into())]))
        .min_w(56.0)
        .shrink();
    let trigger = t3_ui::menu(app, SCOPES, trigger, |menu| {
        let turns = app.get::<Store>().detail(thread).map(scope::turns).unwrap_or_default();
        let item = |label: String, scope: Scope| {
            let owner = thread.clone();
            MenuItem::new(label)
                .radio(target.scope == scope)
                .on_select(move |app, _| choose(app, &owner, scope.clone()))
        };
        let named = |scope: Scope| item(scope_label(app, thread, &scope), scope);
        let now = now_ms();
        let each = turns.iter().map(|turn| {
            item(turn_label(app, turn.count), Scope::Turn(turn.run.clone()))
                .key(format!("turn-{}", turn.run))
                .detail(tr(app).time(turn.at))
        });
        let each: Vec<MenuItem> = each.collect();
        let chosen = |on: bool, label: &str| MenuItem::new(t(app, label, &[])).radio(on);
        let has_turns = !turns.is_empty();
        let single = matches!(target.scope, Scope::Turn(_));
        let commit = matches!(target.scope, Scope::Commit(_));
        menu.min_width(180.0)
            .item(named(Scope::Branch))
            .item(named(Scope::Uncommitted))
            .maybe(has_turns.then(|| named(Scope::LatestTurn)))
            .maybe(has_turns.then(|| named(Scope::Thread)))
            .maybe(has_turns.then(|| chosen(single, "Turn").submenu(|menu| menu.items(each))))
            .item(chosen(commit, "Commits").submenu(|menu| {
                let menu = menu.min_width(300.0).max_width(384.0);
                let listed =
                    app.get::<Diffs>().panel(thread).and_then(|it| it.lists.commits.as_ref());
                let say = |words: String| MenuItem::new(words).disabled(true);
                match listed.map(|(_, commits)| commits) {
                    None => menu.item(say(t(app, "Loading commits...", &[]))),
                    Some(Err(reason)) => menu.item(say(reason.clone())),
                    Some(Ok(list)) if list.commits.is_empty() => {
                        menu.item(say(t(app, "No commits on this branch.", &[])))
                    }
                    Some(Ok(list)) => {
                        let latest = "Showing latest {count} commits";
                        let count = [("count", list.commits.len().into())];
                        let more = list.truncated.then(|| say(t(app, latest, &count)));
                        menu.items(list.commits.iter().map(|commit| {
                            let at = t3_prefs::parse_time(&commit.committed_at);
                            let ago = at.map(|at| tr(app).ago_short(at, now)).unwrap_or_default();
                            item(commit.subject.clone(), Scope::Commit(commit.sha.clone()))
                                .key(format!("commit-{}", commit.sha))
                                .detail(format!("{ago}  {}", short(&commit.sha)))
                        }))
                        .maybe(more)
                    }
                }
            }))
    });
    let sha = match &target.scope {
        Scope::Commit(sha) => {
            Some(text(short(sha).to_owned()).font(font::MONO).color(app.colors.text_faint))
        }
        _ => None,
    };
    let owner = thread.clone();
    let list = t3_ui::is_open(app, SCOPES).then(|| {
        el().absolute(0.0, 0.0)
            .key("diff-read-commits")
            .on_mount(move |app: &mut App, _: &mut Tx| read_commits(app, &owner))
    });
    row().min_w(0.0).shrink().gap(8.0).items_center().child(trigger).children(sha).children(list)
}

fn git_folder(app: &App, thread: &ThreadRef) -> Option<String> {
    let panel = app.get::<Diffs>().panel(thread);
    let cwd = panel.and_then(|panel| match &panel.asked {
        Some(Query::Git { cwd, .. }) => Some(cwd.clone()),
        _ => None,
    });
    cwd.or_else(|| scope::thread_folder(app, thread))
}

/// What is known stays in the menu while a fresh list is read.
fn read_commits(app: &mut App, thread: &ThreadRef) {
    let Some(cwd) = git_folder(app, thread) else { return };
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    if panel.lists.commits.as_ref().is_some_and(|(of, list)| *of != cwd || list.is_err()) {
        panel.lists.commits = None;
    }
    let base = panel.base.clone();
    let owner = thread.clone();
    let payload = json!({ "cwd": cwd, "baseRef": base });
    app.call(&thread.environment, "review.getBranchCommits", payload, move |app, _, reply| {
        let read = |value: Value| {
            serde_json::from_value::<Commits>(value).map_err(|error| error.to_string())
        };
        let list = reply.map_err(|error| error.to_string()).and_then(read);
        app.get_mut::<Diffs>().panel_mut(&owner).lists.commits = Some((cwd, list));
    });
}

fn base_key(thread: &ThreadRef) -> String {
    format!("diff.base.{}.{}", thread.environment, thread.thread)
}

pub fn restore_base(app: &mut App, thread: &ThreadRef) {
    let base = ui_state::get(app, &base_key(thread));
    app.get_mut::<Diffs>().panel_mut(thread).base = base;
}

fn choose_base(app: &mut App, thread: &ThreadRef, base: Option<String>) {
    match &base {
        Some(base) => ui_state::set(app, &base_key(thread), base),
        None => ui_state::remove(app, &base_key(thread)),
    }
    app.get_mut::<Diffs>().panel_mut(thread).base = base;
    load::ensure(app, thread);
}

/// The branch everything is compared against, while the branch's own changes show.
pub fn bases(app: &App, thread: &ThreadRef, target: &Target) -> Option<El> {
    let panel = app.get::<Diffs>().panel(thread).filter(|_| target.scope == Scope::Branch)?;
    let base = panel.base.clone().or_else(|| panel.ends.base.clone());
    if base.is_none() && matches!(panel.phase, Phase::Ready) {
        return None;
    }
    let base = base?;
    let trigger = Button::new(base.clone())
        .key("diff-base-button")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .chevron()
        .build(app)
        .min_w(36.0)
        .max_w(192.0)
        .shrink();
    let open = t3_ui::is_open(app, BASES);
    let refs = panel.lists.refs.as_ref().map_or(&[][..], |(_, refs)| refs).iter().filter(|_| open);
    let head = panel.ends.head.as_deref();
    let choices = refs.filter(|it| Some(it.name.as_str()) != head).map(|it| {
        let option = ComboboxOption::new(&it.name, &it.name);
        if it.is_remote { option.detail(t(app, "Remote", &[])) } else { option }
    });
    let automatic = ComboboxOption::new(AUTOMATIC, t(app, "Automatic", &[]));
    let label =
        t(app, "Change comparison target. Currently {base}", &[("base", base.clone().into())]);
    let owner = thread.clone();
    let picker = SearchSelect::new(BASES, label)
        .options(std::iter::once(automatic).chain(choices).collect())
        .current(panel.base.clone().unwrap_or_default())
        .search_placeholder(t(app, "Search refs...", &[]))
        .empty(t(app, "No matching refs.", &[]))
        .list_width(288.0)
        .trigger(trigger)
        .on_change(move |app, choice, _| {
            choose_base(app, &owner, (choice != AUTOMATIC).then(|| choice.to_owned()));
        })
        .build(app);
    let owner = thread.clone();
    let list = open.then(|| {
        el().absolute(0.0, 0.0)
            .key("diff-read-refs")
            .on_mount(move |app: &mut App, _: &mut Tx| read_refs(app, &owner))
    });
    let versus = text(t(app, "vs", &[])).font(font::SMALL).color(app.colors.text_faint);
    Some(
        row()
            .min_w(0.0)
            .shrink()
            .gap(4.0)
            .items_center()
            .child(versus)
            .child(picker)
            .children(list),
    )
}

fn read_refs(app: &mut App, thread: &ThreadRef) {
    let Some(cwd) = git_folder(app, thread) else { return };
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    if panel.lists.refs.as_ref().is_some_and(|(of, _)| *of != cwd) {
        panel.lists.refs = None;
    }
    let owner = thread.clone();
    let payload = json!({ "cwd": cwd, "limit": 200, "includeMatchingRemoteRefs": true });
    app.call(&thread.environment, "vcs.listRefs", payload, move |app, _, reply| {
        let refs = reply.ok().and_then(|mut value| {
            serde_json::from_value::<Vec<Ref>>(value.get_mut("refs")?.take()).ok()
        });
        app.get_mut::<Diffs>().panel_mut(&owner).lists.refs = Some((cwd, refs.unwrap_or_default()));
    });
}

/// Picks among the repositories a thread reaches. Turns cover all of them at once.
pub fn repositories(app: &App, thread: &ThreadRef, target: &Target) -> Option<El> {
    let panel = app.get::<Diffs>().panel(thread)?;
    if panel.repositories.is_empty() || !target.scope.is_git() {
        return None;
    }
    let folder = scope::thread_folder(app, thread)?;
    let own = crate::paths::file_name(folder.trim_end_matches('/')).to_owned();
    let chosen = panel.repositories.iter().find(|it| Some(&it.path) == panel.repository.as_ref());
    let trigger = Button::new(chosen.map_or_else(|| own.clone(), |it| it.name.clone()))
        .key("diff-repository-button")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .chevron()
        .tooltip(t(app, "Repository", &[]))
        .build(app)
        .min_w(36.0)
        .max_w(180.0)
        .shrink();
    let item = |name: &str, path: Option<String>| {
        let owner = thread.clone();
        MenuItem::new(name).radio(panel.repository == path).on_select(move |app, _| {
            let panel = app.get_mut::<Diffs>().panel_mut(&owner);
            if panel.repository != path {
                panel.leave_repository();
                panel.repository = path.clone();
                load::ensure(app, &owner);
            }
        })
    };
    Some(t3_ui::menu(app, "diff-repository", trigger, |menu| {
        menu.item(item(&own, None)).items(
            panel.repositories.iter().map(|it| item(&it.name, Some(it.path.clone())).key(&it.path)),
        )
    }))
}

impl Panel {
    /// A base branch or commit of one repository means nothing in another.
    fn leave_repository(&mut self) {
        self.base = None;
        if matches!(self.scope, Some(Scope::Commit(_))) {
            self.scope = Some(Scope::Branch);
        }
    }
}
