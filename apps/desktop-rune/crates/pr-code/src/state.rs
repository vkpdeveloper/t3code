//! Everything kept per pull request, and how the loaded pages become the diff on screen.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use rune::TextEdit;
use rune_kit::diff::{Annotation, DiffMode, DiffState, FileDiff, LineRange, LineRef};
use t3_core::{App, EnvironmentId, Subscription};
use t3_diff::{DiffId, Outline};
use t3_prefs::{client, ui_state};

use crate::act::Place;
use crate::drafts::Drafts;
use crate::folds::Folds;
use crate::guide::GuideState;
use crate::model::{Activity, Comment, Commit, Detail, Position, Thread, Verdict, ViewedState};
use crate::order;
use crate::patch::{self, File, Page};
use crate::reference::Reference;
use crate::viewed::Viewed;

/// A pull request on one server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub environment: EnvironmentId,
    pub url: Arc<str>,
}

impl Key {
    pub fn new(environment: &EnvironmentId, url: &str) -> Self {
        Self { environment: environment.clone(), url: url.into() }
    }
}

#[derive(Default)]
pub struct PrCode {
    pub reviews: HashMap<Key, Review>,
    /// Stands in when a view outlives its review by a frame.
    pub blank: DiffState,
}

pub fn find<'a>(app: &'a App, key: &Key) -> Option<&'a Review> {
    app.get::<PrCode>().reviews.get(key)
}

pub fn find_mut<'a>(app: &'a mut App, key: &Key) -> Option<&'a mut Review> {
    app.get_mut::<PrCode>().reviews.get_mut(key)
}

#[derive(Default)]
pub struct Review {
    /// How many of the code tab, guide tab and review button are on screen.
    pub mounts: usize,
    pub code_open: bool,
    pub guide_open: bool,
    pub feed: Option<Subscription>,
    /// The last refresh the server announced.
    pub revision: Option<(Option<String>, u64)>,
    pub reference: Option<Reference>,
    pub detail: Option<Detail>,
    pub detail_error: Option<String>,
    pub activity: Activity,
    pub activity_loaded: bool,
    pub commit: Option<String>,
    pub commits_shown: usize,
    pub pages: HashMap<Option<String>, Pages>,
    pub code: Code,
    pub viewed: Viewed,
    pub notes: Notes,
    pub drafts: Drafts,
    /// A comment or review is on its way.
    pub sending: bool,
    pub reviewing: bool,
    pub guide: GuideState,
}

/// The diff of one scope as far as it has loaded.
#[derive(Default)]
pub struct Pages {
    pub list: Vec<Page>,
    pub loading: bool,
    pub error: Option<String>,
    /// Goes up with each request, so only the latest answer counts.
    pub asked: u64,
}

impl Pages {
    pub fn next_cursor(&self) -> Option<&str> {
        self.list.last()?.answer.next_cursor.as_deref()
    }

    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.list.iter().flat_map(|page| &page.files)
    }

    /// Whether the host can be asked for a file it left out.
    pub fn withheld_readable(&self) -> bool {
        self.list.first().is_some_and(|page| page.answer.withheld_files_readable == Some(true))
    }
}

/// A file asked for on its own because the diff left it out.
#[derive(Clone, Debug)]
pub enum Extra {
    Loading,
    Failed,
    /// `cut` when the server shortened some of its lines.
    Loaded {
        file: Box<File>,
        cut: bool,
    },
}

/// What the code tab draws.
#[derive(Default)]
pub struct Code {
    pub id: DiffId,
    pub state: DiffState,
    /// The host's own version of each file of `state`, in the same order.
    pub files: Vec<File>,
    pub hidden_tests: usize,
    pub extras: HashMap<String, Extra>,
    /// Whole new files fetched to show more around a change, by path, with their object id.
    pub texts: HashMap<String, (Option<String>, Arc<str>)>,
    folds: HashMap<Option<String>, FoldSets>,
    /// Overrides for this session.
    pub whitespace: Option<bool>,
    pub wrap: Option<bool>,
    /// A file to scroll to once it has loaded.
    pub wanted: Option<String>,
    /// The last checkbox pressed, where a shift-click starts from.
    pub last_viewed: Option<String>,
    /// Conversations with no line to sit on.
    pub loose: Vec<usize>,
    /// The rows close enough to the screen to draw their conversations in full.
    pub near: Range<usize>,
    /// Resolved conversations put away at the end of their line.
    pub resolved: HashMap<(usize, LineRef), Vec<usize>>,
    closed: HashSet<String>,
    /// The files as the tree beside the diff lists them.
    pub outline: Outline,
}

impl Code {
    fn lay_out_tree(&mut self) {
        self.outline = t3_diff::outline(self.files.iter().map(File::path), &self.closed);
    }

    /// Opens or closes one folder of the tree.
    pub fn fold_folder(&mut self, path: &str) {
        if !self.closed.remove(path) {
            self.closed.insert(path.to_owned());
        }
        self.lay_out_tree();
    }

    pub fn fold_folders(&mut self, folded: bool) {
        let all = || t3_diff::folders(self.files.iter().map(File::path));
        self.closed = if folded { all() } else { HashSet::new() };
        self.lay_out_tree();
    }
}

#[derive(Clone, Default)]
struct FoldSets {
    source: Folds,
    tests: Folds,
}

/// A line comment being written.
pub struct LineDraft {
    pub place: Place,
    pub path: String,
    pub old_path: Option<String>,
    pub range: LineRange,
    /// The line it is drawn under.
    pub at: LineRef,
    pub position: Position,
    pub start: Option<Position>,
    pub text: TextEdit,
}

/// What is open and half written in the conversations.
#[derive(Default)]
pub struct Notes {
    pub draft: Option<LineDraft>,
    /// Resolved conversations opened from the end of their line.
    pub opened: HashSet<String>,
    /// Conversations seen open, which stay put once resolved.
    pub kept: HashSet<String>,
    /// Conversations folded or opened by hand, against how they start.
    pub turned: HashSet<String>,
    pub replies: HashMap<String, TextEdit>,
    pub replying: HashSet<String>,
    pub editing: Option<(String, TextEdit)>,
    /// Comments past the first page, by conversation.
    pub more: HashMap<String, MoreComments>,
    /// The conversation or comment with a command under way.
    pub busy: Option<String>,
    pub loose_open: bool,
    /// The comment whose reactions are being picked.
    pub picking: Option<String>,
}

#[derive(Clone, Default)]
pub struct MoreComments {
    pub comments: Vec<Comment>,
    pub next: Option<String>,
    pub loading: bool,
}

/// The settings that shape the diff.
#[derive(Clone, Copy, PartialEq)]
pub struct Shape {
    pub hide_tests: bool,
    pub hide_whitespace: bool,
    pub wrap: bool,
    pub split: bool,
    pub folded: bool,
}

const HIDE_TESTS: &str = "pr-code.hide-tests";

pub fn shape(app: &App, key: &Key) -> Shape {
    let settings = client::settings(app);
    let code = find(app, key).map(|review| &review.code);
    Shape {
        hide_tests: ui_state::get(app, HIDE_TESTS).unwrap_or(false),
        hide_whitespace: code
            .and_then(|code| code.whitespace)
            .unwrap_or(settings.diff_ignore_whitespace),
        wrap: code.and_then(|code| code.wrap).unwrap_or(settings.word_wrap),
        split: settings.diff_layout == client::DiffLayout::Split,
        folded: settings.diff_files_collapsed,
    }
}

pub fn hide_tests(app: &mut App, key: &Key, hide: bool) {
    ui_state::set(app, HIDE_TESTS, &hide);
    arrange(app, key);
}

/// Rebuilds the diff on screen from what has loaded.
pub fn arrange(app: &mut App, key: &Key) {
    let shape = shape(app, key);
    if let Some(review) = find_mut(app, key) {
        review.arrange(shape);
    }
}

impl Review {
    fn arrange(&mut self, shape: Shape) {
        let mut files = Vec::new();
        let mut shown = Vec::new();
        self.code.hidden_tests = 0;
        for page in self.pages.get(&self.commit).into_iter().flat_map(|pages| &pages.list) {
            let bare = shape.hide_whitespace.then(|| page.hide_whitespace());
            for (index, file) in page.files.iter().enumerate() {
                if shape.hide_tests && order::is_test(file.path()) {
                    self.code.hidden_tests += 1;
                } else if let Some(Extra::Loaded { file, cut }) = self.code.extras.get(file.path())
                {
                    // Cut lines can match up to the cut and differ after it.
                    let hidden =
                        (shape.hide_whitespace && !cut).then(|| patch::hide_whitespace(&file.diff));
                    shown.push(hidden.unwrap_or_else(|| file.diff.clone()));
                    files.push(File::clone(file));
                } else {
                    shown.push(bare.map_or_else(|| file.diff.clone(), |bare| bare[index].clone()));
                    files.push(file.clone());
                }
            }
        }
        // Setting files again drops what was unfolded in them, so only do it for a real change.
        if self.code.state.files() != shown {
            self.code.state.set_files(shown);
            for (index, file) in files.iter().enumerate() {
                if let Some((object, text)) = self.code.texts.get(file.path())
                    && *object == file.object
                {
                    self.code.state.attach_file_text(index, text.clone());
                }
            }
        }
        self.code.files = files;
        self.code.lay_out_tree();
        let mode = if shape.split { DiffMode::Split } else { DiffMode::Unified };
        self.code.state.set_mode(mode);
        self.code.state.set_wrap(shape.wrap);
        let folds = self.code.folds.entry(self.commit.clone()).or_insert_with(|| {
            let start = if shape.folded { Folds::all(true) } else { Folds::default() };
            FoldSets { source: start.clone(), tests: start }
        });
        for (index, file) in self.code.files.iter().enumerate() {
            let set = if order::is_test(file.path()) { &folds.tests } else { &folds.source };
            let folded = set.is_folded(file.path(), self.viewed.is_viewed(file.path()));
            self.code.state.set_collapsed(index, folded);
        }
        self.annotate();
    }

    /// Puts conversations, unsent comments and the open composer under their lines.
    pub fn annotate(&mut self) {
        let unified = self.code.state.mode() != DiffMode::Split;
        let files = self.code.state.files();
        let index = |path: &str| files.iter().position(|file| file.path() == path);
        let mut notes = Vec::new();
        let mut loose = Vec::new();
        let mut resolved: HashMap<(usize, LineRef), Vec<usize>> = HashMap::new();
        // Hosts number comments by the whole change, not by one commit of it.
        if self.commit.is_none() {
            for (at, thread) in self.activity.review_threads.iter().enumerate() {
                if !thread.is_resolved {
                    self.notes.kept.insert(thread.id.clone());
                }
                let place = index(&thread.path).zip(thread.line).and_then(|(file, line)| {
                    let line = patch::place(&files[file], patch::side(thread.side), line, unified)?;
                    Some((file, line))
                });
                let Some((file, line)) = place else {
                    loose.push(at);
                    continue;
                };
                if thread.is_resolved {
                    resolved.entry((file, line)).or_default().push(at);
                }
                let shown = !thread.is_resolved
                    || self.notes.kept.contains(&thread.id)
                    || self.notes.opened.contains(&thread.id);
                if shown {
                    notes.push(Annotation::new(file, line, format!("t:{}", thread.id)));
                }
            }
            for comment in &self.drafts.pending {
                let (side, line) = comment.position.anchor();
                let place = index(&comment.path).and_then(|file| {
                    Some((file, patch::place(&files[file], patch::side(side), line, unified)?))
                });
                if let Some((file, line)) = place {
                    notes.push(Annotation::new(file, line, format!("p:{}", comment.id)));
                }
            }
        }
        if let Some(draft) = self.notes.draft.as_ref().filter(|draft| draft.place == Place::Code) {
            let place =
                index(&draft.path).filter(|file| files[*file].line_text(draft.at).is_some());
            match place {
                Some(file) => notes.push(Annotation::new(file, draft.at, "draft".to_owned())),
                None => self.notes.draft = None,
            }
        }
        self.code.loose = loose;
        self.code.resolved = resolved;
        self.code.state.set_annotations(notes);
        self.guide.annotate(&self.notes.draft, &self.drafts.pending);
    }

    fn fold_set(&mut self, path: &str) -> &mut Folds {
        let sets = self.code.folds.entry(self.commit.clone()).or_default();
        if order::is_test(path) { &mut sets.tests } else { &mut sets.source }
    }

    pub fn fold(&mut self, path: &str, folded: bool) {
        self.fold_set(path).set(path, folded);
        if let Some(index) = self.code.state.file_index(path) {
            self.code.state.set_collapsed(index, folded);
        }
    }

    /// Folds or opens every file. Hidden tests keep how they were.
    pub fn fold_all(&mut self, folded: bool, tests_hidden: bool) {
        let sets = self.code.folds.entry(self.commit.clone()).or_default();
        sets.source.set_all(folded);
        if !tests_hidden {
            sets.tests.set_all(folded);
        }
        // From the end, as each one moves the rows after it.
        for index in (0..self.code.files.len()).rev() {
            self.code.state.set_collapsed(index, folded);
        }
    }

    pub fn all_folded(&self) -> bool {
        let count = self.code.files.len();
        count > 0 && (0..count).all(|index| self.code.state.collapsed(index))
    }

    pub fn follow_viewed(&mut self, path: &str, viewed: bool) {
        self.fold_set(path).follow_viewed(path, viewed);
        let folded = self.fold_set(path).is_folded(path, viewed);
        if let Some(index) = self.code.state.file_index(path) {
            self.code.state.set_collapsed(index, folded);
        }
    }

    pub fn shown_pages(&self) -> Option<&Pages> {
        self.pages.get(&self.commit)
    }

    pub fn selected_commit(&self) -> Option<&Commit> {
        let oid = self.commit.as_ref()?;
        self.activity.commits.iter().find(|commit| commit.oid == *oid)
    }

    /// Newest first.
    pub fn commits(&self) -> Vec<&Commit> {
        let mut commits: Vec<&Commit> = self.activity.commits.iter().collect();
        commits.reverse();
        // GitHub already lists them in the order they were pushed.
        if self.detail.as_ref().is_some_and(|detail| detail.provider != "github") {
            commits.sort_by(|left, right| right.committed_date.cmp(&left.committed_date));
        }
        commits
    }

    /// The comments of a conversation as far as they have loaded, and whether there are more.
    pub fn comments<'a>(&'a self, thread: &'a Thread) -> (Vec<&'a Comment>, bool) {
        let mut comments: Vec<&Comment> = thread.comments.iter().collect();
        let Some(more) = self.notes.more.get(&thread.id).filter(|it| !it.comments.is_empty())
        else {
            return (comments, thread.next_comments_cursor.is_some());
        };
        for comment in &more.comments {
            if comments.iter().all(|known| known.id != comment.id) {
                comments.push(comment);
            }
        }
        (comments, more.next.is_some())
    }

    /// Opens or puts away the resolved conversations of one line.
    pub fn show_resolved(&mut self, threads: &[String], show: bool) {
        for id in threads {
            if show {
                self.notes.opened.insert(id.clone());
            } else {
                self.notes.opened.remove(id);
                self.notes.kept.remove(id);
            }
        }
        self.annotate();
    }

    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.activity.review_threads.iter().find(|thread| thread.id == id)
    }

    pub fn can_comment(&self) -> bool {
        self.detail.as_ref().is_some_and(|d| d.capabilities.comment && d.viewer_permissions.comment)
    }

    pub fn can_comment_on_lines(&self) -> bool {
        self.detail.as_ref().is_some_and(|detail| {
            detail.capabilities.review.inline_comment && detail.viewer_permissions.comment
        })
    }

    pub fn can_reply(&self) -> bool {
        self.detail.as_ref().is_some_and(|detail| {
            detail.capabilities.review.reply && detail.viewer_permissions.comment
        })
    }

    pub fn can_resolve(&self, thread: &Thread) -> bool {
        thread.can_resolve != Some(false)
            && self.detail.as_ref().is_some_and(|detail| {
                detail.capabilities.review.resolve && detail.viewer_permissions.resolve
            })
    }

    pub fn can_edit(&self, comment: &Comment) -> bool {
        self.detail.as_ref().is_some_and(|detail| {
            let own = detail.viewer.as_deref() == comment.author.as_ref().map(|a| a.login.as_str());
            detail.capabilities.edit.comment
                && comment.can_edit.unwrap_or(own && detail.viewer.is_some())
        })
    }

    /// The verdicts both the host and this person's rights allow.
    pub fn verdicts(&self) -> Vec<Verdict> {
        let Some(detail) = &self.detail else { return Vec::new() };
        let allowed = &detail.viewer_permissions.verdicts;
        let offered = detail.capabilities.review.verdicts.iter();
        offered.filter(|verdict| allowed.contains(verdict)).copied().collect()
    }

    pub fn tracks_viewed(&self) -> bool {
        self.detail.as_ref().is_some_and(|detail| detail.capabilities.viewed_files.is_some())
    }

    pub fn viewed_state(&self, path: &str) -> ViewedState {
        self.viewed.state(path)
    }

    /// The source file, then the one drawn, for the file at `index` of the diff.
    pub fn file_pair(&self, index: usize) -> Option<(&File, &FileDiff)> {
        Some((self.code.files.get(index)?, self.code.state.files().get(index)?))
    }

    pub fn is_unified(&self) -> bool {
        self.code.state.mode() != DiffMode::Split
    }
}
