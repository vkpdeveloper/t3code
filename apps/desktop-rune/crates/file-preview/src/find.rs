//! Find in the open file.

use std::ops::Range;

use rune::{El, TextEdit, TextHighlight, Tx, el, row};
use t3_core::App;
use t3_prefs::t;
use t3_thread_find::{Count, find_bar, ranges};

use crate::asset;
use crate::large;
use crate::state::{Content, FileKey, Files};

/// Shorter texts are searched at once, so matches keep up with typing.
const AT_ONCE: usize = 256 * 1024;
/// Marks drawn in the editor to each side of the current match.
const MARKED: usize = 500;

#[derive(Default)]
pub struct Find {
    pub query: TextEdit,
    file: Option<FileKey>,
    hits: Vec<Range<usize>>,
    active: usize,
    /// Tells the newest search's answer from an older one's.
    search: u64,
    searching: bool,
}

impl Find {
    pub fn is_open(&self, key: &FileKey) -> bool {
        self.file.as_ref() == Some(key)
    }

    /// Matches overlapping `bytes`, and whether each is the current one.
    pub fn within(&self, key: &FileKey, bytes: Range<usize>) -> Vec<(Range<usize>, bool)> {
        if !self.is_open(key) {
            return Vec::new();
        }
        let first = self.hits.partition_point(|hit| hit.end <= bytes.start);
        let hits = self.hits.iter().enumerate().skip(first);
        hits.take_while(|(_, hit)| hit.start < bytes.end)
            .map(|(at, hit)| {
                (hit.start.max(bytes.start)..hit.end.min(bytes.end), at == self.active)
            })
            .collect()
    }

    /// The matches around the current one, as many as are worth painting at once.
    pub fn near(&self, key: &FileKey) -> Vec<(Range<usize>, bool)> {
        if !self.is_open(key) {
            return Vec::new();
        }
        let first = self.active.saturating_sub(MARKED);
        let hits = self.hits.iter().enumerate().skip(first).take(MARKED * 2);
        hits.map(|(at, hit)| (hit.clone(), at == self.active)).collect()
    }
}

pub fn highlight(app: &App, range: Range<usize>, active: bool) -> TextHighlight {
    let mark = app.colors.attention;
    let mark = TextHighlight::new(range, mark.alpha(if active { 0.55 } else { 0.2 }));
    mark.radius(2.0).pad(0.0)
}

fn field(key: &FileKey) -> String {
    format!("{}:find-field", key.id())
}

pub fn open(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let files = app.get_mut::<Files>();
    let chosen = files.text(key).map(|text| text.edit.selected().to_owned());
    let chosen = chosen.filter(|it| !it.is_empty() && it.len() <= 200 && !it.contains('\n'));
    if let Some(chosen) = chosen {
        files.find.query = TextEdit::new(chosen);
    }
    files.find.file = Some(key.clone());
    tx.focus_when_shown(field(key), false);
    search(app, tx, key, true);
}

pub fn close(app: &mut App, tx: &mut Tx) {
    let find = &mut app.get_mut::<Files>().find;
    find.hits.clear();
    find.search += 1;
    find.searching = false;
    if let Some(key) = find.file.take() {
        tx.focus(crate::editor::editor_key(&key), false);
    }
}

/// The text changed, so its matches moved.
pub fn refresh(app: &mut App, tx: &mut Tx, key: &FileKey) {
    if app.get::<Files>().find.is_open(key) {
        search(app, tx, key, false);
    }
}

fn search(app: &mut App, tx: &mut Tx, key: &FileKey, go: bool) {
    let files = app.get_mut::<Files>();
    files.find.search += 1;
    let request = files.find.search;
    let query = files.find.query.text.clone();
    let (text, from) = match files.file(key).map(|file| &file.content) {
        Some(Content::Text(text)) => (text.edit.text.as_str().into(), text.edit.range().0),
        Some(Content::Large(large)) => (large.text.clone(), 0),
        _ => (std::sync::Arc::from(""), 0),
    };
    if query.trim().is_empty() || text.is_empty() {
        files.find.hits.clear();
        files.find.searching = false;
        return;
    }
    if text.len() <= AT_ONCE {
        return found(app, tx, key, find_all(&text, &query), from, go);
    }
    files.find.searching = true;
    let key = key.clone();
    asset::run(
        app,
        move || find_all(&text, &query),
        move |app, tx, hits| {
            let find = &app.get::<Files>().find;
            if find.search == request && find.is_open(&key) {
                found(app, tx, &key, hits, from, go);
            }
        },
    );
}

fn found(
    app: &mut App,
    tx: &mut Tx,
    key: &FileKey,
    hits: Vec<Range<usize>>,
    from: usize,
    go: bool,
) {
    let find = &mut app.get_mut::<Files>().find;
    find.searching = false;
    find.hits = hits;
    if go {
        let next = find.hits.partition_point(|hit| hit.start < from);
        find.active = if next < find.hits.len() { next } else { 0 };
        show_active(app, tx, key);
    } else {
        find.active = find.active.min(find.hits.len().saturating_sub(1));
    }
}

/// Searches a few lines at a time, so that a long text needs no second copy as long as itself.
fn find_all(text: &str, query: &str) -> Vec<Range<usize>> {
    const STEP: usize = 64 * 1024;
    let mut found = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let near = (start + STEP).min(text.len());
        let rest = text.as_bytes()[near..].iter().position(|byte| *byte == b'\n');
        let end = rest.map_or(text.len(), |at| near + at + 1);
        found.extend(
            ranges(&text[start..end], query)
                .into_iter()
                .map(|hit| start + hit.start..start + hit.end),
        );
        start = end;
    }
    found
}

fn step(app: &mut App, tx: &mut Tx, delta: isize) {
    let find = &mut app.get_mut::<Files>().find;
    let Some(key) = find.file.clone().filter(|_| !find.hits.is_empty()) else { return };
    let count = find.hits.len() as isize;
    find.active = (find.active as isize + delta).rem_euclid(count) as usize;
    show_active(app, tx, &key);
}

fn show_active(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let files = app.get::<Files>();
    let Some(hit) = files.find.hits.get(files.find.active).cloned() else { return };
    match files.file(key).map(|file| &file.content) {
        Some(Content::Text(_)) => crate::editor::center(tx, key, hit.start),
        Some(Content::Large(text)) => {
            let line = text.line_at(hit.start);
            large::center(tx, key, line);
        }
        _ => {}
    }
}

/// The bar over the top right corner of the text.
pub fn bar(app: &App, key: &FileKey) -> Option<El> {
    let find = &app.get::<Files>().find;
    if !find.is_open(key) {
        return None;
    }
    let count = if find.query.text.trim().is_empty() {
        Count::Idle
    } else if find.searching {
        Count::Searching
    } else {
        Count::Matches { active: find.active, total: find.hits.len() }
    };
    let of = key.clone();
    let bar = find_bar(format!("{}:find", key.id()), t(app, "Find", &[]), &find.query)
        .on_edit(|app| &mut app.get_mut::<Files>().find.query)
        .on_change(move |app, tx| search(app, tx, &of, true))
        .on_step(step)
        .on_close(close)
        .count(count)
        .build(app);
    let bar = el().grow(1.0).shrink().max_w(320.0).child(bar);
    let place = row().key("find-place").justify_end().child(bar);
    Some(place.pin(Some(12.0), Some(8.0), Some(14.0), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_past_the_first_step_keep_their_place() {
        let mut text = "filler line\n".repeat(20_000);
        text.push_str("Needle\n");
        let hits = find_all(&text, "needle");
        assert_eq!(hits.len(), 1);
        assert_eq!(&text[hits[0].clone()], "Needle");
        assert_eq!(find_all(&text, "filler").len(), 20_000);
    }
}
