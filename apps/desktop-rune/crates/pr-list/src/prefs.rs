//! What the list was last set to show, and the sets a person saved under a name.

use serde::{Deserialize, Serialize};
use t3_core::{App, EnvironmentId};
use t3_prefs::ui_state;

use crate::model::{Checks, Draft, Involvement, ListState, Review, Sort};
use crate::query::Filters;

const PREFERENCES: &str = "pull-requests.preferences";
const VIEWS: &str = "pull-requests.views";
pub const WIDTH: &str = "pull-requests.detail-width";
const LONGEST_NAME: usize = 80;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub involvement: Involvement,
    pub state: ListState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub q: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    pub sort: Sort,
}

impl Preferences {
    pub fn environment(&self) -> Option<EnvironmentId> {
        self.environment_id.as_deref().map(Into::into)
    }

    /// The Filters menu's own values, without what is typed into the search.
    pub fn menu(&self) -> Filters {
        Filters {
            labels: self.labels.iter().map(|label| vec![label.clone()]).collect(),
            author: self.author.clone(),
            draft: self.draft,
            review: self.review,
            checks: self.checks,
            ..Filters::default()
        }
    }

    pub fn set_menu(&mut self, filters: Filters) {
        self.labels = filters.labels.into_iter().flatten().collect();
        self.author = filters.author;
        self.draft = filters.draft;
        self.review = filters.review;
        self.checks = filters.checks;
    }

    fn same(&self, other: &Self) -> bool {
        let plain = |held: &Self| {
            let mut held = held.clone();
            held.q = held.q.trim().to_owned();
            held.labels.sort();
            held
        };
        plain(self) == plain(other)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: String,
    pub name: String,
    pub preferences: Preferences,
}

#[derive(Default)]
pub struct SavedViews {
    pub all: Vec<SavedView>,
    /// The one last picked. It stays named, and marked, once the filters move away from it.
    picked: Option<String>,
}

impl SavedViews {
    pub fn load(app: &App) -> Self {
        Self { all: ui_state::get(app, VIEWS).unwrap_or_default(), picked: None }
    }

    /// The view the list shows, and whether the filters have moved on since.
    pub fn current(&self, now: &Preferences) -> Option<(&SavedView, bool)> {
        let picked = self.picked.as_ref().and_then(|id| self.all.iter().find(|v| v.id == *id));
        picked
            .or_else(|| self.all.iter().find(|view| view.preferences.same(now)))
            .map(|view| (view, !view.preferences.same(now)))
    }

    pub fn pick(&mut self, id: &str) -> Option<Preferences> {
        let view = self.all.iter().find(|view| view.id == id)?;
        self.picked = Some(view.id.clone());
        Some(view.preferences.clone())
    }

    /// Why a view cannot take this name. `except` is the view being renamed.
    pub fn refuse(&self, name: &str, except: Option<&str>) -> Option<&'static str> {
        let name = name.trim();
        let taken = |view: &SavedView| {
            Some(view.id.as_str()) != except && view.name.to_lowercase() == name.to_lowercase()
        };
        match name {
            "" => Some("Enter a name for this view."),
            name if name.encode_utf16().count() > LONGEST_NAME => {
                Some("Use 80 characters or fewer.")
            }
            _ if self.all.iter().any(taken) => Some("A view with this name already exists."),
            _ => None,
        }
    }

    pub fn save(&mut self, name: &str, preferences: Preferences, now: i64) {
        let id = format!("view-{now}-{}", self.all.len());
        self.picked = Some(id.clone());
        self.all.push(SavedView { id, name: name.trim().to_owned(), preferences });
    }

    pub fn edit(&mut self, id: &str, edit: impl FnOnce(&mut SavedView)) {
        if let Some(view) = self.all.iter_mut().find(|view| view.id == id) {
            edit(view);
        }
    }

    pub fn delete(&mut self, id: &str) {
        self.all.retain(|view| view.id != id);
    }
}

pub fn load(app: &App) -> Preferences {
    ui_state::get(app, PREFERENCES).unwrap_or_default()
}

pub fn store(app: &mut App, preferences: &Preferences) {
    ui_state::set(app, PREFERENCES, preferences);
}

pub fn store_views(app: &mut App, views: &[SavedView]) {
    ui_state::set(app, VIEWS, &views);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_view_stays_named_after_it_is_changed() {
        let mut views = SavedViews::default();
        let mine = Preferences {
            involvement: Involvement::Authored,
            labels: vec!["b".into(), "a".into()],
            ..Preferences::default()
        };
        views.save("Mine", mine.clone(), 1);
        views.picked = None;
        let reordered = Preferences { labels: vec!["a".into(), "b".into()], ..mine.clone() };
        assert!(matches!(views.current(&reordered), Some((_, false))));
        let moved = Preferences { state: ListState::Merged, ..mine };
        assert!(views.current(&moved).is_none());
        let id = views.all[0].id.clone();
        views.pick(&id);
        assert!(matches!(views.current(&moved), Some((_, true))));
    }

    #[test]
    fn names_are_short_and_unique() {
        let mut views = SavedViews::default();
        views.save(" Mine ", Preferences::default(), 1);
        assert!(views.refuse("mine", None).is_some());
        assert!(views.refuse("mine", Some(&views.all[0].id)).is_none());
        assert!(views.refuse("  ", None).is_some());
        assert!(views.refuse(&"x".repeat(81), None).is_some());
    }
}
