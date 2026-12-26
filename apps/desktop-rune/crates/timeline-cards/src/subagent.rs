//! Subagents in the timeline: the row, its hover card, and news that one ended.

use std::sync::Arc;

use rune::{Color, Cx, El, Tx, col, el, text};
use rune_kit::Placement;
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in, tr};
use t3_store::{
    Item, ModelSelection, NotificationItem, Status, Store, Subagent, SubagentItem, Thread,
    Timestamp,
};
use t3_ui::{Icon, busy_mark, font, hover_card, icon};

use crate::line::{self, Line};
use crate::overview::AgentStatus;
use crate::{answered, clock, names, overview, text as plain};

/// How a status reads beside an agent.
pub(crate) fn status_label(app: &App, status: AgentStatus) -> String {
    let run = match status {
        AgentStatus::NeedsApproval => return t(app, "Needs approval", &[]),
        AgentStatus::NeedsInput => return t(app, "Needs input", &[]),
        AgentStatus::Run(run) => run,
    };
    let word = match overview::plain_status(run) {
        Status::Pending => "Queued",
        Status::Running => "Running",
        Status::Waiting => "Waiting",
        Status::Completed => "Completed",
        Status::Failed => "Failed",
        Status::Idle => "Idle \u{b7} resumable",
        _ => "Stopped",
    };
    t_in(app, "subagent status", word, &[])
}

/// The agent's own thread, when this app can show it.
pub(crate) fn thread_of(app: &App, parent: &ThreadRef, record: &Subagent) -> Option<ThreadRef> {
    let (environment, thread) = match (&record.child_thread_id, &record.remote_child) {
        (Some(child), _) => (&parent.environment, child),
        (None, Some(remote)) if app.environments.contains_key(&remote.environment_id) => {
            (&remote.environment_id, &remote.thread_id)
        }
        _ => return None,
    };
    Some(ThreadRef { environment: environment.clone(), thread: thread.clone() })
}

pub(crate) fn open(app: &mut App, tx: &mut Tx, parent: &ThreadRef, child: &ThreadRef) {
    let other = if cfg!(target_os = "macos") { tx.mods().cmd } else { tx.mods().ctrl };
    let main = t3_prefs::client::settings(app).side_thread_open_target
        == t3_prefs::client::SideThreadTarget::Main;
    if main != other {
        app.emit(tx, t3_core::intent::Navigate(t3_core::Route::Thread(child.clone())));
    } else {
        app.emit(tx, OpenPanel { thread: parent.clone(), panel: Panel::Subagent(child.clone()) });
    }
}

/// Everything the hover card says about an agent.
pub(crate) struct About<'a> {
    pub title: &'a str,
    pub environment: &'a str,
    pub instance: &'a str,
    pub driver: Option<&'a str>,
    pub model: Option<&'a str>,
    pub selection: Option<&'a ModelSelection>,
    pub status: AgentStatus,
    pub elapsed: Option<String>,
    pub report: Option<&'a str>,
    pub parent: Option<&'a Thread>,
    pub child: Option<&'a Thread>,
}

pub(crate) fn about(app: &App, about: About) -> El {
    let c = &app.colors;
    let line = |mark: El, words: El| {
        rune::row().w_full().gap(8.0).items_center().child(mark).child(words.shrink())
    };
    let small = |value: String, ink: Color| text(value).font(font::SMALL).color(ink).truncate();
    let quiet = |glyph| icon(glyph, 12.0).color(c.text_faint);

    let selection = about.selection;
    let slug = about.model.or(selection.map(|selection| &*selection.model));
    let model = match slug.filter(|slug| !slug.is_empty()) {
        Some(slug) => names::model(app, about.environment, about.instance, slug),
        None => t(app, "Not reported", &[]),
    };
    let effort =
        selection.and_then(|selection| names::picked_effort(app, about.environment, selection));
    let model = [Some(model), effort].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    let (ink, glyph) = match about.status {
        AgentStatus::NeedsInput | AgentStatus::NeedsApproval => (c.attention, Icon::CircleHelp),
        AgentStatus::Run(Status::Completed) => (c.success, Icon::Check),
        AgentStatus::Run(Status::Failed) => (c.error, Icon::X),
        AgentStatus::Run(run) if run.is_active() => (c.text, Icon::LoaderCircle),
        _ => (c.text_muted, Icon::CircleStop),
    };
    let state = rune::row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icon(glyph, 12.0).color(ink))
        .child(text(status_label(app, about.status)).font(font::SMALL_MEDIUM).color(ink))
        .child(el().grow(1.0))
        .children(about.elapsed.map(|spent| line::note(app, spent)));
    let provider = names::mark(app, about.environment, about.instance, about.driver, 12.0);
    let places = places(app, about.environment, about.parent, about.child);
    let places = places.into_iter().map(|(glyph, label, value)| {
        line(quiet(glyph), small(value, c.text_muted).elide_middle()).help(label)
    });
    let report = plain::card_detail(about.report).map(|report| {
        text(plain::cut(&report, 280, "..."))
            .font(font::SMALL)
            .color(if about.status == AgentStatus::Run(Status::Failed) {
                c.error
            } else {
                c.text_muted
            })
            .wrap()
            .max_lines(4)
            .w_full()
    });
    col()
        .w(280.0)
        .gap(6.0)
        .child(
            text(about.title.to_owned())
                .font(font::BODY_MEDIUM)
                .color(c.text_strong)
                .wrap()
                .max_lines(2),
        )
        .child(line(provider, small(model, c.text)))
        .child(state)
        .children(places)
        .children(report)
}

/// Where the agent works, when that is not where its parent does.
fn places(
    app: &App,
    environment: &str,
    parent: Option<&Thread>,
    child: Option<&Thread>,
) -> Vec<(Icon, String, String)> {
    let (Some(parent), Some(child)) = (parent, child) else { return Vec::new() };
    let store = app.get::<Store>();
    let folder = |thread: &Thread| {
        let root = || Some(store.project(environment, &thread.project_id)?.workspace_root.clone());
        thread.worktree_path.clone().or_else(root)
    };
    let mut places = Vec::new();
    if child.project_id != parent.project_id
        && let Some(project) = store.project(environment, &child.project_id)
    {
        let label = t_in(app, "field label", "Project", &[]);
        places.push((Icon::Folder, label, project.title.clone()));
    }
    if let (Some(from), Some(to)) = (folder(parent), folder(child))
        && from != to
    {
        places.push(match &child.branch {
            Some(branch) => {
                (Icon::GitBranch, t_in(app, "field label", "Branch", &[]), branch.clone())
            }
            None => {
                let name = to.trim_end_matches('/').rsplit(['/', '\\']).next().unwrap_or(&to);
                (Icon::Folder, t_in(app, "field label", "Workspace", &[]), name.to_owned())
            }
        });
    }
    places
}

/// What a row says that is not in the live record.
struct Shown<'a> {
    key: String,
    title: Option<&'a str>,
    status: Status,
    /// A notification keeps the outcome it reported, whatever the agent does now.
    outcome: Option<(String, Timestamp)>,
}

pub(crate) fn row(app: &App, thread: &ThreadRef, item: &Item, agent: &SubagentItem) -> El {
    let detail = app.get::<Store>().detail(thread);
    let live = detail.and_then(|detail| detail.subagent(&agent.subagent_id));
    // The row can arrive before the record does, and outlive it.
    let from_item;
    let record = match live {
        Some(live) => live,
        None => {
            from_item = record_of(item, agent);
            &from_item
        }
    };
    let shown = Shown {
        key: format!("agent-{}", item.id),
        title: item.title.as_deref(),
        status: record.display_status(),
        outcome: None,
    };
    draw(app, thread, record, shown)
}

fn record_of(item: &Item, agent: &SubagentItem) -> Subagent {
    Subagent {
        id: agent.subagent_id.clone(),
        origin: agent.origin.clone(),
        driver: agent.driver.clone(),
        provider_instance_id: agent.provider_instance_id.clone(),
        child_thread_id: agent.child_thread_id.clone(),
        remote_child: agent.remote_child.clone(),
        prompt: agent.prompt.clone(),
        status: item.status,
        progress: agent.progress.clone(),
        result: agent.result.clone(),
        started_at: item.started_at,
        completed_at: item.completed_at,
        updated_at: item.updated_at,
        ..Subagent::default()
    }
}

/// An agent's name: its workflow's, its thread's, its own, or the start of what it was asked.
pub(crate) fn title(app: &App, record: Option<&Subagent>, names: &[Option<&str>]) -> String {
    let workflow = record.and_then(|record| record.workflow.as_ref()?.name.as_deref());
    let own = record.and_then(|record| record.title.as_deref());
    let named = [workflow].into_iter().chain(names.iter().copied()).chain([own]);
    let named = named.flatten().map(str::trim).find(|name| !name.is_empty()).map(str::to_owned);
    let asked = || {
        let prompt = record?.prompt.trim();
        (!prompt.is_empty()).then(|| plain::prompt_title(prompt))
    };
    match named.or_else(asked) {
        Some(name) => plain::display_title(&name),
        None => t(app, "Subagent", &[]),
    }
}

fn draw(app: &App, parent: &ThreadRef, record: &Subagent, shown: Shown) -> El {
    let c = &app.colors;
    let store = app.get::<Store>();
    let child = thread_of(app, parent, record);
    let child_thread = child.as_ref().and_then(|child| store.thread(child));
    let title = title(app, Some(record), &[shown.title]);
    let status = overview::plain_status(shown.status);
    let is_event = shown.outcome.is_some();
    let shown_status = AgentStatus::of(child_thread.filter(|_| !is_event).map(Arc::as_ref), status);
    let report = plain::report(status, record.result.as_deref(), record.progress.as_deref());

    let mut label = rune::row()
        .gap(8.0)
        .min_w(0.0)
        .shrink()
        .items_center()
        .child(text(title.clone()).font(line::TEXT_MEDIUM).color(c.text).truncate().shrink());
    if let Some(remote) = &record.remote_child {
        let place = t(app, "on {environment}", &[("environment", (&remote.label).into())]);
        label = label.child(line::note(app, place));
    }
    let word = status_label(app, shown_status);
    let detail = plain::card_detail(report).filter(|said| *said != title && *said != word);
    if shown_status.needs_user() {
        label = label.child(text(word).font(font::SMALL_MEDIUM).color(c.attention));
    } else if let Some(said) = detail {
        let is_path = said.contains('/') && !said.contains(' ');
        let ink = if status == Status::Failed { c.error } else { c.text_muted };
        let said = text(plain::cut(&said, 300, "...")).font(line::TEXT).color(ink);
        let said = if is_path { said.elide_middle() } else { said.truncate() };
        // Takes what the name leaves over, so the name is cut only when it is too long by itself.
        label = label.w_full().child(said.w(0.0).grow(1.0));
    }

    let active = status.is_active();
    let ended = record.completed_at.filter(|_| !shown_status.needs_user());
    let spent = |compact| clock::elapsed(app, record.started_at, ended, active, compact);
    let provider =
        record.model_selection.as_ref().map_or(&record.provider_instance_id, |s| &s.instance_id);
    let mark = names::mark(app, &parent.environment, provider, Some(&record.driver), 16.0);
    let spoken = t(app, "Open {title}", &[("title", (&title).into())]);
    let name = if child.is_some() { spoken } else { title.clone() };
    let mut line = Line::new(shown.key.clone(), mark, label, name);
    match &shown.outcome {
        Some((outcome, at)) => {
            line =
                line.end(line::note(app, outcome.clone())).end(line::note(app, tr(app).time(at.0)));
        }
        None => line = line.end_opt(spent(false).map(|spent| line::note(app, spent))),
    }
    line = line.end(match status {
        _ if shown_status.needs_user() => icon(Icon::CircleHelp, 14.0).color(c.attention),
        Status::Failed => icon(Icon::X, 14.0).color(c.error),
        Status::Completed => icon(Icon::Check, 14.0).color(c.success),
        status if status.is_active() => busy_mark(app, 14.0),
        _ => icon(Icon::CircleStop, 14.0).color(c.text_faint),
    });
    if let Some(child) = child.clone() {
        let parent = parent.clone();
        line = line.on_press(move |app, tx| open(app, tx, &parent, &child));
    }
    let row = line.build(app);
    hover_card(app, &shown.key, row, Placement::TopStart, || {
        about(
            app,
            About {
                title: &title,
                environment: &parent.environment,
                instance: provider,
                driver: Some(&record.driver),
                model: record.model.as_deref(),
                selection: record
                    .model_selection
                    .as_ref()
                    .or(child_thread.map(|thread| &thread.model_selection)),
                status: shown_status,
                elapsed: spent(false),
                report,
                parent: store.thread(parent).map(Arc::as_ref),
                child: child_thread.map(Arc::as_ref),
            },
        )
    })
}

/// News about work that ran on its own. An agent's is its row again, with how it ended.
pub(crate) fn notification(
    app: &App,
    _: &mut Cx<App>,
    thread: &ThreadRef,
    item: &Item,
    news: &NotificationItem,
) -> El {
    let Some(record) = reported(app, thread, news) else {
        return answered::notification(app, thread, item, news);
    };
    let at = item.completed_at.or(item.started_at).unwrap_or(item.updated_at);
    let ended = match &*news.outcome {
        "completed" => Some(Status::Completed),
        "failed" => Some(Status::Failed),
        "cancelled" => Some(Status::Cancelled),
        _ => None,
    };
    let resumed = overview::plain_status(record.status).is_active()
        || record.started_at.is_some_and(|started| started > at);
    let word = match &*news.outcome {
        "failed" => "Failed",
        "cancelled" => "Stopped",
        "updated" => "Updated",
        _ => "Finished",
    };
    let shows_live = ended.is_some() && resumed;
    let shown = Shown {
        key: format!("news-{}", item.id),
        title: None,
        status: if shows_live { record.display_status() } else { ended.unwrap_or(Status::Idle) },
        outcome: (!shows_live).then(|| (t_in(app, "subagent task outcome", word, &[]), at)),
    };
    draw(app, thread, record, shown)
}

/// The agent a notification is about.
fn reported<'a>(app: &'a App, thread: &ThreadRef, news: &NotificationItem) -> Option<&'a Subagent> {
    let source = &news.source;
    let records = &app.get::<Store>().detail(thread)?.subagents;
    match source["kind"].as_str()? {
        "delegated_task" => {
            let tasks = source["taskIds"].as_array()?;
            records.iter().find(|record| tasks.iter().any(|task| task == &*record.id))
        }
        "subagent" => {
            let child = source["childThreadId"].as_str()?;
            records.iter().rfind(|record| record.child_thread_id.as_deref() == Some(child))
        }
        _ => None,
    }
}
