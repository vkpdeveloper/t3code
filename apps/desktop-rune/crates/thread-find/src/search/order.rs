use std::collections::HashSet;

use t3_core::ThreadRef;

/// Places past the limit that a slower server's best matches may take.
const LATE_ROOM: usize = 3;

/// The order message matches were last shown in. A late answer must not move the row under the
/// pointer or the arrow keys.
#[derive(Debug, Default)]
pub(crate) struct Order {
    query: String,
    keys: Vec<ThreadRef>,
    shown: usize,
    lead: Option<ThreadRef>,
}

impl Order {
    /// Takes a new ranking. When `locked`, rows already on screen stay where they are.
    pub fn update(
        &mut self,
        query: &str,
        ranked: Vec<ThreadRef>,
        limit: usize,
        locked: bool,
        can_lead: impl Fn(&ThreadRef) -> bool,
    ) {
        let same = self.query == query;
        if !(same && locked) {
            self.lead = ranked.iter().find(|key| can_lead(key)).cloned();
            self.shown = ranked.len().min(limit);
            (self.query, self.keys) = (query.into(), ranked);
            return;
        }
        let listed: HashSet<&ThreadRef> = ranked.iter().collect();
        self.lead = self.lead.take().filter(|lead| listed.contains(lead));
        let kept = self.keys.iter().take(self.shown).filter(|key| listed.contains(key));
        let mut keys: Vec<ThreadRef> = kept.cloned().collect();
        let held = keys.len();
        let seen: HashSet<&ThreadRef> = self.keys.iter().collect();
        let on_screen: HashSet<ThreadRef> = keys.iter().cloned().collect();
        let mut arrived = 0;
        for key in &ranked {
            if !on_screen.contains(key) {
                arrived += usize::from(!seen.contains(key));
                keys.push(key.clone());
            }
        }
        let room = limit.max(held + arrived.min(LATE_ROOM));
        self.shown = keys.len().min(limit + LATE_ROOM).min(room);
        self.keys = keys;
    }

    pub fn shown(&self) -> impl Iterator<Item = &ThreadRef> {
        self.keys.iter().take(self.shown)
    }

    /// The match worth listing above threads that only share a project or environment name.
    pub fn lead(&self, query: &str) -> Option<&ThreadRef> {
        self.lead.as_ref().filter(|_| self.query == query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &str) -> Vec<ThreadRef> {
        let key = |c: char| ThreadRef { environment: "e".into(), thread: c.to_string().into() };
        names.chars().map(key).collect()
    }

    fn shown(order: &Order) -> String {
        order.shown().map(|key| &*key.thread).collect()
    }

    #[test]
    fn late_answers_reorder_only_until_locked() {
        let mut order = Order::default();
        order.update("q", keys("bc"), 3, false, |_| true);
        order.update("q", keys("abc"), 3, false, |_| true);
        assert_eq!((shown(&order).as_str(), order.lead("q")), ("abc", Some(&keys("a")[0])));
        order.update("q", keys("xaybc"), 3, true, |_| true);
        assert_eq!(shown(&order), "abcxy");
        assert_eq!(order.lead("q"), Some(&keys("a")[0]));
        order.update("q", keys("xyc"), 3, true, |_| true);
        assert_eq!(shown(&order), "cxy");
        order.update("next", keys("zc"), 3, true, |_| false);
        assert_eq!((shown(&order).as_str(), order.lead("next")), ("zc", None));
    }
}
