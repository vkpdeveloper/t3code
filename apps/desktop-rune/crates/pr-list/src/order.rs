//! Which rows show, in which groups and in which order.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::merge::{Merged, recency};
use crate::model::{Checks, Entry, Involvement, ListState, Mergeability, Review, Row, Sort, State};
use crate::query::{self, Filters};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Authored,
    ReviewRequested,
    Others,
}

pub type Groups = Vec<(Group, Vec<Row>)>;

/// The change requests one server lists for me first, whatever page of the list they are on.
#[derive(Clone, Copy)]
pub struct Priority<'a> {
    pub authored: &'a [Row],
    pub reviewing: &'a [Row],
}

pub struct Scene<'a> {
    /// What the current question was answered with, or the last answer while a new one travels.
    pub known: &'a Merged,
    /// The list without a search, for matches a host's whole-word search misses.
    pub baseline: Option<&'a [Row]>,
    pub priority: Option<Priority<'a>>,
    pub involvement: Involvement,
    pub filters: &'a Filters,
    pub text: &'a str,
    /// The hosts have answered exactly this search.
    pub answered: bool,
}

/// The rows a scene shows, before sorting.
pub fn groups(scene: &Scene) -> Groups {
    let merged = scene.known;
    let fits = |row: &Row| query::fits(row, scene.filters, merged.viewer(row).as_deref());
    let narrow = |row: &&Row| {
        let involved = match scene.involvement {
            Involvement::All => true,
            Involvement::Reviewing => row.viewer_review_requested,
            Involvement::Authored => merged.authored_by_viewer(row),
        };
        involved && fits(row)
    };
    let mut rows: Vec<Row> = merged.rows.iter().filter(narrow).cloned().collect();
    if !scene.text.is_empty() {
        let searches =
            |row: &Row| merged.providers.iter().any(|p| p.searches_on_host && p.host == row.host);
        rows.retain(|row| (scene.answered && searches(row)) || query::matches(row, scene.text));
        rank(&mut rows, scene.text);
        let listed: HashSet<&str> = rows.iter().map(|row| row.url.as_str()).collect();
        let missed =
            scene.baseline.unwrap_or_default().iter().filter(|row| {
                !listed.contains(row.url.as_str()) && query::matches(row, scene.text)
            });
        let mut missed: Vec<Row> = missed.filter(narrow).cloned().collect();
        rank(&mut missed, scene.text);
        rows.extend(missed);
    }
    if scene.involvement != Involvement::All {
        return vec![(Group::Others, rows)];
    }
    let priority = scene.priority.filter(|_| scene.text.is_empty());
    let Some(Priority { authored, reviewing }) = priority else {
        return by_involvement(merged, rows);
    };
    let kept = |rows: &[Row]| rows.iter().filter(|row| fits(row)).cloned().collect();
    with_priority(rows, kept(authored), kept(reviewing))
}

fn rank(rows: &mut [Row], text: &str) {
    rows.sort_by_cached_key(|row| (Reverse(query::score(row, text)), Reverse(row.updated)));
}

fn filled(groups: [(Group, Vec<Row>); 3]) -> Groups {
    groups.into_iter().filter(|(_, rows)| !rows.is_empty()).collect()
}

fn by_involvement(merged: &Merged, rows: Vec<Row>) -> Groups {
    let (authored, rest): (Vec<_>, Vec<_>) =
        rows.into_iter().partition(|row| merged.authored_by_viewer(row));
    let (reviewing, others) = rest.into_iter().partition(|row| row.viewer_review_requested);
    filled([
        (Group::Authored, authored),
        (Group::ReviewRequested, reviewing),
        (Group::Others, others),
    ])
}

/// Authored wins over review requested, and a copy from the list itself replaces either's own.
fn with_priority(rows: Vec<Row>, mut authored: Vec<Row>, mut reviewing: Vec<Row>) -> Groups {
    reviewing.retain(|row| !authored.iter().any(|held| held.url == row.url));
    let places = |rows: &[Row]| -> HashMap<String, usize> {
        rows.iter().enumerate().map(|(at, row)| (row.url.clone(), at)).collect()
    };
    let (mine, asked) = (places(&authored), places(&reviewing));
    let mut others = Vec::new();
    for row in rows {
        if let Some(&at) = mine.get(&row.url) {
            authored[at] = row;
        } else if let Some(&at) = asked.get(&row.url) {
            reviewing[at] = row;
        } else {
            others.push(row);
        }
    }
    authored.sort_by(|left, right| recency(left.updated, right.updated));
    reviewing.sort_by(|left, right| recency(left.updated, right.updated));
    filled([
        (Group::Authored, authored),
        (Group::ReviewRequested, reviewing),
        (Group::Others, others),
    ])
}

fn readiness(row: &Entry) -> u8 {
    let passing = row.checks_state == Some(Checks::Passing);
    match row {
        _ if row.mergeability == Mergeability::Conflicting => 4,
        _ if row.state != State::Open => 3,
        _ if row.is_draft => 2,
        _ if passing && row.review_decision == Some(Review::Approved) => 0,
        _ if passing => 1,
        _ => 2,
    }
}

/// What waits for its author comes first: conflicts, then requested changes, then failures.
fn author_priority(row: &Entry) -> u8 {
    let approved = row.review_decision == Some(Review::Approved);
    match row {
        _ if row.state != State::Open => 6,
        _ if row.mergeability == Mergeability::Conflicting => 0,
        _ if row.review_decision == Some(Review::ChangesRequested) => 1,
        _ if row.checks_state == Some(Checks::Failing) => 2,
        _ if row.is_draft => 3,
        _ if row.checks_state == Some(Checks::Passing) && approved => 5,
        _ => 4,
    }
}

/// `measured` says whether a row's line counts are known, which zero alone cannot.
pub fn sort(
    groups: &mut Groups,
    by: Sort,
    searching: bool,
    involvement: Involvement,
    measured: impl Fn(&Entry) -> bool,
) {
    // A search keeps its best match first unless the person asks for a date or a size.
    if by == Sort::Updated || (searching && matches!(by, Sort::Ready | Sort::Blocked)) {
        return;
    }
    let newest = |row: &Row| Reverse(row.updated);
    for (group, rows) in groups {
        let role = match group {
            Group::Authored => Involvement::Authored,
            Group::ReviewRequested => Involvement::Reviewing,
            Group::Others => involvement,
        };
        let touched = |row: &Row| Reverse(row.updated.or(row.created));
        match by {
            Sort::Updated => {}
            Sort::Ready => rows.sort_by_cached_key(|row| {
                (readiness(row), !measured(row), row.size(), newest(row))
            }),
            Sort::Blocked => match role {
                Involvement::All => {}
                Involvement::Authored => {
                    rows.sort_by_cached_key(|row| (author_priority(row), newest(row)));
                }
                Involvement::Reviewing => {
                    rows.sort_by_cached_key(|row| (row.state != State::Open, newest(row)));
                }
            },
            Sort::Newest => rows.sort_by_cached_key(|row| (Reverse(row.created), touched(row))),
            Sort::Oldest => {
                rows.sort_by_cached_key(|row| (row.created.is_none(), row.created, touched(row)));
            }
            Sort::Largest => {
                rows.sort_by_cached_key(|row| (!measured(row), Reverse(row.size()), touched(row)))
            }
            Sort::Smallest => {
                rows.sort_by_cached_key(|row| (!measured(row), row.size(), touched(row)));
            }
        }
    }
}

/// Lets rows held from the last answer stand in while a narrower question travels.
pub fn in_scope(row: &Entry, state: ListState, project: Option<&str>, host: Option<&str>) -> bool {
    in_state(row.state, state)
        && project.is_none_or(|project| row.project_id == project)
        && host.is_none_or(|host| row.host == host)
}

pub fn in_state(state: State, wanted: ListState) -> bool {
    match wanted {
        ListState::All => true,
        ListState::Open => state == State::Open,
        ListState::Closed => state == State::Closed,
        ListState::Merged => state == State::Merged,
    }
}

/// How many rows the longest single read returned, so a refresh can ask for all of them again.
pub fn longest_read(rows: &[Row]) -> usize {
    let mut counts: HashMap<(&str, String, String), usize> = HashMap::new();
    for row in rows {
        let whole = crate::hosts::lists_whole_host(&row.provider);
        let repository = if whole { String::new() } else { row.repository.to_lowercase() };
        *counts.entry((&row.environment, row.host.to_lowercase(), repository)).or_default() += 1;
    }
    counts.into_values().max().unwrap_or(0)
}

#[cfg(test)]
mod tests;
