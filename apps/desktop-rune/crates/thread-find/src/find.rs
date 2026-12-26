//! Find in the open thread. The server searches the whole history, loaded or not, and this keeps
//! track of which match is active and brings it into view.

use std::sync::Arc;
use std::time::Duration;

use rune::{Chord, ChordKey, ChordMod, Cx, El, Key, KeyEvent, TextEdit, Tx, el};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::intent::{Navigate, RevealItem};
use t3_core::{App, ChatPane, Panes, Route, Slot, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{DetailChanged, Item, ItemBody, Store, ThreadDetail, load_older};
use t3_ui::after;

use crate::bar::{Count, MAX_QUERY, find_bar};
use crate::matcher::ranges;

const KEY: &str = "thread-find";
const SIDE: &str = "side-thread-find";
const TYPING: Duration = Duration::from_millis(100);
const REFRESH: Duration = Duration::from_millis(300);
/// How much of the text around a match says which one is meant.
const NEAR: usize = 120;
/// Items at the end of a thread that are watched for new text.
const TAIL: usize = 32;
const NEXT: Chord = Chord::new(ChordKey::Char('g')).with(ChordMod::Primary);
const PREVIOUS: Chord = NEXT.with(ChordMod::Shift);
const USE_SELECTION: Chord = Chord::new(ChordKey::Char('e')).with(ChordMod::Primary);

/// Where to look first: the match at `occurrence` in an entry, or the first one after it. An entry
/// is a message id, or the item's id for everything else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    pub entry_id: Arc<str>,
    pub occurrence: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub near: Option<Near>,
}

/// The text on each side of a match, for picking it out when only a snippet is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Near {
    pub before: String,
    pub after: String,
}

impl Near {
    pub fn around(text: &str, start: usize, end: usize) -> Self {
        let from = text[..start].char_indices().rev().take(NEAR).last().map_or(start, |(at, _)| at);
        Self { before: text[from..start].into(), after: text[end..].chars().take(NEAR).collect() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Place {
    entry_id: Arc<str>,
    occurrence: usize,
}

impl Place {
    fn start(&self) -> Start {
        Start { entry_id: self.entry_id.clone(), occurrence: self.occurrence, near: None }
    }
}

/// Matches `start_index..start_index + count` are all in one entry.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stretch {
    entry_id: Arc<str>,
    start_index: usize,
    count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Found {
    #[serde(default = "complete")]
    complete: bool,
    total_matches: usize,
    active_index: usize,
    #[serde(rename = "match")]
    place: Option<Place>,
    #[serde(default)]
    navigation: Vec<Stretch>,
}

fn complete() -> bool {
    true
}

impl Found {
    /// The match `delta` away, wrapping around. None when its entry is not among those sent.
    fn stepped(&self, delta: isize) -> Option<(usize, Place)> {
        let total = isize::try_from(self.total_matches).ok().filter(|total| *total > 0)?;
        let next = (self.active_index as isize + delta).rem_euclid(total) as usize;
        let holds = |s: &&Stretch| (s.start_index..s.start_index + s.count).contains(&next);
        let stretch = self.navigation.iter().find(holds)?;
        let occurrence = next - stretch.start_index;
        Some((next, Place { entry_id: stretch.entry_id.clone(), occurrence }))
    }
}

struct Open {
    thread: ThreadRef,
    edit: TextEdit,
    query: Arc<str>,
    /// Where the first answer should land.
    start: Option<Start>,
    found: Option<Found>,
    failed: bool,
    asking: bool,
    /// Steps taken since the last answer.
    offset: isize,
    stream: Option<Subscription>,
    /// The match to bring into view, until its item has loaded.
    reveal: Option<Arc<str>>,
    shown: Option<Place>,
    stamp: u64,
    refreshing: bool,
    came_from: Option<String>,
}

#[derive(Default)]
struct Find {
    open: Option<Open>,
    /// Counts questions, so a late answer to an earlier one is ignored.
    turn: u64,
    viewport: Option<(ThreadRef, Arc<str>)>,
    /// Picked with Mod+E for the next time the bar opens.
    next_query: Option<String>,
    unused: TextEdit,
}

pub(crate) fn register(app: &mut App) {
    app.insert_per_window::<Panes<Find>>();
    app.fill(Slot::Overlay(KEY), overlay);
    app.command("chat.find", |app, tx| {
        if let Some(thread) = ChatPane::focused(tx).thread(app).cloned() {
            open(app, tx, &thread);
        }
    });
    app.on_per_window::<Navigate>(|app, _, Navigate(route)| {
        let pane = ChatPane::Main;
        let stays = |open: &Open| match route {
            Route::Thread(thread) => *thread == open.thread,
            Route::Home => false,
            Route::Page(_) | Route::Settings(_) => true,
        };
        let find = pane.get_mut::<Find>(app);
        if !find.open.as_ref().is_none_or(stays) {
            find.open = None;
        }
    });
    app.on_per_window::<DetailChanged>(|app, tx, DetailChanged(thread)| {
        let pane = ChatPane::of(app, thread);
        if pane.get::<Find>(app).open.as_ref().is_some_and(|open| open.thread == *thread) {
            changed(app, pane, tx);
        }
    });
}

/// Opens find over a thread, or focuses it and starts again from what is on screen.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let pane = ChatPane::of(app, thread);
    let find = pane.get_mut::<Find>(app);
    let viewport = find.viewport.as_ref().filter(|(of, _)| of == thread);
    let entry = viewport.map(|(_, item)| item.clone());
    let start = entry.map(|item| entry_of(app, thread, &item));
    let start = start.map(|entry_id| Start { entry_id, occurrence: 0, near: None });
    let find = pane.get_mut::<Find>(app);
    let query = find.next_query.take().or_else(|| {
        let open = find.open.as_ref().filter(|open| open.thread == *thread)?;
        Some(open.edit.text.clone())
    });
    show(app, tx, thread, query.unwrap_or_default(), start);
}

/// Opens find on a known match, such as a search result. Navigate to the thread first.
pub fn open_on(app: &mut App, tx: &mut Tx, thread: &ThreadRef, query: &str, start: Option<Start>) {
    show(app, tx, thread, query.into(), start);
}

fn show(app: &mut App, tx: &mut Tx, thread: &ThreadRef, query: String, start: Option<Start>) {
    let pane = ChatPane::of(app, thread);
    let find = pane.get_mut::<Find>(app);
    let before = find.open.take();
    let came_from = match before {
        Some(before) => before.came_from,
        None => tx.focused_path().map(str::to_owned),
    };
    let mut edit = TextEdit::new(query);
    (edit.anchor, edit.focus) = (0, edit.text.len());
    find.open = Some(Open {
        thread: thread.clone(),
        edit,
        query: Arc::from(""),
        start,
        found: None,
        failed: false,
        asking: false,
        offset: 0,
        stream: None,
        reveal: None,
        shown: None,
        stamp: 0,
        refreshing: false,
        came_from,
    });
    tx.focus_when_shown(format!("{}-field", key(pane)), false);
    ask(app, pane, tx);
}

/// Closes find and gives focus back to where it was.
pub fn close(app: &mut App, pane: ChatPane, tx: &mut Tx) {
    if let Some(open) = pane.get_mut::<Find>(app).open.take()
        && let Some(path) = open.came_from
    {
        tx.return_focus(path, false);
    }
}

/// Whether the bar is on screen. The composer's `thread.stop` guard should be false while it is,
/// so Escape closes find before it stops the agent.
pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    current(app, ChatPane::of(app, thread)).is_some_and(|open| open.thread == *thread)
}

/// What find looks for in a thread, if it is open there.
pub fn query<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a str> {
    let pane = ChatPane::of(app, thread);
    let open = current(app, pane).filter(|open| open.thread == *thread)?;
    Some(&*open.query).filter(|query| !query.is_empty())
}

/// The timeline says which item is first on screen, so find starts from there.
pub fn set_viewport(app: &mut App, thread: &ThreadRef, item: &str) {
    let pane = ChatPane::of(app, thread);
    let find = pane.get_mut::<Find>(app);
    if find.viewport.as_ref().is_none_or(|(of, at)| of != thread || **at != *item) {
        find.viewport = Some((thread.clone(), item.into()));
    }
}

/// Moves to the match `delta` away, wrapping around at both ends.
pub fn step(app: &mut App, pane: ChatPane, tx: &mut Tx, delta: isize) {
    let Some(open) = pane.get_mut::<Find>(app).open.as_mut() else { return };
    let Some(found) = open.found.as_mut().filter(|found| found.total_matches > 0) else { return };
    if !open.asking
        && let Some((index, place)) = found.stepped(delta)
    {
        found.active_index = index;
        found.place = Some(place);
        arrive(app, pane, tx, true);
    } else if found.complete {
        open.offset += delta;
        ask(app, pane, tx);
    }
}

/// The query and the active match within `item`, for its marks.
pub(crate) fn shown_in(
    app: &App,
    thread: &ThreadRef,
    item: &str,
) -> Option<(Arc<str>, Option<usize>)> {
    let pane = ChatPane::of(app, thread);
    let open =
        current(app, pane).filter(|open| open.thread == *thread && !open.query.is_empty())?;
    let item = app.get::<Store>().detail(thread)?.item(item)?;
    searched(item)?;
    let place = open.found.as_ref().and_then(|found| found.place.as_ref());
    let active = place.filter(|place| place.entry_id == *entry_id(item));
    Some((open.query.clone(), active.map(|place| place.occurrence)))
}

fn current(app: &App, pane: ChatPane) -> Option<&Open> {
    let panes = app.try_get::<Panes<Find>>()?;
    let find = match pane {
        ChatPane::Main => &panes.main,
        ChatPane::Side => &panes.side,
    };
    let open = find.open.as_ref()?;
    (pane.thread(app) == Some(&open.thread)).then_some(open)
}

pub fn forget_side(app: &mut App) {
    let find = ChatPane::Side.get_mut::<Find>(app);
    *find = Find { turn: find.turn + 1, ..Find::default() };
}

fn key(pane: ChatPane) -> &'static str {
    match pane {
        ChatPane::Main => KEY,
        ChatPane::Side => SIDE,
    }
}

fn entry_id(item: &Item) -> &Arc<str> {
    match &item.body {
        ItemBody::UserMessage(message) => &message.message_id,
        ItemBody::AssistantMessage(message) => &message.message_id,
        _ => &item.id,
    }
}

fn entry_of(app: &App, thread: &ThreadRef, item: &str) -> Arc<str> {
    let found = app.get::<Store>().detail(thread).and_then(|detail| detail.item(item));
    found.map_or_else(|| item.into(), |item| entry_id(item).clone())
}

/// What find looks through, as the server does: messages and plans, not reasoning or tool output.
fn searched(item: &Item) -> Option<&str> {
    match &item.body {
        ItemBody::UserMessage(_) | ItemBody::AssistantMessage(_) | ItemBody::ProposedPlan(_) => {
            item.text()
        }
        _ => None,
    }
}

fn stamp(detail: Option<&ThreadDetail>) -> u64 {
    let newest = detail.into_iter().flat_map(|detail| detail.items().rev().take(TAIL));
    newest.map(|item| item.revision).max().unwrap_or_default()
}

fn typed(app: &mut App, pane: ChatPane, tx: &mut Tx) {
    let find = pane.get_mut::<Find>(app);
    let Some(open) = find.open.as_mut() else { return };
    if open.edit.text.trim() == &*open.query {
        return;
    }
    find.turn += 1;
    let turn = find.turn;
    // The next query starts from the match on screen, so refining one does not jump away.
    if let Some(place) = open.found.take().and_then(|found| found.place) {
        open.start = Some(Start { occurrence: 0, ..place.start() });
    }
    (open.asking, open.failed, open.stream) = (true, false, None);
    if open.edit.text.trim().is_empty() {
        ask(app, pane, tx);
        return;
    }
    after(app, TYPING, move |app, tx| {
        if pane.get::<Find>(app).turn == turn {
            ask(app, pane, tx);
        }
    });
}

fn ask(app: &mut App, pane: ChatPane, tx: &mut Tx) {
    let store_stamp = {
        let open = pane.get::<Find>(app).open.as_ref();
        open.map_or(0, |open| stamp(app.get::<Store>().detail(&open.thread)))
    };
    let find = pane.get_mut::<Find>(app);
    find.turn += 1;
    let turn = find.turn;
    let Some(open) = find.open.as_mut() else { return };
    let query: Arc<str> = open.edit.text.trim().chars().take(MAX_QUERY).collect::<String>().into();
    if query != open.query {
        open.query = query;
        open.offset = 0;
    }
    (open.stream, open.failed, open.stamp) = (None, false, store_stamp);
    if open.query.is_empty() {
        (open.found, open.asking, open.reveal, open.shown) = (None, false, None, None);
        return;
    }
    open.asking = true;
    let start = open.found.as_ref().and_then(|found| found.place.as_ref()).map(Place::start);
    let start = start.or_else(|| open.start.clone());
    let (thread, offset) = (open.thread.clone(), open.offset);

    let config = server::config(app, &thread.environment);
    let has =
        |flag: &str| config.is_some_and(|c| c.get(flag).and_then(Value::as_bool) == Some(true));
    if !app.environments.contains_key(&thread.environment) || !has("threadFind") {
        let found = find_loaded(app, pane, start.as_ref(), offset);
        answered(app, pane, tx, found);
        return;
    }
    let mut input = json!({
        "threadId": thread.thread,
        "query": pane.get::<Find>(app).open.as_ref().map(|open| open.query.clone()),
        "theme": "dark",
        "noneSelectedLabel": t!(app, "None selected"),
    });
    if let Some(start) = &start {
        input["start"] = json!(start);
    }
    if offset != 0 {
        input["offset"] = json!(offset);
    }
    // The answer that lands is one of the two: a stream that counts as it goes, or one reply.
    if has("threadFindProgressive") {
        let on = move |app: &mut App, tx: &mut Tx, event| {
            if pane.get::<Find>(app).turn != turn {
                return;
            }
            match event {
                StreamEvent::Values(values) => {
                    values.into_iter().for_each(|value| received(app, pane, tx, value));
                }
                StreamEvent::End(Err(_)) => failed(app, pane),
                StreamEvent::End(Ok(())) => {}
            }
        };
        let method = "orchestration.searchThreadStream";
        let stream = app.subscribe(&thread.environment, method, input, on);
        if let Some(open) = pane.get_mut::<Find>(app).open.as_mut() {
            open.stream = stream;
        }
    } else {
        let method = "orchestration.searchThread";
        app.call(&thread.environment, method, input, move |app, tx, reply| match reply {
            _ if pane.get::<Find>(app).turn != turn => {}
            Ok(value) => received(app, pane, tx, value),
            Err(_) => failed(app, pane),
        });
    }
}

fn received(app: &mut App, pane: ChatPane, tx: &mut Tx, value: Value) {
    match Found::deserialize(value) {
        Ok(found) => answered(app, pane, tx, found),
        Err(_) => failed(app, pane),
    }
}

fn failed(app: &mut App, pane: ChatPane) {
    if let Some(open) = pane.get_mut::<Find>(app).open.as_mut() {
        (open.asking, open.failed, open.found) = (false, true, None);
    }
}

fn answered(app: &mut App, pane: ChatPane, tx: &mut Tx, found: Found) {
    let Some(open) = pane.get_mut::<Find>(app).open.as_mut() else { return };
    if found.complete {
        (open.offset, open.start) = (0, None);
    }
    open.asking = !found.complete;
    open.found = Some(found);
    arrive(app, pane, tx, false);
    refresh(app, pane);
}

/// Brings the active match into view if it is not the one already shown there.
fn arrive(app: &mut App, pane: ChatPane, tx: &mut Tx, always: bool) {
    let Some(open) = pane.get_mut::<Find>(app).open.as_mut() else { return };
    let place = open.found.as_ref().and_then(|found| found.place.clone());
    if place.is_none() || (!always && place == open.shown) {
        return;
    }
    open.reveal = place.as_ref().map(|place| place.entry_id.clone());
    open.shown = place;
    reveal(app, pane, tx);
}

fn reveal(app: &mut App, pane: ChatPane, tx: &mut Tx) {
    let Some(open) = pane.get::<Find>(app).open.as_ref() else { return };
    let Some(entry) = open.reveal.clone() else { return };
    let thread = open.thread.clone();
    let Some(detail) = app.get::<Store>().detail(&thread).filter(|detail| detail.is_loaded())
    else {
        return;
    };
    let item =
        detail.items().rev().find(|item| *entry_id(item) == entry).map(|item| item.id.clone());
    if item.is_none() && detail.has_older() && detail.older_error().is_none() {
        load_older(app, &thread);
        return;
    }
    if let Some(open) = pane.get_mut::<Find>(app).open.as_mut() {
        open.reveal = None;
    }
    if let Some(item) = item {
        app.emit(tx, RevealItem { thread, item });
    }
}

/// Follows a thread that is still being written: older pages for a match not loaded yet, and a
/// fresh count once new text settles.
fn changed(app: &mut App, pane: ChatPane, tx: &mut Tx) {
    reveal(app, pane, tx);
    refresh(app, pane);
}

fn refresh(app: &mut App, pane: ChatPane) {
    let Some(open) = pane.get::<Find>(app).open.as_ref() else { return };
    let now = stamp(app.get::<Store>().detail(&open.thread));
    let stale = now != open.stamp && !open.refreshing && !open.query.is_empty() && !open.asking;
    if !stale {
        return;
    }
    if let Some(open) = pane.get_mut::<Find>(app).open.as_mut() {
        open.refreshing = true;
    }
    after(app, REFRESH, move |app, tx| {
        let Some(open) = pane.get_mut::<Find>(app).open.as_mut() else { return };
        open.refreshing = false;
        if !open.asking {
            ask(app, pane, tx);
        }
    });
}

/// Searches only the messages this window has, for when the server cannot be asked.
fn find_loaded(app: &App, pane: ChatPane, start: Option<&Start>, offset: isize) -> Found {
    let Some(open) = pane.get::<Find>(app).open.as_ref() else { return Found::default() };
    let Some(detail) = app.get::<Store>().detail(&open.thread) else { return Found::default() };
    let mut found = Found { complete: true, ..Found::default() };
    let mut first = None;
    let mut started = start.is_none();
    for item in detail.items() {
        let here = start.is_some_and(|start| start.entry_id == *entry_id(item));
        started |= here;
        let count = searched(item).map_or(0, |text| ranges(text, &open.query).len());
        if count == 0 {
            continue;
        }
        let skip = start.filter(|_| here).map_or(0, |start| start.occurrence.min(count - 1));
        if started && first.is_none() {
            first = Some(found.total_matches + skip);
        }
        let start_index = found.total_matches;
        found.navigation.push(Stretch { entry_id: entry_id(item).clone(), start_index, count });
        found.total_matches += count;
    }
    found.active_index = first.unwrap_or_default();
    if let Some((index, place)) = found.stepped(offset) {
        (found.active_index, found.place) = (index, Some(place));
    }
    found
}

fn editor(app: &mut App, pane: ChatPane) -> &mut TextEdit {
    let Find { open, unused, .. } = pane.get_mut::<Find>(app);
    open.as_mut().map_or(unused, |open| &mut open.edit)
}

pub fn bar(app: &App, pane: ChatPane) -> Option<El> {
    let open = current(app, pane)?;
    let count = match &open.found {
        _ if open.query.is_empty() && !open.asking => Count::Idle,
        _ if open.failed => Count::Failed,
        None => Count::Searching,
        Some(found) if !found.complete && found.place.is_some() => Count::Counting,
        Some(found) if !found.complete => Count::Searching,
        Some(found) => Count::Matches { active: found.active_index, total: found.total_matches },
    };
    Some(
        find_bar(key(pane), t!(app, "Find in thread"), &open.edit)
            .on_edit(match pane {
                ChatPane::Main => |app| editor(app, ChatPane::Main),
                ChatPane::Side => |app| editor(app, ChatPane::Side),
            })
            .on_change(move |app, tx| typed(app, pane, tx))
            .on_step(move |app, tx, delta| step(app, pane, tx, delta))
            .on_close(move |app, tx| close(app, pane, tx))
            .on_retry(move |app, tx| ask(app, pane, tx))
            .count(count)
            .build(app),
    )
}

fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    let on_thread = matches!(app.route, Route::Thread(_));
    let keys = el().key("thread-find-keys").absolute(0.0, 0.0).size(0.0, 0.0);
    let keys = if on_thread { keys.on_menu_shortcut_fallback(on_key) } else { keys };
    let Some(bar) = bar(app, ChatPane::Main) else { return keys };

    let inside = |[x, y, w, _]: [f32; 4]| [x, y, w].map(f32::round);
    let area = cx
        .window_layout_with("timeline", inside)
        .or_else(|| cx.window_layout_with("thread", inside));
    let [x, y, w] = area.unwrap_or([0.0, 0.0, cx.window_width()]);
    let width = (w - 24.0).min(352.0);
    let placed = el().key("thread-find-place").absolute(x + w - width - 12.0, y + 12.0).w(width);
    el().absolute(0.0, 0.0).child(keys).child(placed.child(bar))
}

/// Keys that work wherever focus is, once nothing else has wanted them.
fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if tx.focus_within("terminal") || tx.focus_within("preview") {
        return false;
    }
    let pane = ChatPane::focused(tx);
    if USE_SELECTION.matches_tx(event, tx) {
        let Some(chosen) = tx.text_selection().map(|selection| selection.text.trim().to_owned())
        else {
            return false;
        };
        pane.get_mut::<Find>(app).next_query = Some(chosen.chars().take(MAX_QUERY).collect());
        return true;
    }
    if current(app, pane).is_none() {
        return false;
    }
    if event.key == Key::Escape {
        close(app, pane, tx);
    } else if NEXT.matches_tx(event, tx) {
        step(app, pane, tx, 1);
    } else if PREVIOUS.matches_tx(event, tx) {
        step(app, pane, tx, -1);
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_wrap_and_ask_only_for_matches_not_sent() {
        let found = Found::deserialize(json!({
            "snapshotSequence": 4, "totalMatches": 9, "activeIndex": 0,
            "match": { "entryId": "a", "runId": null, "occurrence": 0 },
            "navigation": [
                { "entryId": "a", "runId": null, "startIndex": 0, "count": 2 },
                { "entryId": "z", "runId": null, "startIndex": 8, "count": 1 },
            ],
        }))
        .unwrap();
        assert!(found.complete);
        let at = |entry: &str, occurrence| Place { entry_id: entry.into(), occurrence };
        assert_eq!(found.stepped(1), Some((1, at("a", 1))));
        assert_eq!(found.stepped(-1), Some((8, at("z", 0))));
        assert_eq!(found.stepped(2), None);
        assert_eq!(Found::default().stepped(1), None);
    }
}
