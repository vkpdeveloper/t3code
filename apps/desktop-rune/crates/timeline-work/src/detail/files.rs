//! Edits, file reads and the results of searches through files.

use rune::{El, col, row, text};
use t3_core::App;
use t3_core::intent::{OpenPanel, Panel};
use t3_prefs::t;
use t3_store::{FileChange, FileSearch, FileSearchResult, Item, Status};
use t3_ui::{Button, ButtonKind, ButtonSize, font};

use super::Open;
use super::code::{code, found};
use crate::content::Code;
use crate::labels::filled;
use crate::look::{self, file_link};
use crate::patch::Edit;

const EDIT_HEIGHT: f32 = 420.0;
const READ_HEIGHT: f32 = 256.0;
const RESULTS_HEIGHT: f32 = 384.0;

pub fn edit(app: &App, open: &Open, item: &Item, body: &FileChange, edit: &Edit) -> El {
    let c = &app.colors;
    let diff = &edit.diff;
    let path = match body.changes.as_slice() {
        [change] => change.path.clone(),
        _ => body.file_name.clone(),
    };
    let count = |known: Option<u64>, counted: usize| known.map_or(counted, |n| n as usize);
    let (added, removed) =
        (count(body.additions, diff.additions()), count(body.deletions, diff.deletions()));
    let (thread, turn, target) = (open.thread.clone(), item.run_id.clone(), path.clone());
    let target = crate::paths::relative(&target, open.root).unwrap_or(&target).to_owned();
    let open_diff = Button::new(t(app, "Open diff", &[]))
        .key(format!("{}-diff", open.key))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| {
            let panel = Panel::Diff { turn: turn.clone(), path: Some(target.clone()) };
            app.emit(tx, OpenPanel { thread: thread.clone(), panel });
        })
        .build(app);
    let header = row()
        .w_full()
        .min_h(34.0)
        .pl(12.0)
        .pr(6.0)
        .gap(10.0)
        .items_center()
        .fill(c.raised)
        .child(row().grow(1.0).w(0.0).child(file_link(
            app,
            open.thread,
            open.root,
            format!("{}-file", open.key),
            &path,
            None,
        )))
        .children((added + removed > 0).then(|| t3_diff::stat(app, added, removed)))
        .children((item.status != Status::Failed).then_some(open_diff));
    let mut panel = look::panel(app).child(header);
    if body.changes.len() > 1 || body.changes.iter().any(|change| change.old_path.is_some()) {
        let lines = body.changes.iter().map(|change| {
            let path = crate::paths::shown(&change.path, open.root);
            let words = match &change.old_path {
                Some(old) => {
                    format!("{} {} → {path}", change.operation, crate::paths::shown(old, open.root))
                }
                None => format!("{} {path}", change.operation),
            };
            text(words).font(look::code_font(app)).color(c.text_muted).wrap_anywhere().shrink()
        });
        panel = panel
            .child(t3_ui::separator(app))
            .child(col().w_full().px(12.0).py(8.0).children(lines));
    }
    if !diff.is_empty() {
        let limit = open.row.limit;
        let mut lines = col().w_full().py(4.0).child(t3_diff::inline(
            app,
            format!("{}-lines", open.key),
            diff,
            limit,
        ));
        if diff.line_count() > limit {
            lines = lines.child(look::show_more(app, open.key));
        }
        panel = panel.child(t3_ui::separator(app)).child(scroller(app, open, EDIT_HEIGHT, lines));
    } else if let Some(words) = &edit.words {
        let color = if item.status == Status::Failed { c.error } else { c.text_muted };
        let words = text(words).font(look::code_font(app)).color(color).wrap().wrap_anywhere();
        let words = words.w_full().px(12.0).py(8.0).selectable(true);
        panel = panel.child(t3_ui::separator(app)).child(scroller(app, open, EDIT_HEIGHT, words));
    } else if open.loading {
        let words = look::aside(app, &t(app, "Loading diff…", &[]));
        panel =
            panel.child(t3_ui::separator(app)).child(row().w_full().px(12.0).py(8.0).child(words));
    }
    panel
}

fn scroller(app: &App, open: &Open, height: f32, content: El) -> El {
    look::scroller(app, format!("{}-scroll", open.key), height, false, content)
}

pub fn read(
    app: &App,
    open: &Open,
    item: &Item,
    path: &str,
    lines: &Code,
    is_part: bool,
    note: Option<&str>,
) -> El {
    let c = &app.colors;
    let first = lines.first.unwrap_or(1);
    let range = is_part.then(|| {
        let last = first + lines.line_count() as u64 - 1;
        text(format!("L{first}-{last}")).font(font::SMALL).color(c.text_faint)
    });
    let header = row()
        .w_full()
        .min_h(32.0)
        .px(12.0)
        .gap(10.0)
        .items_center()
        .fill(c.raised)
        .child(row().grow(1.0).w(0.0).child(file_link(
            app,
            open.thread,
            open.root,
            format!("{}-file", open.key),
            path,
            is_part.then_some(first as u32),
        )))
        .children(range);
    let note = note.map(|note| row().w_full().px(12.0).py(6.0).child(look::aside(app, note)));
    look::panel(app)
        .child(header)
        .child(t3_ui::separator(app))
        .child(code(app, open.key, item.revision, lines, open.row, READ_HEIGHT))
        .children(note)
}

struct FileResults<'a> {
    path: &'a str,
    results: Vec<&'a FileSearchResult>,
}

/// Results under one heading per file, in the order the files first came up.
fn by_file(results: &[FileSearchResult]) -> Vec<FileResults<'_>> {
    let mut files: Vec<FileResults> = Vec::new();
    for result in results {
        match files.iter_mut().find(|file| file.path == result.file_name) {
            Some(file) => file.results.push(result),
            None => files.push(FileResults { path: &result.file_name, results: vec![result] }),
        }
    }
    files
}

/// Providers put the message of a search that failed where a result would be.
fn failure(item: &Item, body: &FileSearch) -> Option<String> {
    let [only] = body.results.as_slice() else { return None };
    if item.status != Status::Failed || only.line.is_some() {
        return None;
    }
    let words = filled(only.preview.as_deref())?;
    let json: Option<serde_json::Value> = serde_json::from_str(words).ok();
    let message = json.as_ref().and_then(|value| value["message"].as_str());
    Some(message.unwrap_or(words).to_owned())
}

pub fn search(app: &App, open: &Open, item: &Item, body: &FileSearch) -> Option<El> {
    let c = &app.colors;
    let mono = look::code_font(app);
    let pattern = filled(body.pattern.as_deref());
    let pattern_line = pattern.filter(|pattern| !open.label.contains(*pattern)).map(|pattern| {
        text(pattern).font(mono).color(c.text_prose).wrap_anywhere().shrink().selectable(true)
    });
    if let Some(words) = failure(item, body) {
        let words = text(words).font(mono).color(c.error).wrap_anywhere().shrink().selectable(true);
        return Some(col().w_full().gap(6.0).children(pattern_line).child(words));
    }
    if body.results.is_empty() {
        return pattern_line;
    }
    let version = (item.revision, open.row.limit, mono.size.to_bits());
    let results = rune::memo(format!("{}-results", open.key), version, || {
        results(app, open, &body.results, pattern)
    });
    let panel = look::panel(app).child(scroller(app, open, RESULTS_HEIGHT, results));
    Some(col().w_full().gap(6.0).children(pattern_line).child(panel))
}

fn results(app: &App, open: &Open, results: &[FileSearchResult], pattern: Option<&str>) -> El {
    let c = &app.colors;
    let mono = look::code_font(app);
    let mut left = open.row.limit;
    let shown = results.len().min(left);
    let widest = results.iter().filter_map(|result| result.line).max().unwrap_or(1);
    let gutter = (widest.max(1).ilog10() + 1) as f32 * mono.size * 0.62 + 4.0;
    let mut list = col().w_full().py(4.0);
    for (index, file) in by_file(results).into_iter().enumerate() {
        if left == 0 {
            break;
        }
        let matched = file.results.iter().filter(|result| result.line.is_some()).count();
        let count = (matched > 1).then(|| {
            let words = t(
                app,
                "{count, plural, one {{count} match} other {{count} matches}}",
                &[("count", matched.into())],
            );
            text(words).font(font::SMALL).color(c.text_faint)
        });
        let key = format!("{}-file-{index}", open.key);
        let link = file_link(app, open.thread, open.root, key, file.path, None);
        list = list.child(
            row()
                .w_full()
                .px(12.0)
                .pt(if index > 0 { 9.0 } else { 3.0 })
                .pb(3.0)
                .gap(8.0)
                .items_center()
                .child(link)
                .children(count),
        );
        for result in &file.results {
            if left == 0 {
                break;
            }
            left -= 1;
            let preview = result.preview.as_deref().unwrap_or_default();
            let line = preview.trim();
            if line.is_empty() && result.line.is_none() {
                continue;
            }
            let number = result.line.map(|line| line.to_string()).unwrap_or_default();
            let words = text(line)
                .font(mono)
                .color(c.text_muted)
                .wrap_anywhere()
                .max_lines(3)
                .text_highlights(found(app, line, pattern.filter(|_| result.line.is_some())))
                .grow(1.0)
                .w(0.0)
                .selectable(true);
            let number = row()
                .w(gutter)
                .justify_end()
                .child(text(number).font(mono).color(c.text_faint).selectable(false));
            list = list
                .child(row().w_full().px(12.0).gap(12.0).items_start().child(number).child(words));
        }
    }
    if shown < results.len() {
        list = list.child(look::show_more(app, open.key));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_gather_under_their_file() {
        let result = |file: &str, line| FileSearchResult {
            file_name: file.into(),
            line: Some(line),
            ..Default::default()
        };
        let results = [result("a", 1), result("b", 2), result("a", 3)];
        let files = by_file(&results);
        assert_eq!(files.iter().map(|file| file.path).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(files[0].results.len(), 2);
    }
}
