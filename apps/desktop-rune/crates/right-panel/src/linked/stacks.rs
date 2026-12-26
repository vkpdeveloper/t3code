use std::cmp::Reverse;

use t3_store::PullRequestLink as Link;

use super::{Sort, rank};

pub(super) struct Line<'a> {
    pub link: &'a Link,
    pub depth: usize,
    pub size: usize,
}

pub(super) fn lines<'a>(links: &[&'a Link], sort: Sort) -> Vec<Line<'a>> {
    let mut groups = t3_thread_details::pull_request_chains(links);
    let updated =
        |link: &&Link| link.snapshot.as_ref().and_then(|s| s.updated_at).unwrap_or(link.linked_at);
    groups.sort_by_key(|group| Reverse(group.layers.iter().map(updated).max()));
    match sort {
        Sort::Updated => {}
        Sort::Number => groups.sort_by_key(|group| {
            let link = group.layers[0];
            (&link.host, &link.repository, group.layers.iter().map(|link| link.number).min())
        }),
        _ => groups.sort_by_key(|group| group.layers.iter().map(|link| rank(link, sort)).min()),
    }
    groups
        .into_iter()
        .flat_map(|group| {
            let size = group.layers.len();
            group.layers.into_iter().zip(group.depths).enumerate().map(
                move |(index, (link, depth))| Line {
                    link,
                    depth,
                    size: if index == 0 { size } else { 0 },
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use t3_store::{PullRequestSnapshot, PullRequestState, Timestamp};

    fn link(number: u64, base: &str, head: &str) -> Link {
        Link {
            number,
            host: "github.com".into(),
            repository: "org/repo".into(),
            linked_at: Timestamp(number as i64 * 1000),
            snapshot: Some(PullRequestSnapshot {
                base_branch: base.into(),
                head_branch: head.into(),
                state: PullRequestState::Open,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn order(rows: &[&Link], sort: Sort) -> Vec<(u64, usize, usize)> {
        lines(rows, sort).iter().map(|row| (row.link.number, row.depth, row.size)).collect()
    }

    #[test]
    fn native_layers_use_the_best_coverage_and_never_gain_branch_children() {
        let mut base = link(9, "main", "a");
        let mut tip = link(2, "a", "b");
        base.stack = Some(json!({"id":"s","layers":[{"number":9},{"number":7},{"number":8}]}));
        tip.stack = Some(json!({"id":"s","layers":[{"number":9},{"number":2}]}));
        let outside = link(4, "b", "c");
        assert_eq!(
            order(&[&tip, &outside, &base], Sort::Number),
            [(9, 0, 2), (2, 1, 0), (4, 0, 1)]
        );
        base.stack = Some(json!({"id":"s","layers":[{"number":2},{"number":9}]}));
        assert_eq!(order(&[&tip, &base], Sort::Number), [(9, 0, 2), (2, 1, 0)]);
    }

    #[test]
    fn shared_bases_use_the_one_open_parent_and_stay_together_when_sorted() {
        let mut old = link(1, "main", "a");
        old.snapshot.as_mut().unwrap().state = PullRequestState::Closed;
        let base = link(3, "main", "a");
        let mut one = link(4, "a", "one");
        one.repository = "Org/Repo".into();
        let two = link(7, "a", "two");
        let child = link(5, "one", "child");
        let mut other = link(6, "a", "other");
        other.host = "elsewhere".into();
        let rows = [&old, &one, &two, &child, &base, &other];
        assert_eq!(
            order(&rows, Sort::Updated),
            [(3, 0, 4), (4, 1, 0), (5, 2, 0), (7, 1, 0), (6, 0, 1), (1, 0, 1)]
        );
        one.repository.clone_from(&base.repository);
        let duplicate = link(8, "main", "a");
        assert_eq!(
            order(&[&duplicate, &base, &one], Sort::Number),
            [(3, 0, 1), (4, 0, 1), (8, 0, 1)]
        );
    }

    #[test]
    fn cycles_and_already_landed_changes_stay_independent() {
        let a = link(2, "b", "a");
        let b = link(3, "a", "b");
        let mut landed = link(1, "a", "old");
        let snapshot = landed.snapshot.as_mut().unwrap();
        snapshot.state = PullRequestState::Merged;
        snapshot.merged_at = Some("1970-01-01T00:00:01Z".into());
        assert_eq!(order(&[&a, &b], Sort::Updated), [(3, 0, 1), (2, 0, 1)]);
        assert_eq!(order(&[&landed, &a], Sort::Updated), [(2, 0, 1), (1, 0, 1)]);
    }
}
