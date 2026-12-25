//! Comments on lines, written in the diff and handed to the thread's composer.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text};
use rune_kit::diff::{Annotation, FileDiff, LineKind, LineRange, LineRef, Side};
use t3_core::intent::AddContext;
use t3_core::{App, ThreadRef, motion};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, font, text_area};

use crate::model::{Diffs, Draft};
use crate::paths;
use crate::scope::{self, Scope};

const FIELD: &str = "diff-comment";
/// About as much code as a comment can quote and still be read as a comment.
const MAX_QUOTE: usize = 24_000;

pub fn start(app: &mut App, tx: &mut Tx, thread: &ThreadRef, range: LineRange) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let Some(path) = panel.entry(range.file).map(|entry| entry.path.clone()) else { return };
    let (start, end) = in_order(&panel.diff.files()[range.file], range.start, range.end);
    panel.diff.set_selection(Some(LineRange { file: range.file, start, end }));
    panel.draft = Some(Draft { path, start, end, edit: TextEdit::default() });
    panel.place_notes();
    tx.motion(motion::LAYOUT);
    tx.focus(FIELD, false);
}

fn cancel(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    panel.draft = None;
    panel.diff.set_selection(None);
    panel.place_notes();
    tx.motion(motion::LAYOUT);
}

fn submit(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let (id, title) = section(app, thread);
    let panel = app.get::<Diffs>().panel(thread);
    let context = panel.and_then(|panel| {
        let draft = panel.draft.as_ref()?;
        let file = panel.file_of(&draft.path)?;
        let text = panel.diff.attached_text(file).map(|text| &**text);
        let quote = quote(&panel.diff.files()[file], text, draft.start, draft.end)?;
        Some(AddContext {
            thread: thread.clone(),
            label: format!("{} {}", paths::file_name(&draft.path), quote.range_label),
            body: quote.review_comment(&id, &title, &draft.path, &draft.edit.text),
        })
    });
    cancel(app, tx, thread);
    if let Some(context) = context {
        app.emit(tx, context);
    }
}

/// How the agent is told where the commented lines came from.
fn section(app: &App, thread: &ThreadRef) -> (String, String) {
    let target = scope::target(app, thread);
    let title = crate::menus::scope_label(app, thread, &target.scope);
    let detail = app.get::<Store>().detail(thread);
    let id = match &target.scope {
        Scope::Branch => "branch".to_owned(),
        Scope::Uncommitted => "unstaged".to_owned(),
        Scope::Commit(sha) => format!("commit:{sha}"),
        Scope::Turn(run) => format!("turn:{run}"),
        Scope::Thread => "thread".to_owned(),
        Scope::LatestTurn => {
            let run = detail.and_then(|detail| Some(scope::turns(detail).first()?.run.clone()));
            format!("turn:{}", run.unwrap_or_default())
        }
    };
    (id, title)
}

pub fn draft(app: &App, thread: &ThreadRef, mark: &Annotation) -> El {
    let c = &app.colors;
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return col() };
    let Some(draft) = &panel.draft else { return col() };
    let file = &panel.diff.files()[mark.file];
    let attached = panel.diff.attached_text(mark.file).map(|text| &**text);
    let range = quote(file, attached, draft.start, draft.end)
        .map_or_else(String::new, |quote| quote.range_label);
    let empty = draft.edit.text.trim().is_empty();
    let act = |run: fn(&mut App, &mut Tx, &ThreadRef)| {
        let thread = thread.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread)
    };
    let (owner, keys) = (thread.clone(), thread.clone());
    let label = t3_prefs::t(app, "Comment on lines {range}", &[("range", range.into())]);
    let field = text_area(&draft.edit, label, 3, 12)
        .placeholder(t3_prefs::t(app, "Add a comment\u{2026}", &[]))
        .on_edit(move |app: &mut App| {
            &mut app.get_mut::<Diffs>().panel_mut(&owner).draft_mut().edit
        })
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx| match event.key {
            Key::Escape => {
                cancel(app, tx, &keys);
                true
            }
            Key::Enter if event.mods.cmd || event.mods.ctrl => {
                let panel = app.get_mut::<Diffs>().panel_mut(&keys);
                if !panel.draft_mut().edit.text.trim().is_empty() {
                    submit(app, tx, &keys);
                }
                true
            }
            _ => false,
        })
        .build(&app.kit)
        .key(FIELD);
    let hint =
        if cfg!(target_os = "macos") { "\u{2318} Enter to send" } else { "Ctrl + Enter to send" };
    let send = if empty { "Quote" } else { "Comment" };
    let buttons = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(text(t3_prefs::t(app, hint, &[])).font(font::TINY).color(c.text_faint).truncate())
        .child(row().grow(1.0))
        .child(
            Button::new(t3_prefs::t(app, "Cancel", &[]))
                .ghost()
                .size(ButtonSize::Xs)
                .on_press(act(cancel))
                .build(app),
        )
        .child(
            Button::new(t3_prefs::t(app, send, &[]))
                .primary()
                .size(ButtonSize::Xs)
                .on_press(act(submit))
                .build(app),
        );
    let card = col()
        .w_full()
        .max_w(640.0)
        .gap(8.0)
        .padding(8.0)
        .radius(10.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .child(field)
        .child(buttons);
    col().w_full().px(12.0).py(8.0).fill(c.canvas).child(card)
}

/// One line of a file as a comment can quote it.
#[derive(Clone, Debug, PartialEq)]
struct Quoted {
    kind: LineKind,
    old: Option<u32>,
    new: Option<u32>,
    text: String,
}

/// The lines a comment is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    /// `12`, `+12`, or `+12 to +15`.
    pub range_label: String,
    /// A small patch with the lines, each run under its own `@@` header.
    pub patch: String,
    /// Places in the file's list of lines.
    rows: (usize, usize),
}

impl Quote {
    /// The text the agent reads. The web app parses the same form back into a chip.
    pub fn review_comment(&self, id: &str, title: &str, path: &str, comment: &str) -> String {
        let fence = "`".repeat(longest_run(&self.patch).max(2) + 1);
        let (start, end) = self.rows;
        format!(
            "<review_comment sectionId=\"{}\" sectionTitle=\"{}\" filePath=\"{}\" \
             startIndex=\"{start}\" endIndex=\"{end}\" rangeLabel=\"{}\">\n{}\n{fence}diff\n{}\n\
             {fence}\n</review_comment>",
            escape(id),
            escape(title),
            escape(path),
            escape(&self.range_label),
            comment.trim(),
            self.patch.trim_end(),
        )
    }
}

fn longest_run(text: &str) -> usize {
    text.split(|letter| letter != '`').map(str::len).max().unwrap_or(0)
}

fn escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The file's lines from top to bottom. With its whole text, the unchanged ones between hunks too.
fn lines(file: &FileDiff, whole: Option<&str>) -> Vec<Quoted> {
    let whole: Vec<&str> = whole.map(|text| text.lines().collect()).unwrap_or_default();
    let mut found = Vec::new();
    let mut next = (1, 1);
    let fill = |found: &mut Vec<Quoted>, (old, new): (u32, u32), until: u32| {
        for step in 0..until.saturating_sub(new) {
            let Some(text) = whole.get((new + step) as usize - 1) else { return };
            found.push(Quoted {
                kind: LineKind::Context,
                old: Some(old + step),
                new: Some(new + step),
                text: (*text).to_owned(),
            });
        }
    };
    for hunk in &file.hunks {
        fill(&mut found, next, hunk.first(Side::New));
        found.extend(hunk.lines.iter().map(|line| Quoted {
            kind: line.kind,
            old: line.old,
            new: line.new,
            text: line.text.clone(),
        }));
        next = (hunk.end_u64(Side::Old) as u32, hunk.end_u64(Side::New) as u32);
    }
    fill(&mut found, next, whole.len() as u32 + 1);
    found
}

fn place(lines: &[Quoted], at: LineRef) -> Option<usize> {
    lines.iter().position(|line| {
        let number = if at.side == Side::Old { line.old } else { line.new };
        number == Some(at.line)
    })
}

/// The two ends from top to bottom, whichever way the person dragged.
fn in_order(file: &FileDiff, a: LineRef, b: LineRef) -> (LineRef, LineRef) {
    let lines = lines(file, None);
    match (place(&lines, a), place(&lines, b)) {
        (Some(first), Some(last)) if first > last => (b, a),
        (None, None) if a.line > b.line => (b, a),
        _ => (a, b),
    }
}

/// Quotes the lines from `start` to `end`. `whole` is the file's new text, when it is known.
pub fn quote(file: &FileDiff, whole: Option<&str>, start: LineRef, end: LineRef) -> Option<Quote> {
    let lines = lines(file, whole);
    let (a, b) = (place(&lines, start)?, place(&lines, end)?);
    let (first, last) = (a.min(b), a.max(b));
    let chosen = &lines[first..=last];
    Some(Quote { range_label: range_label(chosen), patch: patch(chosen), rows: (first, last) })
}

fn marker(kind: LineKind) -> &'static str {
    match kind {
        LineKind::Added => "+",
        LineKind::Removed => "-",
        _ => "",
    }
}

fn range_label(lines: &[Quoted]) -> String {
    let number = |line: Option<&Quoted>| line.and_then(|line| line.new.or(line.old)).unwrap_or(0);
    let (first, last) = (number(lines.first()), number(lines.last()));
    if first > last {
        return format!("{} lines", lines.len());
    }
    let kind = lines[0].kind;
    let marker = if lines.iter().all(|line| line.kind == kind) { marker(kind) } else { "" };
    if first == last {
        format!("{marker}{first}")
    } else {
        format!("{marker}{first} to {marker}{last}")
    }
}

fn patch(lines: &[Quoted]) -> String {
    let mut out = String::new();
    let mut rest = lines;
    while !rest.is_empty() {
        let follows = |pair: &[Quoted]| {
            let steps = |a: Option<u32>, b: Option<u32>| a.zip(b).is_none_or(|(a, b)| b == a + 1);
            steps(pair[0].old, pair[1].old) && steps(pair[0].new, pair[1].new)
        };
        let run = rest.windows(2).position(|pair| !follows(pair)).map_or(rest.len(), |at| at + 1);
        let (lines, after) = rest.split_at(run);
        rest = after;
        let side = |number: fn(&Quoted) -> Option<u32>, other: fn(&Quoted) -> Option<u32>| {
            let count = lines.iter().filter_map(number).count();
            // A side with no lines names the line before it.
            let start = lines.iter().find_map(number);
            (start.or(other(&lines[0]).map(|line| line.saturating_sub(1))).unwrap_or(0), count)
        };
        let (old, new) =
            (side(|line| line.old, |line| line.new), side(|line| line.new, |line| line.old));
        out += &format!("@@ -{},{} +{},{} @@\n", old.0, old.1, new.0, new.1);
        for line in lines {
            if out.len() + line.text.len() > MAX_QUOTE {
                return out + "\u{2026} truncated \u{2026}\n";
            }
            let marker = marker(line.kind);
            out += if marker.is_empty() { " " } else { marker };
            out += &line.text;
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> FileDiff {
        rune_kit::diff::parse(
            "--- a/a.rs\n+++ b/a.rs\n@@ -10,3 +10,4 @@\n one\n-two\n+2\n+2b\n three\n@@ -40 +41 @@\n-x\n+y\n",
        )
        .remove(0)
    }

    fn at(side: Side, line: u32) -> LineRef {
        LineRef::new(side, line)
    }

    #[test]
    fn a_range_reads_the_same_whichever_way_it_was_dragged() {
        let down = quote(&file(), None, at(Side::New, 10), at(Side::New, 12)).unwrap();
        let up = quote(&file(), None, at(Side::New, 12), at(Side::New, 10)).unwrap();
        assert_eq!(down, up);
        assert_eq!(down.range_label, "10 to 12");
        assert_eq!(down.patch, "@@ -10,2 +10,3 @@\n one\n-two\n+2\n+2b\n");
        let added = quote(&file(), None, at(Side::New, 11), at(Side::New, 12)).unwrap();
        assert_eq!(added.range_label, "+11 to +12");
        assert_eq!(added.patch, "@@ -10,0 +11,2 @@\n+2\n+2b\n");
    }

    #[test]
    fn lines_apart_get_a_header_each() {
        let quote = quote(&file(), None, at(Side::New, 13), at(Side::Old, 40)).unwrap();
        assert_eq!(quote.patch, "@@ -12,1 +13,1 @@\n three\n@@ -40,1 +39,0 @@\n-x\n");
    }

    #[test]
    fn the_quote_cannot_close_its_own_fence_or_attributes() {
        let file = FileDiff::from_texts("a.md", "", "````\n");
        let quote = quote(&file, None, at(Side::New, 1), at(Side::New, 1)).unwrap();
        let body = quote.review_comment("branch", "A \"b\" <c>", "a.md", " why? ");
        assert!(body.contains("sectionTitle=\"A &quot;b&quot; &lt;c&gt;\""));
        assert!(body.contains("\nwhy?\n`````diff\n@@"));
        assert!(body.ends_with("\n`````\n</review_comment>"));
    }
}
