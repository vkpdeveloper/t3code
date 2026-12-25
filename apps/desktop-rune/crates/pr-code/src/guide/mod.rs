//! The review guide: asking for one, following it while an agent writes it, and where the reader is.

mod stop;
mod view;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune::Tx;
use rune_kit::diff::{Annotation, DiffState, LineRef, Side};
use serde_json::json;
use t3_core::{App, motion};
use t3_diff::DiffId;
use t3_prefs::t;
use t3_ui::{Toast, toast};

use crate::act::Place;
use crate::load::{ask, next_page, page};
use crate::model::{ExcerptSide, Guide, GuideAnswer, GuideRun, Pending, Stop};
use crate::patch;
use crate::state::{Key, LineDraft, Pages, find, find_mut};
use crate::{ShowGuide, act};

pub use view::tab;

const POLL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct GuideState {
    answer: Option<GuideAnswer>,
    error: Option<String>,
    /// Asked to write one and waiting for the server to take it.
    starting: bool,
    polling: bool,
    /// Where the reader is in each guide, by the commit it was written for.
    tours: HashMap<String, Tour>,
    /// What the current stop shows.
    cards: Vec<Card>,
    open_files: HashSet<String>,
    stops_open: bool,
}

#[derive(Clone, Default)]
struct Tour {
    at: usize,
    read: HashSet<usize>,
}

/// A piece of the diff inside a stop.
pub struct Card {
    pub path: String,
    pub id: DiffId,
    pub state: DiffState,
    /// The excerpt it quotes, or None for a whole file.
    excerpt: Option<usize>,
    shown: usize,
    total: usize,
    /// Notes by the line they are about, as letters and titles.
    letters: Vec<(LineRef, Vec<(String, String)>)>,
}

impl GuideState {
    pub fn is_loaded(&self) -> bool {
        self.answer.is_some()
    }

    pub fn is_running(&self) -> bool {
        self.starting
            || self.answer.as_ref().is_some_and(|a| matches!(a.run, Some(GuideRun::Running {})))
    }

    fn guide(&self) -> Option<&Guide> {
        self.answer.as_ref()?.guide.as_ref()
    }

    /// Written for commits that are no longer the latest.
    fn is_stale(&self) -> bool {
        let Some(answer) = &self.answer else { return false };
        let head = answer.current_head_sha.as_ref();
        self.guide().is_some_and(|guide| head.is_some_and(|head| *head != guide.head_sha))
    }

    /// Why the last try for the current commits failed.
    fn failure(&self) -> Option<&str> {
        let answer = self.answer.as_ref()?;
        match &answer.run {
            Some(GuideRun::Failed { head_sha, detail })
                if Some(head_sha) == answer.current_head_sha.as_ref() =>
            {
                Some(detail)
            }
            _ => None,
        }
    }

    fn tour(&self) -> Tour {
        let Some(guide) = self.guide() else { return Tour::default() };
        let mut tour = self.tours.get(&guide.head_sha).cloned().unwrap_or_default();
        tour.at = tour.at.min(guide.stops.len().saturating_sub(1));
        tour
    }

    fn stop(&self) -> Option<(usize, &Stop)> {
        let at = self.tour().at;
        Some((at, self.guide()?.stops.get(at)?))
    }

    pub fn card(&self, index: usize) -> Option<&Card> {
        self.cards.get(index)
    }

    pub fn card_mut(&mut self, index: usize) -> Option<&mut Card> {
        self.cards.get_mut(index)
    }

    /// Puts unsent comments, the open composer and note letters under the lines on show.
    pub fn annotate(&mut self, draft: &Option<LineDraft>, pending: &[Pending]) {
        for (index, card) in self.cards.iter_mut().enumerate() {
            let Some(file) = card.state.files().first() else { continue };
            let mut notes: Vec<Annotation> = card
                .letters
                .iter()
                .map(|(line, _)| Annotation::new(0, *line, "letters".to_owned()))
                .collect();
            for comment in pending.iter().filter(|comment| comment.path == card.path) {
                let (side, line) = comment.position.anchor();
                if let Some(at) = patch::place(file, patch::side(side), line, true) {
                    notes.push(Annotation::new(0, at, format!("p:{}", comment.id)));
                }
            }
            if let Some(draft) = draft.as_ref().filter(|it| it.place == Place::Excerpt(index)) {
                notes.push(Annotation::new(0, draft.at, "draft".to_owned()));
            }
            card.state.set_annotations(notes);
        }
    }

    /// What tells a card apart from the others of its stop.
    fn cards_shown(&self) -> Vec<(String, Option<usize>)> {
        self.cards.iter().map(|card| (card.path.clone(), card.excerpt)).collect()
    }

    /// Cuts the current stop's excerpts out of the files that have loaded.
    fn deal(&mut self, pages: Option<&Pages>) {
        let Some((_, stop)) = self.stop() else {
            self.cards.clear();
            return;
        };
        let find = |path: &str| pages?.files().find(|file| file.path() == path);
        let mut cards = Vec::new();
        for (index, excerpt) in stop.excerpts.iter().enumerate() {
            let slice = find(&excerpt.path).and_then(|file| {
                patch::slice(&file.diff, excerpt.side, excerpt.start, excerpt.end)
            });
            if let Some(slice) = slice {
                let letters = letters(stop, index);
                let letters = letters
                    .into_iter()
                    .filter_map(|(line, notes)| {
                        let side =
                            if excerpt.side == ExcerptSide::Old { Side::Old } else { Side::New };
                        Some((patch::place(&slice.diff, side, line, true)?, notes))
                    })
                    .collect();
                cards.push(Card {
                    path: excerpt.path.clone(),
                    id: DiffId::default(),
                    state: DiffState::new(vec![slice.diff]),
                    excerpt: Some(index),
                    shown: slice.shown,
                    total: slice.total,
                    letters,
                });
            }
        }
        for path in other_files(stop).filter(|path| self.open_files.contains(*path)) {
            if let Some(file) = find(path).filter(|file| !file.diff.hunks.is_empty()) {
                let lines = file.diff.hunks.iter().map(|hunk| hunk.lines.len()).sum();
                cards.push(Card {
                    path: path.to_owned(),
                    id: DiffId::default(),
                    state: DiffState::new(vec![file.diff.clone()]),
                    excerpt: None,
                    shown: lines,
                    total: lines,
                    letters: Vec::new(),
                });
            }
        }
        self.cards = cards;
    }
}

/// The files of a stop it quotes nothing from.
fn other_files(stop: &Stop) -> impl Iterator<Item = &str> {
    let quoted = |path: &str| stop.excerpts.iter().any(|excerpt| excerpt.path == path);
    stop.files.iter().map(|file| file.path.as_str()).filter(move |path| !quoted(path))
}

/// Every file of a stop, each once.
fn stop_files(stop: &Stop) -> Vec<&str> {
    let mut paths: Vec<&str> = Vec::new();
    let quoted = stop.excerpts.iter().map(|excerpt| excerpt.path.as_str());
    for path in quoted.chain(stop.files.iter().map(|file| file.path.as_str())) {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// "A" to "Z", then numbers.
fn marker(index: usize) -> String {
    match u8::try_from(index) {
        Ok(index @ 0..26) => char::from(b'A' + index).to_string(),
        _ => (index + 1).to_string(),
    }
}

/// The notes that fall inside an excerpt, by line.
fn letters(stop: &Stop, excerpt: usize) -> Vec<(u32, Vec<(String, String)>)> {
    let excerpt = &stop.excerpts[excerpt];
    let mut lines: Vec<(u32, Vec<(String, String)>)> = Vec::new();
    for (index, note) in stop.notes.iter().enumerate() {
        if note.path != excerpt.path || !(excerpt.start..=excerpt.end).contains(&note.line) {
            continue;
        }
        let entry = (marker(index), note.title.clone());
        match lines.iter_mut().find(|(line, _)| *line == note.line) {
            Some((_, notes)) => notes.push(entry),
            None => lines.push((note.line, vec![entry])),
        }
    }
    lines
}

pub fn load(app: &mut App, key: &Key) {
    if !crate::has_guide_tab(app, &key.environment) {
        return;
    }
    ask(app, key, "pullRequests.reviewGuide", json!({}), arrived);
}

pub fn arrived(app: &mut App, tx: &mut Tx, key: &Key, answer: Result<GuideAnswer, String>) {
    let Some(review) = find_mut(app, key) else { return };
    let was_running = review.guide.is_running() && !review.guide.starting;
    match answer {
        Ok(answer) => {
            review.guide.answer = Some(answer);
            review.guide.error = None;
        }
        Err(error) => review.guide.error = Some(error),
    }
    let running = review.guide.is_running();
    let failed = review.guide.failure().is_some();
    let on_screen = review.guide_open;
    deal(app, key);
    want_files(app, key);
    if running {
        poll(app, key);
    } else if was_running && !on_screen {
        settled(app, tx, key, failed);
    }
}

fn poll(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key).filter(|review| !review.guide.polling) else { return };
    review.guide.polling = true;
    let key = key.clone();
    t3_ui::after(app, POLL, move |app, _| {
        if let Some(review) = find_mut(app, &key) {
            review.guide.polling = false;
            load(app, &key);
        }
    });
}

fn settled(app: &mut App, tx: &mut Tx, key: &Key, failed: bool) {
    let title = find(app, key).and_then(|review| review.detail.as_ref()).map(|d| d.title.clone());
    let message = if failed {
        Toast::error(t(app, "Review guide failed", &[]))
    } else {
        Toast::success(t(app, "Review guide ready", &[]))
    };
    let (to, open) = (key.clone(), t(app, "Open guide", &[]));
    let message = message.description(title.unwrap_or_default()).action(open, move |app, tx| {
        app.emit(tx, ShowGuide { environment: to.environment.clone(), url: to.url.to_string() });
    });
    toast(app, tx, message.key(format!("review-guide:{}", key.url)));
}

fn write(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key).filter(|review| !review.guide.is_running()) else {
        return;
    };
    review.guide.starting = true;
    ask(app, key, "pullRequests.generateReviewGuide", json!({}), |app, tx, key, answer| {
        if let Some(review) = find_mut(app, key) {
            review.guide.starting = false;
        }
        match answer {
            Ok(answer) => arrived(app, tx, key, Ok(answer)),
            Err(error) => {
                crate::load::failed(app, tx, "Could not start a review guide", &error);
            }
        }
    });
}

fn deal(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    let before = review.guide.cards_shown();
    review.guide.deal(review.pages.get(&None));
    let after = review.guide.cards_shown();
    if let Some(draft) = &mut review.notes.draft
        && let Place::Excerpt(index) = draft.place
    {
        // Cards that loaded since may have moved the one being written in.
        let card = before.get(index);
        match after.iter().position(|other| Some(other) == card) {
            Some(now) => draft.place = Place::Excerpt(now),
            None => review.notes.draft = None,
        }
    }
    review.annotate();
}

/// Loads the diff until it has every file of the current stop.
pub fn want_files(app: &mut App, key: &Key) {
    let Some(review) = find(app, key).filter(|review| review.guide_open) else { return };
    let Some((_, stop)) = review.guide.stop() else { return };
    let pages = review.pages.get(&None);
    let has = |path: &&str| pages.is_some_and(|p| p.files().any(|file| file.path() == *path));
    let missing = !stop_files(stop).iter().all(has);
    let first = pages.is_none_or(|p| p.list.is_empty() && !p.loading && p.error.is_none());
    let short = review.guide.cards.len() < stop.excerpts.len() + review.guide.open_files.len();
    if missing && first {
        page(app, key, None, None);
    } else if missing {
        next_page(app, key, None);
    }
    if short {
        deal(app, key);
    }
}

/// Goes to a stop. Going forward marks the one left behind as read.
fn go_to(app: &mut App, tx: &mut Tx, key: &Key, next: usize) {
    let Some(review) = find_mut(app, key) else { return };
    let mut tour = review.guide.tour();
    let Some(guide) = review.guide.guide() else { return };
    let next = next.min(guide.stops.len().saturating_sub(1));
    if next == tour.at {
        return;
    }
    if next > tour.at {
        tour.read.insert(tour.at);
    }
    tour.at = next;
    let head = guide.head_sha.clone();
    review.guide.tours.insert(head, tour);
    review.guide.stops_open = false;
    review.guide.open_files.clear();
    review.notes.draft.take_if(|draft| draft.place != Place::Code);
    deal(app, key);
    tx.motion(motion::LAYOUT);
    want_files(app, key);
    tx.scroll_to_instant("pr-guide-scroll", 0.0, 0.0);
}

fn step(app: &mut App, tx: &mut Tx, key: &Key, forward: bool) {
    let Some(at) = find(app, key).map(|review| review.guide.tour().at) else { return };
    go_to(app, tx, key, if forward { at + 1 } else { at.saturating_sub(1) });
}

/// Marks the last stop read and opens the review form.
fn finish(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    let mut tour = review.guide.tour();
    tour.read.insert(tour.at);
    if let Some(guide) = review.guide.guide() {
        let head = guide.head_sha.clone();
        review.guide.tours.insert(head, tour);
    }
    review.reviewing = true;
    t3_ui::open(app, tx, crate::review::POPUP);
}

fn toggle_file(app: &mut App, key: &Key, path: &str) {
    let Some(review) = find_mut(app, key) else { return };
    if !review.guide.open_files.remove(path) {
        review.guide.open_files.insert(path.to_owned());
    }
    deal(app, key);
}

fn can_write(app: &App, key: &Key, place: Place) -> bool {
    act::can_select(app, key, place)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Excerpt, Note, StopFile};

    fn stop() -> Stop {
        let note = |path: &str, line| Note { path: path.into(), line, ..Note::default() };
        let file = |path: &str| StopFile { path: path.into(), note: None };
        Stop {
            excerpts: vec![Excerpt { path: "a".into(), start: 5, end: 9, ..Excerpt::default() }],
            files: vec![file("a"), file("b")],
            notes: vec![note("a", 6), note("b", 6), note("a", 6), note("a", 12)],
            ..Stop::default()
        }
    }

    #[test]
    fn notes_keep_their_letter_from_the_whole_stop() {
        let stop = stop();
        let found = letters(&stop, 0);
        assert_eq!(found.len(), 1);
        let marks: Vec<&str> = found[0].1.iter().map(|(mark, _)| mark.as_str()).collect();
        assert_eq!((found[0].0, marks), (6, vec!["A", "C"]));
        assert_eq!((marker(25), marker(26)), ("Z".to_owned(), "27".to_owned()));
        assert_eq!(stop_files(&stop), ["a", "b"]);
        assert_eq!(other_files(&stop).collect::<Vec<_>>(), ["b"]);
    }
}
