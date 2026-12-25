use std::ops::Range;
use std::rc::Rc;

use rune::{Color, El, GrowthSpec, PointerPress, Span, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::Store;
use t3_ui::{font, motion};

use super::{Found, Message, Progress, Results, ThreadMenu, hold, open};

/// Letters kept before the first match of a snippet, so a narrow row still shows it.
const LEAD: usize = 18;
/// A title and its icon share this height, so they stay level above a snippet.
const LINE: f32 = 20.0;

/// The results as rows, for a scroller to hold. `icon` draws a thread's project, 16 wide.
pub fn list(
    app: &App,
    results: &Rc<Results>,
    highlighted: Option<usize>,
    icon: fn(&App, &ThreadRef) -> El,
) -> El {
    if highlighted.is_some_and(|at| at > 0) {
        hold(app);
    }
    let note =
        |label: String, ink: Color| text(label).font(font::SMALL).color(ink).wrap().px(8.0).py(8.0);
    let c = &app.colors;
    let note = match (results.progress, results.threads.is_empty()) {
        (Progress::Searching, _) => {
            Some(note(t!(app, "Searching thread messages…"), c.text_faint).key("search-note"))
        }
        (Progress::Failed, _) => {
            Some(note(t!(app, "Couldn't search thread messages"), c.error).key("search-note"))
        }
        (Progress::Done, true) => {
            Some(note(t!(app, "No threads found"), c.text_faint).key("search-note"))
        }
        (Progress::Done, false) => None,
    };
    let key = |thread: &ThreadRef| format!("{}/{}", thread.environment, thread.thread);
    let chosen = highlighted.and_then(|at| results.threads.get(at)).map(|it| key(&it.thread));
    let (keys, rows) = (results.clone(), results.clone());
    let rows = col().w_full().key("search-rows").growth(GrowthSpec::default()).virtual_rows(
        results.threads.len(),
        36.0,
        move |_: &App, at| key(&keys.threads[at].thread).into(),
        move |app: &App, at| result(app, &rows.threads[at], highlighted == Some(at), icon),
    );
    let rows = rows.reveal_selected(true).virtual_selected_row(chosen.as_deref());
    let label = t!(app, "Thread search results");
    col().w_full().key("search-results").role("listbox").label(label).child(rows).children(note)
}

fn result(app: &App, found: &Found, on: bool, icon: fn(&App, &ThreadRef) -> El) -> El {
    let c = &app.colors;
    let Some(thread) = app.get::<Store>().thread(&found.thread) else { return row() };
    let style = if thread.is_settled() { font::ROW } else { font::ROW_MEDIUM };
    let title = text(thread.title.clone())
        .font(style)
        .color(if thread.is_settled() { c.text_muted } else { c.text })
        .spans(bold(&found.title, c.text_strong))
        .truncate()
        .grow(1.0)
        .w(0.0);
    let ago = text(tr(app).ago_short(thread.active_at().0, now_ms()));
    let number = found
        .pull_request
        .map(|number| text(format!("#{number}")).font(font::TINY).color(c.text_strong));
    let top = row()
        .w_full()
        .h(LINE)
        .gap(6.0)
        .items_center()
        .child(title)
        .children(number)
        .child(ago.font(font::TINY).color(c.text_faint));
    let body = col().grow(1.0).w(0.0).child(top);
    let body = body.children(found.message.as_ref().map(|message| quote(app, message)));
    let (pick, label) = (found.thread.clone(), thread.title.clone());
    let menu = pick.clone();
    let line = row()
        .w_full()
        .min_h(36.0)
        .px(8.0)
        .py(if found.message.is_some() { 6.0 } else { 8.0 })
        .gap(8.0)
        .radius(8.0)
        .hover_fill(c.hover())
        .role("option")
        .label(label)
        .a11y_selected(on)
        .on_press(move |app: &mut App, tx: &mut Tx| open(app, tx, &pick))
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            app.emit(tx, ThreadMenu { thread: menu.clone(), point: [press.x, press.y] });
        })
        .child(row().h(LINE).items_center().child(icon(app, &found.thread)))
        .child(body);
    line.children(on.then(|| motion::selection(app, "thread-search", 8.0)))
}

fn quote(app: &App, message: &Message) -> El {
    let c = &app.colors;
    let who = if message.by_user { t!(app, "You:") } else { t!(app, "Agent:") };
    let (snippet, marks) = trimmed(message);
    let said = text(snippet).font(font::SMALL).color(c.text_muted).spans(bold(&marks, c.text));
    row()
        .w_full()
        .gap(4.0)
        .child(text(who).font(font::SMALL).color(c.text_faint))
        .child(said.truncate().grow(1.0).w(0.0))
}

fn bold(ranges: &[Range<usize>], ink: Color) -> Vec<Span> {
    ranges.iter().map(|at| Span::new(at.start, at.end).weight(600.0).color(ink)).collect()
}

/// The snippet on one line, begun at a word shortly before its first match.
fn trimmed(message: &Message) -> (String, Vec<Range<usize>>) {
    let text = &message.snippet;
    let first = message.marks.first().map_or(0, |mark| mark.start);
    let near = text[..first].char_indices().rev().nth(LEAD).map_or(0, |(at, _)| at);
    let cut = match text[near..first].find(char::is_whitespace) {
        Some(space) if near > 0 => {
            let rest = &text[near + space..first];
            near + space + rest.len() - rest.trim_start().len()
        }
        _ => near,
    };
    // Every space here is one byte for one byte, so the marks stay where they are.
    let line = text[cut..].replace(['\n', '\r', '\t'], " ");
    if cut == 0 {
        return (line, message.marks.clone());
    }
    let shift = |at: usize| at - cut + '…'.len_utf8();
    let marks = message.marks.iter().map(|at| shift(at.start)..shift(at.end)).collect();
    (format!("…{line}"), marks)
}
