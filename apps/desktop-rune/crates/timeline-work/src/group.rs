//! A run of steps behind one line that sums them up.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, col, el, row, text};
use rune_kit::ScrollBar;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{Item, ItemBody, Store};
use t3_ui::{Icon, icon, motion};

use crate::detail;
use crate::entry::{Action, Entry, Progress, changed_lines};
use crate::labels::Words;
use crate::look::{self, GAP, INDENT, LINE, MARK, TEXT};
use crate::row::{Line, Place};
use crate::state::{self, Work};
use crate::{row as step, summary, thought};

const LIST_HEIGHT: f32 = 288.0;
/// More room once a step inside is open, so its details are not read through a slot.
const OPEN_LIST_HEIGHT: f32 = 560.0;

pub fn draw(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, ids: &[Arc<str>], active: bool) -> El {
    let Some(detail) = app.get::<Store>().detail(thread) else { return el() };
    let items: Vec<&Arc<Item>> = ids
        .iter()
        .filter_map(|id| detail.item(id))
        .filter(|item| Entry::new(item).is_visible())
        .collect();
    if items.is_empty() {
        return el();
    }
    // Named after the first id asked for, so it stays open while its steps come and go.
    let key = format!("{}-group", state::row_key(thread, &ids[0]));
    let tools: Vec<_> = items.iter().filter(|item| !Entry::new(item).is_thought()).collect();
    if let [only] = tools.as_slice()
        && items.len() == 1
    {
        return step::draw(app, cx, thread, only, Place::Alone);
    }

    let (open, has_rows) = app.get::<Work>().group(&key);
    let root = look::root(app, thread);
    let tr = t3_prefs::tr(app);
    let words = Words { tr: &tr, root: &root };
    let mut hash = DefaultHasher::new();
    items.iter().for_each(|item| item.revision.hash(&mut hash));
    let version = (hash.finish(), active, open, tr.code(), &root);
    let head = rune::memo(format!("{key}-head"), version, || {
        head(app, thread, &items, active, open, &words, &key)
    });

    let rows = if !has_rows {
        el()
    } else if tools.is_empty() {
        let inside = items.iter().map(|item| thinking(app, cx, thread, item));
        col().w_full().pl(INDENT).py(4.0).gap(8.0).children(inside.collect::<Vec<_>>())
    } else {
        list(app, cx, thread, &items, active, &key)
    };
    col()
        .key(key.clone())
        .w_full()
        .role("group")
        .label(t(app, "Activity", &[]))
        .child(head)
        .child(motion::expand(format!("{key}-below"), open, rows))
}

fn head(
    app: &App,
    thread: &ThreadRef,
    items: &[&Arc<Item>],
    active: bool,
    open: bool,
    words: &Words,
    key: &str,
) -> El {
    let entries: Vec<_> = items.iter().map(|item| Entry::new(item)).collect();
    let live = if active { under_way(&entries) } else { None };
    let last_tool = entries.iter().rev().find(|entry| !entry.is_thought());
    let (glyph, label, progress) = match live {
        Some(entry) => (entry.icon(), words.live(entry), Progress::Running),
        None => {
            let summary = summary::of(words.tr, &entries);
            let failed = last_tool.is_some_and(Entry::failed);
            (summary.icon, summary.text, if failed { Progress::Failed } else { Progress::Done })
        }
    };
    let line = Line {
        key: format!("{key}-line"),
        icon: glyph,
        label,
        progress,
        warns: false,
        opens: Some(open),
        at: items.first().map(|item| item.started_at.unwrap_or(item.updated_at)),
        changed: live.is_none().then(|| changed_lines(items.iter().map(|item| &***item))).flatten(),
    };
    let (thread, target) = (thread.clone(), key.to_owned());
    let line = line.build(app, words.tr, move |app, tx| {
        state::toggle_group(app, tx, &thread, &target);
    });
    let latest_thought = live.filter(|_| !open).and_then(|_| latest_thought(items));
    let shows = latest_thought.is_some();
    let thought = latest_thought.map_or_else(el, |words| {
        let c = &app.colors;
        let mark = row().size(MARK, LINE).center();
        let words = text(words).font(TEXT).color(c.text_muted).wrap().max_lines(4);
        row()
            .w_full()
            .gap(GAP)
            .items_start()
            .child(mark.child(icon(Icon::Brain, 16.0).color(c.text_faint)))
            .child(words.grow(1.0).w(0.0).py(3.0))
    });
    col().w_full().child(motion::expand(format!("{key}-latest"), shows, thought)).child(line)
}

/// The step a working group is named after: the latest one running. A read or a search ends almost
/// as soon as it starts, so beside another running tool it is only waiting and gives way.
fn under_way<'e, 'a>(entries: &'e [Entry<'a>]) -> Option<&'e Entry<'a>> {
    let running = || entries.iter().rev().filter(|entry| entry.progress == Progress::Running);
    let is_quick = |entry: &&Entry| {
        matches!(entry.action, Action::Read | Action::FileSearch | Action::CodeSearch)
    };
    let tools = || running().filter(|entry| !entry.is_thought());
    tools().find(|entry| !is_quick(entry)).or_else(|| tools().next()).or_else(|| running().next())
}

/// The latest thought as a line above the step it led to.
fn latest_thought(items: &[&Arc<Item>]) -> Option<String> {
    let body = items.iter().rev().find_map(|item| match &item.body {
        ItemBody::Reasoning(body) if !body.text.trim().is_empty() => Some(body),
        _ => None,
    })?;
    Some(thought::live_line(&body.text)).filter(|line| !line.is_empty())
}

fn thinking(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &Item) -> El {
    let ItemBody::Reasoning(body) = &item.body else { return el() };
    let key = state::row_key(thread, &item.id);
    detail::thought(app, cx, &key, thread, &body.text, body.streaming, false)
}

fn list(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    items: &[&Arc<Item>],
    active: bool,
    key: &str,
) -> El {
    let work = app.get::<Work>();
    let any_open = items.iter().any(|item| work.is_open(&state::row_key(thread, &item.id)));
    let most = if any_open { OPEN_LIST_HEIGHT } else { LIST_HEIGHT };
    let most = most.min(cx.window_height() * if any_open { 0.7 } else { 0.5 });
    let rows: Vec<_> =
        items.iter().map(|item| step::draw(app, cx, thread, item, Place::List)).collect();
    col()
        .key(format!("{key}-list"))
        .w_full()
        .pl(INDENT)
        .max_h(most)
        .role("list")
        .label(t(app, "Tool calls", &[]))
        .scroll(ScrollSpec { stick_bottom: active })
        .scroll_edge_fade(20.0)
        .children(rows)
        .scroll_bar(&app.kit)
}
