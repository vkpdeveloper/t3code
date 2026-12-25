//! Reads the server's patches: files with their object ids, whitespace hidden, comment positions,
//! and the lines a guide quotes.

use std::sync::{LazyLock, OnceLock};

use regex::Regex;
use rune_kit::diff::{
    DiffOptions, FileDiff, FileStatus, Hunk, Line, LineKind, LineRange, LineRef, Side,
};

use crate::model::{DiffPage, DiffSide, ExcerptSide, Position, PositionSide};
use crate::order;

/// One changed file as the host sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub diff: FileDiff,
    /// The id of its new contents, which says whether it changed since it was read.
    pub object: Option<String>,
}

impl File {
    pub fn path(&self) -> &str {
        self.diff.path()
    }

    /// The path before a rename, or the same one.
    pub fn old_path(&self) -> &str {
        self.diff.old_path.as_deref().unwrap_or(self.path())
    }

    /// The host sent its name and left its lines out.
    pub fn is_withheld(&self) -> bool {
        self.diff.hunks.is_empty() && !self.diff.binary && self.change_type() != "rename-pure"
    }

    /// The name `pullRequests.diffFileContents` has for this kind of change.
    pub fn change_type(&self) -> &'static str {
        match self.diff.status {
            FileStatus::Added => "new",
            FileStatus::Deleted => "deleted",
            FileStatus::Renamed | FileStatus::Copied if self.diff.hunks.is_empty() => "rename-pure",
            FileStatus::Renamed | FileStatus::Copied => "rename-changed",
            FileStatus::Modified => "change",
        }
    }
}

/// A page of the diff, read into files in review order.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// Where this page starts. None for the first.
    pub cursor: Option<String>,
    pub answer: DiffPage,
    pub files: Vec<File>,
    /// `files` with whitespace changes hidden, worked out off the UI thread when it can be.
    bare: OnceLock<Vec<FileDiff>>,
}

impl Page {
    pub fn read(cursor: Option<String>, answer: DiffPage) -> Self {
        let files = order::for_review(read(&answer.patch), File::path);
        Self { cursor, answer, files, bare: OnceLock::new() }
    }

    pub fn hide_whitespace(&self) -> &[FileDiff] {
        let work = || self.files.iter().map(|file| hide_whitespace(&file.diff)).collect();
        self.bare.get_or_init(work)
    }

    /// Text that is not a patch this can draw.
    pub fn raw(&self) -> Option<&str> {
        let patch = self.answer.patch.trim();
        (self.files.is_empty() && !patch.is_empty()).then_some(patch)
    }
}

pub fn read(patch: &str) -> Vec<File> {
    let files = rune_kit::diff::parse(patch);
    // Lines inside a hunk always start with a marker, so these can only be headers.
    let mut objects: Vec<Option<String>> = Vec::new();
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            objects.push(None);
        } else if let Some(ids) = line.strip_prefix("index ")
            && let Some(last) = objects.last_mut()
        {
            let new = ids.split_whitespace().next().and_then(|ids| ids.split_once(".."));
            *last = new.map(|(_, new)| new.to_owned());
        }
    }
    if objects.len() != files.len() {
        objects = vec![None; files.len()];
    }
    files.into_iter().zip(objects).map(|(diff, object)| File { diff, object }).collect()
}

/// Whether the server shortened a line of this patch, which it says at the line's end.
pub fn has_cut_lines(patch: &str) -> bool {
    static NOTE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m) …\[[\d,]+ more characters\]\r?$").expect("a valid pattern")
    });
    NOTE.is_match(patch)
}

/// The file without the changes `git diff -w` ignores.
pub fn hide_whitespace(file: &FileDiff) -> FileDiff {
    let mut file = file.clone();
    let mut changed = false;
    for hunk in &mut file.hunks {
        let has = |kind| hunk.lines.iter().any(|line| line.kind == kind);
        // Diffing a one-sided hunk again hides nothing, but can move its lines onto repeated ones.
        if has(LineKind::Added) && has(LineKind::Removed) {
            realign(hunk);
            changed = true;
        }
    }
    if !changed {
        return file;
    }
    // Written out and read back, so word changes and pairs match the new rows.
    rune_kit::diff::parse(&file.patch()).pop().unwrap_or(file)
}

fn realign(hunk: &mut Hunk) {
    let side = |side| -> Vec<Line> {
        hunk.lines.iter().filter(|line| line.number(side).is_some()).cloned().collect()
    };
    let (old, new) = (side(Side::Old), side(Side::New));
    // Unicode spaces and the byte order mark are real changes to git.
    let bare = |lines: &[Line]| {
        let strip = |line: &Line| line.text.replace([' ', '\t', '\r'], "") + "\n";
        lines.iter().map(strip).collect::<String>()
    };
    let whole = DiffOptions::new().context(u32::MAX / 4);
    let aligned = FileDiff::from_texts_with("hunk", &bare(&old), &bare(&new), whole);
    let both = |(old, new): (&Line, &Line)| {
        let mut line = new.clone();
        line.kind = LineKind::Context;
        line.old = old.old;
        line
    };
    let at = |lines: &[Line], number: Option<u32>| {
        number.and_then(|number| lines.get(number as usize - 1)).cloned()
    };
    hunk.lines = match aligned.hunks.first() {
        None => old.iter().zip(&new).map(both).collect(),
        Some(aligned) => aligned
            .lines
            .iter()
            .filter_map(|line| match line.kind {
                LineKind::Context => Some(both((&at(&old, line.old)?, &at(&new, line.new)?))),
                kind => {
                    let mut line = at(&old, line.old).or_else(|| at(&new, line.new))?;
                    line.kind = kind;
                    match kind {
                        LineKind::Removed => line.new = None,
                        _ => line.old = None,
                    }
                    Some(line)
                }
            })
            .collect(),
    };
}

pub fn side(side: DiffSide) -> Side {
    match side {
        DiffSide::Left => Side::Old,
        DiffSide::Right => Side::New,
    }
}

/// The hunk and row of a line, counted over the hunk.
fn find(file: &FileDiff, at: LineRef) -> Option<(usize, usize)> {
    file.hunks.iter().enumerate().find_map(|(index, hunk)| {
        let row = hunk.lines.iter().position(|line| line.number(at.side) == Some(at.line))?;
        Some((index, row))
    })
}

/// Where hosts attach a comment on this line. None for a line the patch does not have.
pub fn position(file: &FileDiff, at: LineRef) -> Option<Position> {
    let (hunk, row) = find(file, at)?;
    let line = &file.hunks[hunk].lines[row];
    Some(match (line.old, line.new) {
        (Some(old_line), Some(new_line)) => {
            let side = if at.side == Side::Old { PositionSide::Left } else { PositionSide::Right };
            Position::Context { old_line, new_line, side }
        }
        (Some(old_line), None) => Position::Deleted { old_line },
        (_, new_line) => Position::Added { new_line: new_line? },
    })
}

/// The end and, for more than one line of one hunk, the start of a comment on `range`.
pub fn anchor(
    source: &FileDiff,
    shown: &FileDiff,
    range: LineRange,
    ranges: bool,
) -> Option<(Position, Option<Position>)> {
    // Hosts number lines by the patch they sent, not by the one with whitespace hidden.
    let file = [source, shown].into_iter().find(|file| find(file, range.end).is_some())?;
    let (start, end) = match (find(file, range.start), find(file, range.end)?) {
        (Some(start), end) if start.0 == end.0 && start.1 > end.1 => (range.end, range.start),
        _ => (range.start, range.end),
    };
    let first = find(file, start).filter(|first| {
        ranges && find(file, end).is_some_and(|last| last.0 == first.0 && last.1 != first.1)
    });
    Some((position(file, end)?, first.and_then(|_| position(file, start))))
}

/// The line to draw something under that is numbered on `side`. While both sides share a column,
/// an unchanged line only answers to its new number.
pub fn place(file: &FileDiff, side: Side, line: u32, unified: bool) -> Option<LineRef> {
    let at = LineRef::new(side, line);
    let (hunk, row) = find(file, at)?;
    let found = &file.hunks[hunk].lines[row];
    match found.new {
        Some(new) if unified && found.kind == LineKind::Context => {
            Some(LineRef::new(Side::New, new))
        }
        _ => Some(at),
    }
}

/// The part of a file a guide points at, and how many diff lines the whole file has.
pub struct Slice {
    pub diff: FileDiff,
    pub shown: usize,
    pub total: usize,
}

/// Quotes lines `start..=end` of one side. A new line that replaced something brings what it
/// replaced along, and the other way round.
pub fn slice(file: &FileDiff, side: ExcerptSide, start: u32, end: u32) -> Option<Slice> {
    let of = if side == ExcerptSide::Old { Side::Old } else { Side::New };
    let rows: Vec<(usize, &Line)> = file
        .hunks
        .iter()
        .enumerate()
        .flat_map(|(index, hunk)| hunk.lines.iter().map(move |line| (index, line)))
        .collect();
    let quoted =
        |(_, line): &(usize, &Line)| line.number(of).is_some_and(|n| n >= start && n <= end);
    let mut first = rows.iter().position(quoted)?;
    let mut last = rows.iter().rposition(quoted)?;
    if side == ExcerptSide::New && rows[first].1.kind == LineKind::Added {
        let hunk = rows[first].0;
        while first > 0 && rows[first - 1].0 == hunk && rows[first - 1].1.kind == LineKind::Removed
        {
            first -= 1;
        }
    }
    if side == ExcerptSide::Old && rows[last].1.kind == LineKind::Removed {
        let hunk = rows[last].0;
        while rows
            .get(last + 1)
            .is_some_and(|(at, line)| *at == hunk && line.kind == LineKind::Added)
        {
            last += 1;
        }
    }
    let shown = &rows[first..=last];
    let mut diff = file.clone();
    diff.hunks = shown
        .chunk_by(|left, right| left.0 == right.0)
        .map(|rows| cut(&file.hunks[rows[0].0], rows.iter().map(|(_, line)| *line)))
        .collect();
    let (shown, total) = (shown.len(), rows.len());
    // Read back so that pairs count from the new hunk's first line.
    let diff = rune_kit::diff::parse(&diff.patch()).pop()?;
    Some(Slice { diff, shown, total })
}

/// `hunk` with only `lines`, which follow each other in it.
fn cut<'a>(hunk: &Hunk, lines: impl Iterator<Item = &'a Line>) -> Hunk {
    let mut part = hunk.clone();
    part.section = String::new();
    part.lines = lines.cloned().collect();
    let head = &part.lines[0];
    let same = |line: &Line| (line.old, line.new) == (head.old, head.new);
    let before = hunk.lines.iter().position(same).unwrap_or(0);
    let range = |side: Side| {
        let skipped = hunk.lines[..before].iter().filter(|l| l.number(side).is_some()).count();
        let count = part.lines.iter().filter(|l| l.number(side).is_some()).count() as u32;
        let at = hunk.first(side) + skipped as u32;
        // Git names the line before an empty side: a pure insertion after line 9 is `-9,0`.
        (if count == 0 { at.saturating_sub(1) } else { at }, count)
    };
    let (old, new) = (range(Side::Old), range(Side::New));
    (part.old_start, part.old_count) = old;
    (part.new_start, part.new_count) = new;
    part
}

/// The lines of a range as text, each marked as the diff marks it.
pub fn quote(file: &FileDiff, range: LineRange) -> Vec<String> {
    let (Some(a), Some(b)) = (find(file, range.start), find(file, range.end)) else {
        return Vec::new();
    };
    let (from, to) = (a.min(b), a.max(b));
    let mut quoted = Vec::new();
    for (index, hunk) in file.hunks.iter().enumerate() {
        for (row, line) in hunk.lines.iter().enumerate() {
            if (index, row) >= from && (index, row) <= to {
                let mark = match line.kind {
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                    LineKind::Context => ' ',
                };
                quoted.push(format!("{mark}{}", line.text));
            }
        }
    }
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "diff --git a/src/a.ts b/src/a.ts
index 1111111..2222222 100644
--- a/src/a.ts
+++ b/src/a.ts
@@ -8,5 +8,6 @@ fn
 keep
-if (a) {
-  b()
+if (a) {  
+    b()
+  c()
 }
 end
diff --git a/logo.png b/logo.png
index 3333333..4444444 100644
Binary files a/logo.png and b/logo.png differ
";

    fn first() -> FileDiff {
        read(PATCH).remove(0).diff
    }

    #[test]
    fn reads_object_ids_and_binary_files() {
        let files = read(PATCH);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].object.as_deref(), Some("2222222"));
        assert!(files[1].diff.binary && !files[1].is_withheld());
    }

    #[test]
    fn hiding_whitespace_leaves_the_real_change_and_its_numbers() {
        let hidden = hide_whitespace(&first());
        assert_eq!((hidden.additions(), hidden.deletions()), (1, 0));
        let added = hidden.hunks[0].lines.iter().find(|l| l.kind == LineKind::Added).unwrap();
        assert_eq!((added.new, added.text.as_str()), (Some(11), "  c()"));
    }

    #[test]
    fn a_comment_on_several_lines_names_both_ends_in_order() {
        let file = first();
        let range = |start, end| {
            let mut range = LineRange::line(0, end);
            range.start = start;
            range
        };
        let (new, old) = (|n| LineRef::new(Side::New, n), |n| LineRef::new(Side::Old, n));
        let up = anchor(&file, &file, range(new(11), old(9)), true).unwrap();
        assert_eq!(up, (Position::Added { new_line: 11 }, Some(Position::Deleted { old_line: 9 })));
        assert_eq!(anchor(&file, &file, range(old(9), new(11)), false).unwrap().1, None);
        assert_eq!(anchor(&file, &file, range(new(40), new(41)), true), None);
    }

    #[test]
    fn a_quote_brings_the_lines_it_replaced() {
        let part = slice(&first(), ExcerptSide::New, 9, 10).unwrap();
        assert_eq!((part.shown, part.total), (4, 8));
        let hunk = &part.diff.hunks[0];
        assert_eq!((hunk.old_start, hunk.old_count), (9, 2));
        assert_eq!((hunk.new_start, hunk.new_count), (9, 2));
        let part = slice(&first(), ExcerptSide::New, 11, 11).unwrap();
        assert_eq!(part.shown, 1);
        assert_eq!((part.diff.hunks[0].old_start, part.diff.hunks[0].old_count), (10, 0));
        assert!(slice(&first(), ExcerptSide::New, 60, 70).is_none());
    }
}
