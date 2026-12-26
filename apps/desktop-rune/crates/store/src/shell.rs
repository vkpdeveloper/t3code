//! One environment's projects and threads: the compact shell stream, decoded and applied.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::model::{Project, Status, Thread};
use crate::next_revision;
use crate::status::{ChildRequest, child_requests};
use crate::wire::{Id, Timestamp, record, take_list};

const BACKGROUND_WORK_RUNNING: &str = "background_work_running";

pub fn is_background_work_refusal(error: &t3_core::RpcError) -> bool {
    matches!(error, t3_core::RpcError::Failed(data) if data["code"] == BACKGROUND_WORK_RUNNING)
}

type ThreadChange = Box<dyn Fn(&mut Thread, Timestamp, bool)>;

/// A change shown before the server confirms it.
struct Overlay {
    job: u64,
    thread: Id,
    change: ThreadChange,
    made: Timestamp,
    /// The command's place in the event log, once accepted. The overlay goes when the stream has
    /// caught up with it.
    sequence: Option<u64>,
}

/// What one environment's sidebar knows. Kept, marked stale, while the server is out of reach.
#[derive(Default)]
pub struct Shell {
    loaded: bool,
    stale: bool,
    error: Option<String>,
    sequence: u64,
    event_log: Option<Id>,
    revision: u64,
    projects: BTreeMap<Id, Arc<Project>>,
    /// As the server sent them.
    threads: BTreeMap<Id, Arc<Thread>>,
    /// The same rows with their overlays, for those that have any.
    shown: BTreeMap<Id, Arc<Thread>>,
    archived: Option<BTreeMap<Id, Arc<Thread>>>,
    overlays: Vec<Overlay>,
    pub(crate) child_requests: BTreeMap<Id, ChildRequest>,
}

/// One entry of the shell stream. Decoded off the UI thread.
#[derive(Debug)]
pub(crate) enum ShellEvent {
    Snapshot(Box<Snapshot>),
    Cursor(u64),
    Project(u64, Box<Project>),
    ProjectRemoved(u64, Id),
    /// False when the thread now lives in the archive.
    Thread(u64, Box<Thread>, bool),
    Patched(u64, Id, Map<String, Value>),
    ThreadRemoved(u64, Id),
    SnapshotRequired,
    Synchronized,
}

#[derive(Debug)]
pub(crate) struct Snapshot {
    sequence: u64,
    event_log: Option<Id>,
    projects: Vec<Project>,
    threads: Vec<Thread>,
    /// Set on a late report of the repositories behind these folders. It changes nothing else.
    resolved_roots: Option<Vec<String>>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Applied {
    Yes,
    /// The stream refers to something not held, so it has to start over.
    Resync,
}

pub(crate) fn subscribe_payload() -> Value {
    json!({ "requestCompletionMarker": true, "compactShell": true, "acceptShellDeltas": true })
}

impl ShellEvent {
    pub(crate) fn read(mut value: Value) -> Option<Self> {
        let sequence = value.get("sequence").and_then(Value::as_u64).unwrap_or(0);
        let id = |key: &str| value.get(key).and_then(Value::as_str).map(Id::from);
        let active = value.get("location").and_then(Value::as_str) == Some("active");
        Some(match value.get("kind")?.as_str()? {
            "snapshot" => {
                let resolved_roots = value
                    .get("resolvedRepositoryIdentityRoots")
                    .and_then(|roots| Vec::deserialize(roots).ok());
                let snapshot = value.get_mut("snapshot")?;
                expand_all(snapshot);
                Self::Snapshot(Box::new(Snapshot {
                    sequence: snapshot.get("snapshotSequence").and_then(Value::as_u64).unwrap_or(0),
                    event_log: snapshot.get("eventLogId").and_then(Value::as_str).map(Id::from),
                    projects: take_list(snapshot, "projects"),
                    threads: take_list(snapshot, "threads"),
                    resolved_roots,
                }))
            }
            "cursor" => Self::Cursor(sequence),
            "project.updated" => {
                let mut project = value.get_mut("project")?.take();
                expand(&mut project);
                Self::Project(sequence, Box::new(record(project)?))
            }
            "project.removed" => Self::ProjectRemoved(sequence, id("projectId")?),
            "thread.updated" => {
                let mut thread = value.get_mut("thread")?.take();
                expand(&mut thread);
                Self::Thread(sequence, Box::new(record(thread)?), active)
            }
            "thread.patched" if active => {
                let id = id("threadId")?;
                let Value::Object(patch) = value.get_mut("patch")?.take() else { return None };
                Self::Patched(sequence, id, patch)
            }
            "thread.patched" | "thread.removed" => Self::ThreadRemoved(sequence, id("threadId")?),
            "snapshot-required" => Self::SnapshotRequired,
            "synchronized" => Self::Synchronized,
            _ if sequence > 0 => Self::Cursor(sequence),
            _ => return None,
        })
    }
}

fn expand_all(snapshot: &mut Value) {
    for key in ["projects", "threads"] {
        if let Some(Value::Array(rows)) = snapshot.get_mut(key) {
            rows.iter_mut().for_each(expand);
        }
    }
}

/// Fills in what a compact row leaves out because it follows from the rest of the row. Fields
/// left out because they hold their usual value need nothing: the models default to the same.
fn expand(row: &mut Value) {
    let Value::Object(row) = row else { return };
    let text = |value: Option<&Value>| value.filter(|value| value.is_string()).cloned();
    let updated = text(row.get("settledAt")).or_else(|| text(row.get("createdAt")));
    let instance = text(row.get("modelSelection").and_then(|model| model.get("instanceId")));
    let items = row.get("itemCount").cloned();
    let id = text(row.get("id"));
    for (key, value) in
        [("updatedAt", updated), ("providerInstanceId", instance), ("visibleItemCount", items)]
    {
        if let (false, Some(value)) = (row.contains_key(key), value) {
            row.insert(key.to_owned(), value);
        }
    }
    if let (Value::Object(lineage), Some(id)) =
        (row.entry("lineage").or_insert_with(|| json!({})), id)
    {
        lineage.entry("rootThreadId").or_insert(id);
    }
}

/// Puts `next` in `rows`, keeping the old row, revision and all, when nothing in it changed. Tells
/// whether something did.
macro_rules! put {
    ($rows:expr, $next:expr) => {{
        let mut next = $next;
        let old = $rows.get(&next.id);
        next.revision = old.map_or(0, |old| old.revision);
        let changed = old.is_none_or(|old| **old != next);
        if changed {
            next.revision = next_revision();
            $rows.insert(next.id.clone(), Arc::new(next));
        }
        changed
    }};
}

impl Shell {
    fn put_thread(&mut self, mut next: Thread) -> bool {
        let prior =
            self.threads.get(&next.id).filter(|old| old.latest_run_id == next.latest_run_id);
        let refused = |row: &Thread| {
            row.status == Status::Failed
                && row.last_error_code.as_deref() == Some(BACKGROUND_WORK_RUNNING)
        };
        // Once the tasks are listed, their disappearance ends the refusal, even when the
        // latest run still carries its old error.
        next.background_work_refused = next.pending_background_tasks.is_empty()
            && next.latest_run_stop_requested != Some(true)
            && (prior.is_some_and(|old| old.background_work_refused)
                || (refused(&next) && !prior.is_some_and(|old| refused(old))));
        put!(self.threads, next)
    }

    pub(crate) fn command_result(
        &mut self,
        id: &str,
        command: &Value,
        result: &Result<Value, t3_core::RpcError>,
    ) {
        let refused = match result {
            Err(error) if is_background_work_refusal(error) => true,
            Ok(_) if command["type"] == "thread.stop" => false,
            _ => return,
        };
        if let Some(row) = self.threads.get_mut(id)
            && row.pending_background_tasks.is_empty()
            && row.background_work_refused != refused
        {
            let row = Arc::make_mut(row);
            row.background_work_refused = refused;
            row.revision = next_revision();
        }
    }

    /// Whether the server has answered at least once.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Whether this is what we last heard before losing the server.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Why the server refused to send its projects and threads.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Changes whenever anything here does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The last event of the server's log this reflects.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn project(&self, id: &str) -> Option<&Arc<Project>> {
        self.projects.get(id)
    }

    /// Every project, archived ones too, by id.
    pub fn projects(&self) -> impl ExactSizeIterator<Item = &Arc<Project>> {
        self.projects.values()
    }

    /// A thread as it should be shown: changes on their way to the server are already in it.
    /// Finds archived threads too once [`crate::load_archived`] has run.
    pub fn thread(&self, id: &str) -> Option<&Arc<Thread>> {
        self.shown
            .get(id)
            .or_else(|| self.threads.get(id))
            .or_else(|| self.archived.as_ref()?.get(id))
    }

    /// Every thread the server lists, by id: subagents, side chats and workflow steps too.
    /// [`Thread::is_listed`] tells which belong in a list. A thread being archived or deleted has
    /// `archived_at` set until the server drops it.
    pub fn threads(&self) -> impl ExactSizeIterator<Item = &Arc<Thread>> {
        self.threads.iter().map(|(id, thread)| self.shown.get(id).unwrap_or(thread))
    }

    /// None until [`crate::load_archived`] has run.
    pub fn archived(&self) -> Option<impl ExactSizeIterator<Item = &Arc<Thread>>> {
        Some(self.archived.as_ref()?.values())
    }

    /// Takes in what arrived together. The server sends word of every event in its log, most of
    /// which change no row, so [`Shell::revision`] stays the same unless one did.
    pub(crate) fn apply(&mut self, events: impl IntoIterator<Item = ShellEvent>) -> Applied {
        let mut changed = false;
        let mut end = Applied::Yes;
        for event in events {
            end = self.take(event, &mut changed);
            if end == Applied::Resync {
                break;
            }
        }
        let caught_up =
            |it: &Overlay| it.sequence.is_some_and(|sequence| sequence <= self.sequence);
        if changed || self.overlays.iter().any(caught_up) {
            self.settle_overlays();
        }
        end
    }

    fn take(&mut self, event: ShellEvent, changed: &mut bool) -> Applied {
        let sequence = match &event {
            ShellEvent::Snapshot(_) | ShellEvent::Synchronized => u64::MAX,
            ShellEvent::SnapshotRequired => return Applied::Resync,
            ShellEvent::Cursor(sequence)
            | ShellEvent::Project(sequence, _)
            | ShellEvent::ProjectRemoved(sequence, _)
            | ShellEvent::Thread(sequence, ..)
            | ShellEvent::Patched(sequence, ..)
            | ShellEvent::ThreadRemoved(sequence, _) => *sequence,
        };
        if sequence <= self.sequence {
            return Applied::Yes;
        }
        match event {
            ShellEvent::Snapshot(snapshot) => {
                self.apply_snapshot(*snapshot);
                *changed = true;
                return Applied::Yes;
            }
            ShellEvent::Synchronized | ShellEvent::SnapshotRequired => return Applied::Yes,
            ShellEvent::Cursor(_) => {}
            ShellEvent::Project(_, mut project) => {
                self.keep_repository(&mut project);
                *changed |= put!(self.projects, *project);
            }
            ShellEvent::ProjectRemoved(_, id) => *changed |= self.projects.remove(&id).is_some(),
            ShellEvent::Thread(_, thread, true) => {
                if let Some(archived) = &mut self.archived {
                    *changed |= archived.remove(&thread.id).is_some();
                }
                *changed |= self.put_thread(*thread);
            }
            ShellEvent::Thread(_, thread, false) => {
                *changed |= self.threads.remove(&thread.id).is_some();
                if let Some(archived) = &mut self.archived {
                    *changed |= put!(archived, *thread);
                }
            }
            ShellEvent::Patched(_, id, patch) => {
                let Some(old) = self.threads.get(&id) else { return Applied::Resync };
                let Ok(Value::Object(mut row)) = serde_json::to_value(&**old) else {
                    return Applied::Resync;
                };
                row.extend(patch);
                let Some(next) = record::<Thread>(Value::Object(row)) else {
                    return Applied::Resync;
                };
                *changed |= self.put_thread(next);
            }
            ShellEvent::ThreadRemoved(_, id) => {
                *changed |= self.threads.remove(&id).is_some();
                if let Some(archived) = &mut self.archived {
                    *changed |= archived.remove(&id).is_some();
                }
            }
        }
        self.sequence = sequence;
        Applied::Yes
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        if let Some(roots) = &snapshot.resolved_roots {
            for project in snapshot.projects {
                let Some(held) = self.projects.get(&project.id) else { continue };
                let same_folder = held.workspace_root == project.workspace_root;
                let better = roots.contains(&project.workspace_root)
                    || held.repository_identity.is_none() && project.repository_identity.is_some();
                if same_folder && better {
                    let identity = project.repository_identity;
                    put!(
                        self.projects,
                        Project { repository_identity: identity, ..(**held).clone() }
                    );
                }
            }
            return;
        }
        let same_log = self.event_log == snapshot.event_log;
        let mut projects = std::mem::take(&mut self.projects);
        for mut next in snapshot.projects {
            self.projects.extend(projects.remove_entry(&next.id));
            self.keep_repository(&mut next);
            put!(self.projects, next);
        }
        let mut threads = std::mem::take(&mut self.threads);
        for mut next in snapshot.threads {
            if let Some((id, held)) = threads.remove_entry(&next.id) {
                next.pull_requests = next.pull_requests.or_else(|| held.pull_requests.clone());
                self.threads.insert(id, held);
            }
            self.put_thread(next);
        }
        (self.loaded, self.stale, self.error) = (true, false, None);
        self.sequence = snapshot.sequence;
        self.event_log = snapshot.event_log;
        if !same_log {
            // The database was replaced, so accepted changes are not coming.
            self.overlays.retain(|overlay| overlay.sequence.is_none());
        }
    }

    /// The server looks repositories up late; a project keeps its known one until it does.
    fn keep_repository(&self, next: &mut Project) {
        if next.repository_identity.is_none()
            && let Some(held) = self.projects.get(&next.id)
            && held.workspace_root == next.workspace_root
        {
            next.repository_identity = held.repository_identity.clone();
        }
    }

    pub(crate) fn set_stale(&mut self) {
        self.stale = true;
        self.revision = next_revision();
    }

    pub(crate) fn fail(&mut self, error: String) {
        self.error = Some(error);
        self.revision = next_revision();
    }

    /// Takes the reply of `orchestration.getArchivedShellSnapshot`.
    pub(crate) fn set_archived(&mut self, threads: Vec<Thread>) {
        let archived = self.archived.get_or_insert_default();
        let mut old = std::mem::take(archived);
        for thread in threads {
            archived.extend(old.remove_entry(&thread.id));
            put!(archived, thread);
        }
        self.revision = next_revision();
    }

    pub(crate) fn has_archived(&self) -> bool {
        self.archived.is_some()
    }

    pub(crate) fn show(
        &mut self,
        job: u64,
        thread: Id,
        change: impl Fn(&mut Thread, Timestamp, bool) + 'static,
    ) {
        let made = Timestamp::now();
        self.overlays.push(Overlay { job, thread, change: Box::new(change), made, sequence: None });
        self.settle_overlays();
    }

    /// Reports the end of a command: its place in the log, or None when it failed.
    pub(crate) fn settled(&mut self, job: u64, sequence: Option<u64>) {
        match sequence {
            Some(sequence) => {
                for overlay in self.overlays.iter_mut().filter(|overlay| overlay.job == job) {
                    overlay.sequence = Some(sequence);
                }
            }
            None => self.overlays.retain(|overlay| overlay.job != job),
        }
        self.settle_overlays();
    }

    fn settle_overlays(&mut self) {
        self.overlays.retain(|it| it.sequence.is_none_or(|sequence| sequence > self.sequence));
        self.revision = next_revision();
        let mut before = std::mem::take(&mut self.shown);
        for overlay in &self.overlays {
            let id = &overlay.thread;
            let Some(base) = self.shown.get(id).or_else(|| self.threads.get(id)) else { continue };
            let mut thread = Thread::clone(base);
            (overlay.change)(&mut thread, overlay.made, overlay.sequence.is_some());
            self.shown.insert(id.clone(), Arc::new(thread));
        }
        for (id, thread) in &mut self.shown {
            let next = Arc::make_mut(thread);
            let old = before.remove(id).or_else(|| self.threads.get(id).cloned());
            next.revision = old.as_ref().map_or(0, |old| old.revision);
            match old {
                Some(old) if *old == *next => *thread = old,
                _ => next.revision = next_revision(),
            }
        }
        let find = |id: &str| self.shown.get(id).or_else(|| self.threads.get(id));
        self.child_requests = child_requests(self.threads(), find);
    }
}

pub(crate) fn read_archived(mut snapshot: Value) -> Vec<Thread> {
    expand_all(&mut snapshot);
    take_list(&mut snapshot, "threads")
}
