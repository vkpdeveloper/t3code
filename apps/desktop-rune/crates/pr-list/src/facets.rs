//! The authors and labels the filter pickers offer, counted over the rows that are loaded.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::model::{Actor, Label, ListState, Row, State};
use crate::order::in_state;
use crate::query::fold;

/// How many loaded matches come before the hosts' answers.
const LOADED_FIRST: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub struct Author {
    pub actor: Actor,
    pub count: usize,
    pub merged: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Counted {
    pub label: Label,
    pub count: usize,
}

fn same(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Whoever merged the most leads.
pub fn authors(rows: &[Row], state: ListState) -> Vec<Author> {
    let mut held: HashMap<String, Author> = HashMap::new();
    for row in rows {
        let Some(actor) = row.author.as_ref().filter(|actor| !actor.login.trim().is_empty()) else {
            continue;
        };
        let author = held.entry(same(&actor.login)).or_insert_with(|| Author {
            actor: actor.clone(),
            count: 0,
            merged: 0,
        });
        author.count += usize::from(in_state(row.state, state));
        author.merged += usize::from(row.state == State::Merged);
    }
    let mut authors: Vec<Author> = held.into_values().filter(|author| author.count > 0).collect();
    authors.sort_by_cached_key(|author| {
        (Reverse(author.merged), Reverse(author.count), same(&author.actor.login))
    });
    authors
}

pub fn labels(rows: &[Row], state: ListState) -> Vec<Counted> {
    let mut held: HashMap<String, Counted> = HashMap::new();
    for label in rows.iter().filter(|row| in_state(row.state, state)).flat_map(|row| &row.labels) {
        let counted = held
            .entry(same(&label.name))
            .or_insert_with(|| Counted { label: label.clone(), count: 0 });
        counted.count += 1;
        if counted.label.color.is_none() {
            counted.label.color = label.color.clone();
        }
    }
    let mut labels: Vec<Counted> = held.into_values().collect();
    labels.sort_by_cached_key(|label| (Reverse(label.count), same(&label.label.name)));
    labels
}

/// The loaded ones that match, then what only the hosts know.
fn choices<T: Clone>(
    loaded: &[T],
    hosted: impl Iterator<Item = T>,
    fits: impl Fn(&T) -> bool,
    name: impl Fn(&T) -> String,
) -> Vec<T> {
    let mut found: Vec<T> = loaded.iter().filter(|item| fits(item)).cloned().collect();
    let new: Vec<T> = hosted
        .filter(|item| fits(item) && !loaded.iter().any(|held| name(held) == name(item)))
        .collect();
    // The picker shows a short list, and loaded matches alone could fill it.
    let at = found.len().min(LOADED_FIRST);
    found.splice(at..at, new);
    found
}

pub fn author_choices(loaded: &[Author], hosted: &[Actor], text: &str) -> Vec<Author> {
    let text = fold(text.trim());
    let hosted = hosted.iter().map(|actor| Author { actor: actor.clone(), count: 0, merged: 0 });
    let fits = |author: &Author| {
        let name = author.actor.name.as_deref().unwrap_or_default();
        fold(&author.actor.login).contains(&text) || fold(name).contains(&text)
    };
    choices(loaded, hosted, fits, |author| same(&author.actor.login))
}

pub fn label_choices(loaded: &[Counted], hosted: &[Label], text: &str) -> Vec<Counted> {
    let text = fold(text.trim());
    let hosted = hosted.iter().map(|label| Counted { label: label.clone(), count: 0 });
    let fits = |label: &Counted| fold(&label.label.name).contains(&text);
    choices(loaded, hosted, fits, |label| same(&label.label.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Entry;

    fn row(author: &str, state: State) -> Row {
        let actor = Actor { login: author.into(), ..Actor::default() };
        Entry { author: Some(actor), state, ..Entry::default() }.into()
    }

    #[test]
    fn hosted_authors_follow_the_first_loaded_ones() {
        let mut rows = vec![row("Zoe", State::Merged), row("zoe", State::Open)];
        rows.extend((0..20).map(|at| row(&format!("dev{at:02}"), State::Open)));
        rows.push(row("gone", State::Closed));
        let loaded = authors(&rows, ListState::Open);
        assert_eq!(loaded.len(), 21);
        assert_eq!((loaded[0].count, loaded[0].merged), (1, 1));

        let hosted =
            ["ZOE", "devon"].map(|login| Actor { login: login.into(), ..Actor::default() });
        let found = author_choices(&loaded, &hosted, "");
        assert_eq!((found.len(), found[15].actor.login.as_str()), (22, "devon"));
        let found = author_choices(&loaded, &hosted, "devo");
        assert_eq!(found.len(), 1);
    }
}
