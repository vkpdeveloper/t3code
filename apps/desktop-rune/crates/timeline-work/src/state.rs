//! Which rows are open and what they show. Everything here is made in answer to a press or a
//! change in the store, so drawing only reads it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rune::Tx;
use rune_kit::AnsiLog;
use serde_json::{Value, json};
use t3_core::{App, StreamEvent, Subscription, ThreadRef};
use t3_store::{DetailChanged, Item, ItemBody, Store, load_item};

use crate::content::Content;

/// Rows of output, diff or search results shown before "Show more".
pub const FIRST_LINES: usize = 120;
const MORE_LINES: usize = 500;
/// Long enough for a row to finish closing before its inside goes away.
const CLOSED_AFTER: Duration = Duration::from_millis(600);

/// A row or a run of rows opened or closed. The timeline stops following its end when one opens,
/// so the row stays under the pointer.
pub struct Toggled {
    pub thread: ThreadRef,
    pub open: bool,
}

#[derive(Default)]
pub struct Work {
    rows: HashMap<String, Row>,
    /// Runs of rows, by the key of their first one, and whether each is on its way shut.
    groups: HashMap<String, Shutting>,
    turns: u64,
    nothing: AnsiLog,
}

/// `Some` while closing, with a number that tells this closing from a later one.
type Shutting = Option<u64>;

pub struct Row {
    thread: ThreadRef,
    item: Arc<str>,
    shutting: Shutting,
    revision: u64,
    pub content: Content,
    pub live: Option<Live>,
    pub limit: usize,
    /// The whole command shows, however long.
    pub whole_command: bool,
    /// Set once someone drags the output's edge.
    pub height: Option<f32>,
    /// Whether the missing part of the item was asked for since it last changed state.
    pub asked: bool,
    was_running: bool,
    on_screen: bool,
}

/// A command's output as the server streams it.
#[derive(Default)]
pub struct Live {
    log: AnsiLog,
    pub received: bool,
    pub truncated: bool,
    /// Set when the server kept only part of it; the path is where the rest was saved.
    pub saved: Option<Option<String>>,
    pub error: Option<String>,
    subscription: Option<Subscription>,
}

pub fn row_key(thread: &ThreadRef, item: &str) -> String {
    format!("work/{}/{}/{item}", thread.environment, thread.thread)
}

pub fn register(app: &mut App) {
    app.insert(Work::default());
    app.on(|app: &mut App, _tx, changed: &DetailChanged| {
        let work = app.get::<Work>();
        let open: Vec<_> = work
            .rows
            .iter()
            .filter(|(_, row)| row.thread == changed.0)
            .map(|(key, row)| (key.clone(), Arc::clone(&row.item)))
            .collect();
        for (key, item) in open {
            refresh(app, &key, &changed.0, &item);
        }
    });
}

impl Work {
    pub fn row(&self, key: &str) -> Option<&Row> {
        self.rows.get(key)
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.rows.get(key).is_some_and(|row| row.shutting.is_none())
    }

    /// Whether a run is open, and whether its rows still have to be drawn.
    pub fn group(&self, key: &str) -> (bool, bool) {
        let group = self.groups.get(key);
        (group.is_some_and(Option::is_none), group.is_some())
    }

    pub fn log(&self, key: &str) -> &AnsiLog {
        match self.rows.get(key) {
            Some(Row { live: Some(live), .. }) if live.received => &live.log,
            Some(Row { content: Content::Command(log), .. }) => log,
            _ => &self.nothing,
        }
    }
}

fn find(app: &App, thread: &ThreadRef, item: &str) -> Option<Arc<Item>> {
    app.get::<Store>().detail(thread)?.item(item).cloned()
}

pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Arc<str>) {
    let key = row_key(thread, item);
    let work = app.get_mut::<Work>();
    work.turns += 1;
    let turn = work.turns;
    let open = match work.rows.get_mut(&key) {
        Some(row) => {
            row.shutting = row.shutting.is_none().then_some(turn);
            row.shutting.is_none()
        }
        None => {
            let row = Row {
                thread: thread.clone(),
                item: Arc::clone(item),
                shutting: None,
                revision: 0,
                content: Content::Plain,
                live: None,
                limit: FIRST_LINES,
                whole_command: false,
                height: None,
                asked: false,
                was_running: false,
                // It was just pressed.
                on_screen: true,
            };
            work.rows.insert(key.clone(), row);
            true
        }
    };
    if open {
        refresh(app, &key, thread, item);
    } else {
        let key = key.clone();
        t3_ui::after(app, CLOSED_AFTER, move |app, tx| {
            let rows = &mut app.get_mut::<Work>().rows;
            if rows.get(&key).is_some_and(|row| row.shutting == Some(turn)) {
                rows.remove(&key);
                tx.instant();
            }
        });
    }
    settle(app, tx, thread, key, open);
}

pub fn toggle_group(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: &str) {
    let work = app.get_mut::<Work>();
    work.turns += 1;
    let turn = work.turns;
    let shutting = match work.groups.get(key) {
        Some(None) => Some(turn),
        _ => None,
    };
    work.groups.insert(key.to_owned(), shutting);
    if shutting.is_some() {
        let key = key.to_owned();
        t3_ui::after(app, CLOSED_AFTER, move |app, tx| {
            let groups = &mut app.get_mut::<Work>().groups;
            if groups.get(&key) == Some(&Some(turn)) {
                groups.remove(&key);
                tx.instant();
            }
        });
    }
    settle(app, tx, thread, key.to_owned(), shutting.is_none());
}

fn settle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: String, open: bool) {
    tx.keep_on_screen(key);
    app.emit(tx, Toggled { thread: thread.clone(), open });
}

pub fn change(app: &mut App, tx: &mut Tx, key: &str, change: impl FnOnce(&mut Row)) {
    if let Some(row) = app.get_mut::<Work>().rows.get_mut(key) {
        change(row);
        tx.animated();
    }
}

pub fn show_more(app: &mut App, tx: &mut Tx, key: &str) {
    change(app, tx, key, |row| row.limit += MORE_LINES);
}

/// Brings an open row up to date with its item, and asks for what the server held back.
fn refresh(app: &mut App, key: &str, thread: &ThreadRef, item: &Arc<str>) {
    let Some(found) = find(app, thread, item) else { return };
    let running = found.status.is_active();
    let Some(row) = app.get_mut::<Work>().rows.get_mut(key) else { return };
    if row.revision != found.revision {
        row.revision = found.revision;
        let content = Content::of(&found);
        // A later change to the item comes without the diff that was loaded for it.
        if !content.lacks_diff() || matches!(row.content, Content::Plain) {
            row.content = content;
        }
    }
    if row.was_running != running {
        row.was_running = running;
        row.asked = false;
    }
    let (asked, on_screen, streams) = (row.asked, row.on_screen, row.live.is_some());
    let is_partial = found.is_partial() || row.content.lacks_diff();
    if streams_output(app, thread, &found) {
        if on_screen && !streams {
            follow(app, key, thread, item);
        }
    } else if is_partial && !asked && !streams {
        if let Some(row) = app.get_mut::<Work>().rows.get_mut(key) {
            row.asked = true;
        }
        load_item(app, thread, item);
    }
}

fn streams_output(app: &App, thread: &ThreadRef, item: &Item) -> bool {
    let ItemBody::CommandExecution(body) = &item.body else { return false };
    (item.status.is_active() || body.output_omitted)
        && t3_prefs::server::capability(app, &thread.environment, "commandOutputStreaming")
}

/// Output streams only to rows on screen.
pub fn came_on_screen(app: &mut App, tx: &mut Tx, key: &str) {
    let Some(row) = app.get_mut::<Work>().rows.get_mut(key).filter(|row| !row.on_screen) else {
        // Another commit here would cut the row's opening short.
        return tx.live_only();
    };
    row.on_screen = true;
    let (thread, item) = (row.thread.clone(), Arc::clone(&row.item));
    refresh(app, key, &thread, &item);
}

pub fn left_screen(app: &mut App, key: &str) {
    if let Some(row) = app.get_mut::<Work>().rows.get_mut(key) {
        row.on_screen = false;
        row.live = None;
    }
}

fn follow(app: &mut App, key: &str, thread: &ThreadRef, item: &str) {
    let payload = json!({ "threadId": thread.thread, "itemId": item });
    let method = "orchestration.subscribeCommandOutput";
    let target = key.to_owned();
    let subscription =
        app.subscribe(&thread.environment, method, payload, move |app, tx, event| {
            let Some(row) = app.get_mut::<Work>().rows.get_mut(&target) else { return };
            if let Some(live) = &mut row.live {
                live.hear(event);
                tx.animated();
            }
        });
    if let Some(row) = app.get_mut::<Work>().rows.get_mut(key) {
        let mut log = AnsiLog::new();
        log.set_overwrite_cr(true);
        row.live = Some(Live { log, subscription, ..Live::default() });
    }
}

impl Live {
    fn hear(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Values(frames) => frames.iter().for_each(|frame| self.read(frame)),
            StreamEvent::End(result) => {
                self.subscription = None;
                if let Err(error) = result {
                    self.error = Some(error.to_string());
                }
            }
        }
    }

    fn read(&mut self, frame: &Value) {
        if frame["kind"] == "replace" {
            self.log.clear();
        }
        self.received = true;
        self.log.push(frame["text"].as_str().unwrap_or_default());
        self.truncated = frame["truncated"] == true;
        self.saved = frame.get("savedOutputPath").map(|path| path.as_str().map(str::to_owned));
        if frame["running"] == false {
            self.log.finish();
            self.subscription = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_output_starts_over_and_grows() {
        let mut live = Live::default();
        let frame = |kind: &str, text: &str, running: bool| json!({ "kind": kind, "text": text, "truncated": false, "running": running });
        live.hear(StreamEvent::Values(vec![
            frame("replace", "a\n", true),
            frame("append", "b", true),
        ]));
        assert_eq!(live.log.plain_text(), "a\nb");
        assert_eq!(live.saved, None);
        let mut last = frame("replace", "c\n", false);
        last["savedOutputPath"] = Value::Null;
        live.hear(StreamEvent::Values(vec![last]));
        assert_eq!(live.log.plain_text().trim_end(), "c");
        assert_eq!(live.saved, Some(None));
    }
}
