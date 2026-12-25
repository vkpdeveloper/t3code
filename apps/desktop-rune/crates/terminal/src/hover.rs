//! The link under the pointer: found in the output, checked with the server when it is a path,
//! and opened with Control (Command on a Mac) and a click.

use std::ops::Range;
use std::time::{Duration, Instant};

use alacritty_terminal::Term;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use rune::Tx;
use serde_json::{Value, json};
use t3_core::App;
use t3_core::intent::{OpenPanel, Panel};
use t3_ui::open_link;

use crate::emulator::Outbox;
use crate::links;
use crate::session::{self, Key};
use crate::state::{self, Terminals};

/// A build can create or delete a file, so an answer about one is good for this long.
const FRESH: Duration = Duration::from_secs(10);
/// A program can print one endless line.
const MAX_WRAPPED: i32 = 32;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Url(String),
    File { path: String, line: Option<u32> },
    Folder,
}

/// What the server said about a path.
#[derive(Clone, Copy, Debug)]
pub struct Checked {
    asked: Instant,
    /// `true` for a folder. `None` while unanswered, or when nothing is there.
    folder: Option<bool>,
}

type Cells = Vec<(Line, Range<usize>)>;

/// A line of output joined over the rows it wraps, with the cell each byte came from.
fn joined(term: &Term<Outbox>, at: Line) -> (String, Vec<(Line, usize)>) {
    let last = term.last_column();
    let wraps = |line: Line| term.grid()[line][last].flags.contains(Flags::WRAPLINE);
    let mut first = at;
    while first > term.topmost_line() && at.0 - first.0 < MAX_WRAPPED && wraps(first - 1) {
        first -= 1;
    }
    let (mut text, mut cells) = (String::new(), Vec::new());
    let mut line = first;
    loop {
        for (col, cell) in term.grid()[line].into_iter().enumerate() {
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if !cell.flags.intersects(spacer) {
                text.push(cell.c);
                cells.resize(text.len(), (line, col));
            }
        }
        if line >= term.bottommost_line() || line.0 - at.0 >= MAX_WRAPPED || !wraps(line) {
            return (text, cells);
        }
        line += 1;
    }
}

fn spans(cells: &[(Line, usize)]) -> Cells {
    let mut spans = Cells::new();
    for (line, col) in cells {
        match spans.last_mut() {
            Some((last, range)) if last == line => range.end = col + 1,
            _ => spans.push((*line, *col..col + 1)),
        }
    }
    spans
}

/// The link at a cell, as written. A link the program marked itself wins over one we recognise.
fn at(term: &Term<Outbox>, point: Point) -> Vec<(links::Kind, String, Cells)> {
    if let Some(link) = term.grid()[point].hyperlink() {
        let row = &term.grid()[point.line];
        let same = |col: &usize| row[Column(*col)].hyperlink().as_ref() == Some(&link);
        let start = (0..=point.column.0).rev().take_while(same).last().unwrap_or(point.column.0);
        let end = (point.column.0..term.columns()).take_while(same).last().unwrap_or(start);
        let uri = link.uri().to_owned();
        let file = uri.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"));
        let kind = if file { links::Kind::Path } else { links::Kind::Url };
        return vec![(kind, uri, vec![(point.line, start..end + 1)])];
    }
    let (text, cells) = joined(term, point.line);
    let under =
        |link: &links::Link| cells[link.range.clone()].contains(&(point.line, point.column.0));
    let found = links::find(&text).into_iter().filter(under);
    found.map(|link| (link.kind, link.text, spans(&cells[link.range]))).collect()
}

/// Marks the link at a visible cell. Paths count only once the server has found them.
pub fn update(app: &mut App, key: &Key, cell: Option<(usize, usize)>) {
    let Some(session) = session::get(app, key) else { return };
    let found = cell.map(|(col, row)| {
        let engine = session.shared.engine.lock();
        at(&engine.term, engine.point(col, row))
    });
    let mut link = None;
    let mut unknown = Vec::new();
    for (kind, text, cells) in found.into_iter().flatten() {
        if kind == links::Kind::Url {
            link = Some((cells, Target::Url(text)));
            break;
        }
        let cwd = state::folder(app, key).unwrap_or_default();
        let (path, line) = links::resolve(&text, &cwd);
        let place = (key.thread.environment.clone(), path.clone());
        let checked = app.get::<Terminals>().files.get(&place);
        if checked.is_none_or(|checked| checked.asked.elapsed() > FRESH) {
            unknown.push(path.clone());
        }
        if let Some(folder) = checked.and_then(|checked| checked.folder) {
            let target = if folder { Target::Folder } else { Target::File { path, line } };
            link = Some((cells, target));
            break;
        }
    }
    if let Some(session) = session::get_mut(app, key) {
        session.pane.over = cell;
        session.pane.link = link;
    }
    if !unknown.is_empty() {
        check(app, key, unknown);
    }
}

fn check(app: &mut App, key: &Key, paths: Vec<String>) {
    let environment = key.thread.environment.clone();
    let files = &mut app.get_mut::<Terminals>().files;
    files.retain(|_, checked| checked.asked.elapsed() < FRESH);
    for path in &paths {
        let checked = Checked { asked: Instant::now(), folder: None };
        files.insert((environment.clone(), path.clone()), checked);
    }
    let key = key.clone();
    let payload = json!({ "paths": paths });
    app.call(
        &key.thread.environment.clone(),
        "filesystem.getMetadata",
        payload,
        move |app, _, result| {
            let Ok(result) = result else { return };
            let entries = result.get("entries").and_then(Value::as_array);
            for (path, entry) in paths.into_iter().zip(entries.into_iter().flatten()) {
                let folder = match entry.get("kind").and_then(Value::as_str) {
                    Some("directory") => Some(true),
                    Some("file") => Some(false),
                    _ => None,
                };
                let checked = Checked { asked: Instant::now(), folder };
                app.get_mut::<Terminals>().files.insert((environment.clone(), path), checked);
            }
            if let Some(over) = session::get(app, &key).and_then(|session| session.pane.over) {
                update(app, &key, Some(over));
            }
        },
    );
}

pub fn open(app: &mut App, tx: &mut Tx, key: &Key, target: Target) {
    let panel = match target {
        Target::Url(url) => return open_link(app, tx, &url),
        Target::Folder => Panel::Files,
        Target::File { path, line } => {
            // The file panel names files from the thread's folder.
            let folder = session::cwd(app, &key.thread).unwrap_or_default();
            let inside = path.strip_prefix(folder.trim_end_matches('/'));
            let inside = inside.and_then(|rest| rest.strip_prefix('/')).map(str::to_owned);
            Panel::File { path: inside.unwrap_or(path), line }
        }
    };
    app.emit(tx, OpenPanel { thread: key.thread.clone(), panel });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulator::{Engine, Size};
    use crate::palette::Theme;

    #[test]
    fn a_wrapped_link_is_one_link() {
        let c = rune::Color::srgb(0xffffff);
        let theme = Theme { text: c, background: c, cursor: c, selection: c, found: c, link: c };
        let mut engine = Engine::new(theme);
        engine.fit(Size { cols: 20, rows: 5 });
        engine.advance("see 漢 https://example.com/a/long/path ok\r\n".as_bytes());
        let found = at(&engine.term, Point::new(Line(1), Column(3)));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, "https://example.com/a/long/path");
        assert_eq!(found[0].2, vec![(Line(0), 7..20), (Line(1), 0..18)]);
        assert!(at(&engine.term, Point::new(Line(0), Column(1))).is_empty());

        engine.advance(b"\x1b]8;;https://t3.gg\x1b\\docs\x1b]8;;\x1b\\");
        let found = at(&engine.term, Point::new(Line(3), Column(2)));
        assert_eq!(found[0].1, "https://t3.gg");
        assert_eq!(found[0].2, vec![(Line(3), 0..4)]);
    }
}
