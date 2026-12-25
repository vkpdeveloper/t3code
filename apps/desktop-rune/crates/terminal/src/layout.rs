//! Which terminals a thread shows and how they share the space: groups of panes, one group on
//! screen at a time.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub const MAX_PER_GROUP: usize = 4;
pub const DEFAULT_HEIGHT: f32 = 280.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    /// Side by side.
    #[default]
    Horizontal,
    /// Stacked.
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub terminals: Vec<String>,
    #[serde(default)]
    pub direction: Direction,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub open: bool,
    pub height: f32,
    pub groups: Vec<Group>,
    pub active: Option<String>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { open: false, height: DEFAULT_HEIGHT, groups: Vec::new(), active: None }
    }
}

impl Layout {
    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.groups.iter().flat_map(|group| &group.terminals)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids().any(|known| known == id)
    }

    fn place(&self, id: &str) -> Option<(usize, usize)> {
        self.groups.iter().enumerate().find_map(|(group, g)| {
            g.terminals.iter().position(|known| known == id).map(|at| (group, at))
        })
    }

    pub fn active_group(&self) -> Option<&Group> {
        self.groups.get(self.place(self.active.as_deref()?)?.0)
    }

    pub fn can_split(&self) -> bool {
        self.active_group().is_some_and(|group| group.terminals.len() < MAX_PER_GROUP)
    }

    /// A group of its own, in front.
    pub fn add(&mut self, id: String) {
        if !self.contains(&id) {
            self.groups
                .push(Group { terminals: vec![id.clone()], direction: Direction::default() });
        }
        self.active = Some(id);
    }

    /// Next to the active terminal. False when the group is full.
    pub fn split(&mut self, id: String, direction: Direction) -> bool {
        let Some((group, at)) = self.active.as_deref().and_then(|active| self.place(active)) else {
            self.add(id);
            return true;
        };
        let group = &mut self.groups[group];
        if group.terminals.len() >= MAX_PER_GROUP {
            return false;
        }
        group.direction = direction;
        group.terminals.insert(at + 1, id.clone());
        self.active = Some(id);
        true
    }

    pub fn activate(&mut self, id: &str) {
        if self.contains(id) {
            self.active = Some(id.to_owned());
        }
    }

    /// The neighbour in its group comes to the front, then the nearest other terminal. Closing the
    /// last one closes the drawer.
    pub fn remove(&mut self, id: &str) {
        let Some((group, at)) = self.place(id) else { return };
        let index = self.ids().position(|known| known == id).unwrap_or(0);
        self.groups[group].terminals.remove(at);
        let left = &self.groups[group].terminals;
        let beside = left.get(at).or_else(|| left.last()).cloned();
        self.groups.retain(|group| !group.terminals.is_empty());
        if self.active.as_deref() == Some(id) {
            self.active = beside.or_else(|| {
                let count = self.ids().count();
                self.ids().nth(index.min(count.saturating_sub(1))).cloned()
            });
        }
        self.open &= self.active.is_some();
    }

    /// `step` terminals on from the active one, wrapping.
    pub fn cycle(&mut self, step: isize) {
        let ids: Vec<&String> = self.ids().collect();
        let at = ids.iter().position(|id| Some(*id) == self.active.as_ref());
        if let Some(at) = at {
            let next = (at as isize + step).rem_euclid(ids.len() as isize) as usize;
            self.active = Some(ids[next].clone());
        }
    }

    /// Follows terminals opened or closed by another window or an agent. `seen` holds what the
    /// server listed before: only those can have been closed there, a new one may not be up yet.
    pub fn reconcile(&mut self, server: &[String], seen: &HashSet<String>) {
        let gone: Vec<String> =
            self.ids().filter(|id| seen.contains(*id) && !server.contains(id)).cloned().collect();
        gone.iter().for_each(|id| self.remove(id));
        for id in server {
            if !self.contains(id) {
                let active = self.active.take();
                self.add(id.clone());
                self.active = active.or_else(|| self.active.take());
            }
        }
    }
}

/// The lowest `term-N` that `taken` does not hold.
pub fn next_id(taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| format!("term-{n}")).find(|id| !taken(id)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(groups: &[&[&str]], active: &str) -> Layout {
        let group = |ids: &&[&str]| Group {
            terminals: ids.iter().map(|id| id.to_string()).collect(),
            direction: Direction::Horizontal,
        };
        let groups = groups.iter().map(group).collect();
        Layout { open: true, groups, active: Some(active.into()), ..Layout::default() }
    }

    fn active(layout: &Layout) -> &str {
        layout.active.as_deref().unwrap_or("-")
    }

    #[test]
    fn split_goes_after_the_active_pane_until_full() {
        let mut l = layout(&[&["a", "b"]], "a");
        assert!(l.split("c".into(), Direction::Vertical));
        assert_eq!(l.groups[0].terminals, ["a", "c", "b"]);
        assert!(l.split("d".into(), Direction::Vertical));
        assert!(!l.can_split());
        assert!(!l.split("e".into(), Direction::Vertical));
        assert_eq!(active(&l), "d");
    }

    #[test]
    fn closing_moves_to_a_neighbour_then_closes_the_drawer() {
        let mut l = layout(&[&["a", "b"], &["c"]], "a");
        l.remove("a");
        assert_eq!(active(&l), "b");
        l.remove("b");
        assert_eq!(active(&l), "c");
        assert!(l.open);
        l.remove("c");
        assert_eq!((active(&l), l.open), ("-", false));
    }

    #[test]
    fn cycling_wraps_across_groups() {
        let mut l = layout(&[&["a", "b"], &["c"]], "c");
        l.cycle(1);
        assert_eq!(active(&l), "a");
        l.cycle(-1);
        assert_eq!(active(&l), "c");
    }

    #[test]
    fn follows_the_server_but_keeps_terminals_it_has_not_listed_yet() {
        let mut l = layout(&[&["a"], &["fresh"]], "a");
        let seen = HashSet::from(["a".to_owned()]);
        l.reconcile(&["b".into()], &seen);
        assert_eq!(l.ids().collect::<Vec<_>>(), ["fresh", "b"]);
        assert_eq!(active(&l), "fresh");
    }

    #[test]
    fn ids_fill_gaps() {
        assert_eq!(next_id(|id| id == "term-1" || id == "term-3"), "term-2");
    }
}
