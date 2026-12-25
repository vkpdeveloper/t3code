//! What each thread's panel holds: the changed files, their patches as they arrive, and what the
//! person did to them.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use rune::{Pixels, TextEdit};
use rune_kit::diff::{
    Annotation, DiffMode, DiffState, EXPAND_STEP, Expand, FileDiff, FileStatus, LineRange, LineRef,
    Side,
};
use t3_core::{App, ThreadRef};
use t3_prefs::{client, client::DiffLayout, ui_state};

use crate::look::DiffId;
use crate::menus::Lists;
use crate::outline::{Outline, outline};
use crate::paths;
use crate::scope::{Query, Repository, Scope};

pub const HIDE_TESTS: &str = "diff.hideTestFiles";
/// What the diff's inserted rows are: a comment being written, or the end of a file cut short.
pub const DRAFT: &str = "draft";
const CUT: &str = "cut";

#[derive(Default)]
pub struct Diffs {
    panels: HashMap<ThreadRef, Panel>,
    /// Until the app closes, these win over the settings of the same name.
    pub wrap: Option<bool>,
    pub show_whitespace: Option<bool>,
}

impl Diffs {
    pub fn panel(&self, thread: &ThreadRef) -> Option<&Panel> {
        self.panels.get(thread)
    }

    pub fn panel_mut(&mut self, thread: &ThreadRef) -> &mut Panel {
        self.panels.entry(thread.clone()).or_default()
    }

    /// The threads whose panel someone is looking at.
    pub fn on_screen(&self) -> impl Iterator<Item = &ThreadRef> {
        self.panels.iter().filter(|(_, panel)| panel.on_screen).map(|(thread, _)| thread)
    }

    pub fn ignore_whitespace(&self, app: &App) -> bool {
        self.show_whitespace.map_or(client::settings(app).diff_ignore_whitespace, |show| !show)
    }

    pub fn wraps(&self, app: &App) -> bool {
        self.wrap.unwrap_or(client::settings(app).word_wrap)
    }
}

/// The settings that decide which rows a panel has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
    pub split: bool,
    pub wrap: bool,
    pub hide_tests: bool,
    pub fold: bool,
}

pub fn layout(app: &App) -> Layout {
    let settings = client::settings(app);
    Layout {
        split: settings.diff_layout == DiffLayout::Split,
        wrap: app.get::<Diffs>().wraps(app),
        hide_tests: ui_state::get(app, HIDE_TESTS).unwrap_or(false),
        fold: settings.diff_files_collapsed,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    Ready,
    /// The server named the file but has not been asked for its lines.
    Waiting,
    Loading,
    Failed(String),
}

pub enum Picture {
    Loading,
    Ready { pixels: Pixels, size: (f32, f32) },
    Failed,
}

pub struct Entry {
    pub path: String,
    pub previous: Option<String>,
    pub status: FileStatus,
    /// The server's own name for what happened to the file, sent back when asking for its patch.
    pub change: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub patch: Patch,
    /// The server left out part of a very large patch.
    pub cut: bool,
    /// Identifies the content, so a refresh keeps what is unchanged and a viewed mark lapses.
    pub digest: u64,
    pub picture: Option<Picture>,
    /// Asking for it together with others failed.
    pub alone: bool,
    /// The path starts at the thread's folder rather than at the repository's root.
    pub from_folder: bool,
    /// The whole new text, once unchanged lines were opened.
    text: Option<Arc<str>>,
    /// `None` while the diff view holds it.
    file: Option<FileDiff>,
}

impl Entry {
    /// A file whose lines are here.
    pub fn whole(file: FileDiff) -> Entry {
        let digest = digest(&file);
        let status = file.status;
        Entry {
            path: file.path().to_owned(),
            previous: file.old_path.clone().filter(|old| Some(old) != file.new_path.as_ref()),
            status,
            change: None,
            added: file.additions(),
            removed: file.deletions(),
            patch: Patch::Ready,
            cut: false,
            digest,
            picture: None,
            alone: false,
            from_folder: false,
            text: None,
            file: Some(file),
        }
    }

    /// A file known only by its counts.
    pub fn listed(
        path: String,
        previous: Option<String>,
        change: Option<String>,
        counts: (usize, usize),
        fingerprint: Option<&str>,
    ) -> Entry {
        let status = match change.as_deref() {
            Some("new") => FileStatus::Added,
            Some("deleted") => FileStatus::Deleted,
            Some("rename-pure" | "rename-changed") => FileStatus::Renamed,
            _ if previous.is_some() => FileStatus::Renamed,
            _ => FileStatus::Modified,
        };
        let mut hash = DefaultHasher::new();
        (&path, counts, fingerprint).hash(&mut hash);
        Entry {
            path,
            previous,
            status,
            change,
            added: counts.0,
            removed: counts.1,
            patch: Patch::Waiting,
            cut: false,
            digest: hash.finish(),
            picture: None,
            alone: false,
            from_folder: false,
            text: None,
            file: None,
        }
    }

    pub fn take_patch(&mut self, file: FileDiff, cut: bool) {
        (self.patch, self.cut, self.file, self.text) = (Patch::Ready, cut, Some(file), None);
    }

    /// Moves over the lines a refresh found unchanged.
    fn keep_from(&mut self, old: &mut Entry) {
        if old.patch == Patch::Ready && self.patch == Patch::Waiting && old.digest == self.digest {
            self.patch = Patch::Ready;
            self.cut = old.cut;
            self.file = old.file.take();
            self.text = old.text.take();
            self.picture = old.picture.take();
        }
    }

    fn placeholder(&self) -> FileDiff {
        let old = self.previous.clone().unwrap_or_else(|| self.path.clone());
        let old = (self.status != FileStatus::Added).then_some(old);
        let new = (self.status != FileStatus::Deleted).then(|| self.path.clone());
        let mut file = FileDiff::between(old, new, "", "");
        file.status = self.status;
        file.into_patch_only()
    }
}

pub fn digest(file: &FileDiff) -> u64 {
    let mut hash = DefaultHasher::new();
    (file.path(), &file.old_mode, &file.new_mode, file.binary).hash(&mut hash);
    for hunk in &file.hunks {
        (hunk.old_start, hunk.new_start).hash(&mut hash);
        for line in &hunk.lines {
            (line.kind, &line.text).hash(&mut hash);
        }
    }
    hash.finish()
}

/// The two ends of a Git comparison, as the server resolved them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ends {
    pub kind: String,
    pub base: Option<String>,
    pub head: Option<String>,
    pub merge_base: Option<String>,
    /// What a comment on a commit names it by.
    pub subject: Option<String>,
}

pub struct Draft {
    pub path: String,
    pub start: LineRef,
    pub end: LineRef,
    pub edit: TextEdit,
}

#[derive(Default)]
struct Folds {
    all: Option<bool>,
    each: HashMap<String, bool>,
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Default)]
pub struct Panel {
    pub id: DiffId,
    pub on_screen: bool,
    /// `None` until the person picks one.
    pub scope: Option<Scope>,
    pub base: Option<String>,
    /// The tracked repository whose Git changes show, by path.
    pub repository: Option<String>,
    pub repositories: Vec<Repository>,

    pub phase: Phase,
    /// What the files below answer, and the attempt whose answer is still wanted.
    pub asked: Option<Query>,
    pub epoch: Option<(usize, Option<i64>)>,
    pub ticket: u64,
    pub busy: bool,
    pub ends: Ends,
    /// The server stopped at its size limit, so files are missing.
    pub cut: bool,

    pub entries: Vec<Entry>,
    /// The entry behind each file of `diff`.
    pub shown: Vec<usize>,
    pub diff: DiffState,
    layout: Option<Layout>,
    folds: HashMap<Scope, Folds>,
    pub folds_of: Scope,
    pub viewed: HashSet<u64>,
    pub reveal: Option<String>,
    pub draft: Option<Draft>,
    /// The file the open context menu is about.
    pub menu: Option<usize>,
    pub reading: usize,
    pub lists: Lists,
    /// Folders closed in the file tree.
    closed: HashSet<String>,
    pub outline: Outline,
}

/// How much of an unchanged range was open.
enum Opened {
    All,
    Steps { down: u32, up: u32 },
}

impl Panel {
    pub fn entry(&self, file: usize) -> Option<&Entry> {
        self.entries.get(*self.shown.get(file)?)
    }

    pub fn file_of(&self, path: &str) -> Option<usize> {
        self.shown.iter().position(|&entry| self.entries[entry].path == path)
    }

    pub fn is_viewed(&self, entry: &Entry) -> bool {
        self.viewed.contains(&entry.digest)
    }

    fn folded(&self, entry: &Entry, default: bool) -> bool {
        self.folds
            .get(&self.folds_of)
            .and_then(|folds| folds.each.get(&entry.path).copied().or(folds.all))
            .unwrap_or(default || self.is_viewed(entry))
    }

    fn folds_mut(&mut self) -> &mut Folds {
        self.folds.entry(self.folds_of.clone()).or_default()
    }

    pub fn set_folded(&mut self, file: usize, folded: bool) {
        let Some(path) = self.entry(file).map(|entry| entry.path.clone()) else { return };
        self.folds_mut().each.insert(path, folded);
        self.diff.set_collapsed(file, folded);
    }

    pub fn all_folded(&self) -> bool {
        (0..self.shown.len()).all(|file| self.diff.collapsed(file))
    }

    pub fn fold_all(&mut self, folded: bool) {
        *self.folds_mut() = Folds { all: Some(folded), each: HashMap::new() };
        // From the end: each change moves only the rows after it, which are then few.
        for file in (0..self.shown.len()).rev() {
            self.diff.set_collapsed(file, folded);
        }
    }

    /// Closes a folder of the file tree, or opens it again.
    pub fn fold_folder(&mut self, path: &str) {
        if !self.closed.remove(path) {
            self.closed.insert(path.to_owned());
        }
        self.lay_out_tree();
    }

    fn lay_out_tree(&mut self) {
        let files = self.shown.iter().map(|&entry| &*self.entries[entry].path);
        self.outline = outline(files, &self.closed);
    }

    pub fn hidden_tests(&self) -> usize {
        self.entries.len() - self.shown.len()
    }

    pub fn attach(&mut self, file: usize, text: Arc<str>) {
        self.diff.attach_file_text(file, text.clone());
        if let Some(&entry) = self.shown.get(file) {
            self.entries[entry].text = Some(text);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.shown.clear();
        self.diff.set_files(Vec::new());
        self.lay_out_tree();
        self.draft = None;
        self.cut = false;
        self.ends = Ends::default();
    }

    /// Installs a fresh list. Files whose content did not change keep their lines.
    pub fn replace(&mut self, layout: Layout, mut entries: Vec<Entry>) {
        entries.sort_by(|a, b| paths::natural_cmp(&a.path, &b.path));
        self.rebuild(layout, |old| {
            let mut by_path: HashMap<String, Entry> =
                old.drain(..).map(|entry| (entry.path.clone(), entry)).collect();
            for entry in &mut entries {
                if let Some(old) = by_path.get_mut(&entry.path) {
                    entry.keep_from(old);
                }
            }
            *old = entries;
        });
    }

    /// Applies the layout settings when they are not the ones in use.
    pub fn relayout(&mut self, layout: Layout) {
        // With none yet, the first list of files brings it.
        let Some(old) = self.layout.filter(|old| *old != layout) else { return };
        if old.split != layout.split {
            self.diff.set_mode(mode(layout));
        }
        if old.wrap != layout.wrap {
            self.diff.set_wrap(layout.wrap);
        }
        if old.hide_tests != layout.hide_tests || old.fold != layout.fold {
            self.rebuild(layout, |_| {});
        }
        self.layout = Some(layout);
    }

    /// Changes the files and hands them to the diff view again, keeping what was open, selected
    /// and typed. The view numbers files by position, so everything goes over by path.
    pub fn rebuild(&mut self, layout: Layout, change: impl FnOnce(&mut Vec<Entry>)) {
        let opened: Vec<(String, Vec<(usize, Opened)>)> = (0..self.shown.len())
            .filter(|&file| self.diff.attached_text(file).is_some())
            .map(|file| (self.entries[self.shown[file]].path.clone(), self.opened(file)))
            .collect();
        let selected = self
            .diff
            .selection()
            .and_then(|range| Some((self.entry(range.file)?.path.clone(), range)));
        for (&entry, file) in self.shown.iter().zip(self.diff.take_files()) {
            let entry = &mut self.entries[entry];
            entry.file = (entry.patch == Patch::Ready).then_some(file);
        }

        change(&mut self.entries);

        let reveal = self.reveal.as_deref();
        self.shown = (0..self.entries.len())
            .filter(|&entry| {
                let path = &self.entries[entry].path;
                !layout.hide_tests || reveal == Some(path) || !paths::is_test(path)
            })
            .collect();
        let files = self.shown.iter().map(|&entry| {
            let entry = &mut self.entries[entry];
            entry.file.take().unwrap_or_else(|| entry.placeholder())
        });
        let files = files.collect();
        if self.layout != Some(layout) {
            self.diff.set_mode(mode(layout));
            self.diff.set_wrap(layout.wrap);
            self.layout = Some(layout);
        }
        self.diff.set_files(files);
        self.lay_out_tree();

        for file in (0..self.shown.len()).rev() {
            let entry = &self.entries[self.shown[file]];
            let folded = self.folded(entry, layout.fold);
            if let Some(text) = &entry.text {
                self.diff.attach_file_text(file, text.clone());
            }
            self.diff.set_collapsed(file, folded);
        }
        for (path, gaps) in opened {
            let Some(file) = self.file_of(&path) else { continue };
            for (gap, opened) in gaps {
                self.reopen(file, gap, opened);
            }
        }
        if let Some((path, range)) = selected
            && let Some(file) = self.file_of(&path)
        {
            self.diff.set_selection(Some(LineRange { file, ..range }));
        }
        self.place_notes();
    }

    fn opened(&self, file: usize) -> Vec<(usize, Opened)> {
        let hunks = &self.diff.files()[file].hunks;
        let mut start = 1;
        let mut found = Vec::new();
        for gap in 0..=hunks.len() {
            let from = start;
            let end = hunks.get(gap).map(|hunk| {
                start = hunk.end_u64(Side::New) as u32;
                hunk.first(Side::New)
            });
            let hidden = self.diff.hidden(file, gap);
            if hidden == Some(0) {
                found.push((gap, Opened::All));
                continue;
            }
            let (Some(end), Some(hidden)) = (end, hidden) else { continue };
            let open = end.saturating_sub(from).saturating_sub(hidden);
            let visible = |line: &u32| self.diff.row_of_line(file, Side::New, *line).is_some();
            let down = (from..from + open).take_while(visible).count() as u32;
            if open > 0 {
                found.push((gap, Opened::Steps { down, up: open - down }));
            }
        }
        found
    }

    fn reopen(&mut self, file: usize, gap: usize, opened: Opened) {
        match opened {
            Opened::All => self.diff.expand(file, gap, Expand::All),
            Opened::Steps { down, up } => {
                for _ in 0..down.div_ceil(EXPAND_STEP) {
                    self.diff.expand(file, gap, Expand::Down);
                }
                for _ in 0..up.div_ceil(EXPAND_STEP) {
                    self.diff.expand(file, gap, Expand::Up);
                }
            }
        }
    }

    /// Puts the comment being written under its last line, and a word where a file was cut short.
    pub fn place_notes(&mut self) {
        let ends = (0..self.shown.len()).filter(|&file| self.entries[self.shown[file]].cut);
        let mut marks: Vec<Annotation> = ends
            .filter_map(|file| {
                let last = self.diff.files()[file].hunks.last()?.lines.last()?;
                let side = if last.new.is_some() { Side::New } else { Side::Old };
                Some(Annotation::new(file, LineRef::new(side, last.number(side)?), CUT))
            })
            .collect();
        marks.extend(
            self.draft.as_ref().and_then(|draft| {
                Some(Annotation::new(self.file_of(&draft.path)?, draft.end, DRAFT))
            }),
        );
        self.diff.set_annotations(marks);
    }

    /// The text field asks for this while it is on screen, which it only is with a draft.
    pub fn draft_mut(&mut self) -> &mut Draft {
        self.draft.get_or_insert_with(|| Draft {
            path: String::new(),
            start: LineRef::new(Side::New, 1),
            end: LineRef::new(Side::New, 1),
            edit: TextEdit::default(),
        })
    }

    pub fn totals(&self) -> (usize, usize) {
        let shown = self.shown.iter().map(|&entry| &self.entries[entry]);
        shown.fold((0, 0), |(added, removed), entry| (added + entry.added, removed + entry.removed))
    }
}

fn mode(layout: Layout) -> DiffMode {
    if layout.split { DiffMode::Split } else { DiffMode::Unified }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: Layout = Layout { split: false, wrap: false, hide_tests: false, fold: false };

    fn text(changed: usize) -> String {
        let line = |n| if n == changed { format!("changed {n}\n") } else { format!("line {n}\n") };
        (1..=200).map(line).collect()
    }

    fn patch(path: &str) -> FileDiff {
        FileDiff::from_texts(path, &text(0), &text(100)).into_patch_only()
    }

    /// Patches arrive while the person reads, so what they opened must not close.
    #[test]
    fn an_arriving_patch_keeps_opened_lines_and_folds() {
        let mut panel = Panel::default();
        let listed = |path: &str| Entry::listed(path.into(), None, None, (1, 1), None);
        panel.replace(LAYOUT, vec![Entry::whole(patch("b.rs")), listed("a.rs"), listed("c.rs")]);
        assert_eq!(panel.file_of("b.rs"), Some(1));
        panel.attach(1, text(100).into());
        panel.diff.expand(1, 0, Expand::Up);
        panel.diff.expand(1, 1, Expand::All);
        panel.set_folded(2, true);
        let (above, below) = (panel.diff.hidden(1, 0), panel.diff.hidden(1, 1));
        assert_eq!(below, Some(0));

        panel.rebuild(LAYOUT, |entries| entries[0].take_patch(patch("a.rs"), false));

        assert_eq!(panel.diff.files()[0].hunks.len(), 1);
        assert_eq!((panel.diff.hidden(1, 0), panel.diff.hidden(1, 1)), (above, below));
        assert!(panel.diff.collapsed(2) && !panel.diff.collapsed(1));
    }

    #[test]
    fn a_refresh_reloads_only_what_changed() {
        let listed =
            |path: &str, print| Entry::listed(path.into(), None, None, (1, 1), Some(print));
        let mut panel = Panel::default();
        panel.replace(LAYOUT, vec![listed("a.rs", "1"), listed("b.rs", "1")]);
        panel.rebuild(LAYOUT, |entries| {
            entries.iter_mut().for_each(|entry| entry.take_patch(patch("a.rs"), false));
        });
        panel.replace(LAYOUT, vec![listed("a.rs", "1"), listed("b.rs", "2")]);
        assert_eq!(panel.entries[0].patch, Patch::Ready);
        assert_eq!(panel.entries[1].patch, Patch::Waiting);
    }
}
