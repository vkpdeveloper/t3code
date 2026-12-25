use std::sync::Arc;

use super::*;
use crate::model::{Actor, Provider};

fn row(number: i64, edit: impl FnOnce(&mut Entry)) -> Row {
    let mut entry = Entry {
        environment: "a".into(),
        host: "github.com".into(),
        repository: "acme/atlas".into(),
        number,
        title: format!("Change {number}"),
        url: format!("u/{number}"),
        author: Some(Actor { login: "bob".into(), ..Actor::default() }),
        updated: Some(number),
        created: Some(number),
        ..Entry::default()
    };
    edit(&mut entry);
    Arc::new(entry)
}

fn by(login: &str) -> impl FnOnce(&mut Entry) {
    let author = Actor { login: login.into(), ..Actor::default() };
    move |entry| entry.author = Some(author)
}

fn merged(rows: Vec<Row>) -> Merged {
    let viewers = HashMap::from([(("a".into(), "github.com".into()), "Octocat".to_owned())]);
    Merged { viewers, rows, ..Merged::default() }
}

fn scene<'a>(known: &'a Merged, filters: &'a Filters) -> Scene<'a> {
    Scene {
        known,
        baseline: None,
        priority: None,
        involvement: Involvement::All,
        filters,
        text: "",
        answered: true,
    }
}

fn numbers(groups: &Groups) -> Vec<(Group, Vec<i64>)> {
    groups.iter().map(|(group, rows)| (*group, rows.iter().map(|r| r.number).collect())).collect()
}

#[test]
fn rows_group_by_what_they_are_to_me() {
    let known = merged(vec![
        row(3, |_| {}),
        row(2, by("octocat")),
        row(1, |entry| entry.viewer_review_requested = true),
    ]);
    let filters = Filters::default();
    let all = scene(&known, &filters);
    assert_eq!(
        numbers(&groups(&all)),
        [(Group::Authored, vec![2]), (Group::ReviewRequested, vec![1]), (Group::Others, vec![3])]
    );
    let mine = Scene { involvement: Involvement::Authored, ..scene(&known, &filters) };
    assert_eq!(numbers(&groups(&mine)), [(Group::Others, vec![2])]);
}

#[test]
fn priority_reads_add_rows_the_page_does_not_hold() {
    let known = merged(vec![row(9, |entry| entry.title = "fresh".into()), row(8, |_| {})]);
    let filters = Filters::default();
    let authored = [row(9, by("octocat")), row(4, by("octocat"))];
    let reviewing = [row(9, |_| {}), row(5, |_| {})];
    let priority = Some(Priority { authored: &authored, reviewing: &reviewing });
    let found = groups(&Scene { priority, ..scene(&known, &filters) });
    assert_eq!(
        numbers(&found),
        [
            (Group::Authored, vec![9, 4]),
            (Group::ReviewRequested, vec![5]),
            (Group::Others, vec![8])
        ]
    );
    assert_eq!(found[0].1[0].title, "fresh");
}

#[test]
fn a_hosts_search_is_trusted_and_its_misses_are_added() {
    let mut known = merged(vec![row(1, |_| {}), row(2, |entry| entry.title = "Parser".into())]);
    known.providers =
        vec![Provider { host: "github.com".into(), searches_on_host: true, ..Provider::default() }];
    let baseline = [row(3, |entry| entry.title = "Unparsed parser".into()), row(4, |_| {})];
    let filters = Filters::default();
    let search = |answered| {
        let found = groups(&Scene {
            text: "parse",
            baseline: Some(&baseline),
            answered,
            ..scene(&known, &filters)
        });
        numbers(&found).remove(0).1
    };
    // Row 1 matched in its description, which only the host can see.
    assert_eq!(search(true), [2, 1, 3]);
    assert_eq!(search(false), [2, 3]);
}

fn sorted(by: Sort, rows: &[Row]) -> Vec<i64> {
    let mut groups = vec![(Group::Authored, rows.to_vec())];
    sort(&mut groups, by, false, Involvement::All, |entry| entry.size() > 0);
    numbers(&groups).remove(0).1
}

#[test]
fn ready_puts_small_finished_work_first_and_conflicts_last() {
    let passing = |entry: &mut Entry| entry.checks_state = Some(Checks::Passing);
    let rows = [
        row(1, |entry| entry.mergeability = Mergeability::Conflicting),
        row(2, |entry| entry.state = State::Merged),
        row(3, |_| {}),
        row(4, passing),
        row(5, |entry| {
            passing(entry);
            entry.additions = 80;
        }),
        row(6, |entry| {
            passing(entry);
            entry.additions = 5;
        }),
        row(7, |entry| {
            passing(entry);
            entry.review_decision = Some(Review::Approved);
        }),
    ];
    assert_eq!(sorted(Sort::Ready, &rows), [7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn blocked_leads_with_what_waits_for_the_author() {
    let rows = [
        row(1, |entry| entry.state = State::Closed),
        row(2, |entry| entry.is_draft = true),
        row(3, |entry| entry.checks_state = Some(Checks::Failing)),
        row(4, |entry| entry.review_decision = Some(Review::ChangesRequested)),
        row(5, |entry| entry.mergeability = Mergeability::Conflicting),
        row(6, |_| {}),
    ];
    assert_eq!(sorted(Sort::Blocked, &rows), [5, 4, 3, 2, 6, 1]);
}

#[test]
fn dates_and_sizes_leave_the_unknown_for_last() {
    let sized = |size| move |entry: &mut Entry| entry.additions = size;
    let rows = [row(1, sized(50)), row(2, sized(0)), row(3, sized(5))];
    assert_eq!(sorted(Sort::Largest, &rows), [1, 3, 2]);
    assert_eq!(sorted(Sort::Smallest, &rows), [3, 1, 2]);
    let rows = [row(1, |_| {}), row(2, |entry| entry.created = None), row(3, |_| {})];
    assert_eq!(sorted(Sort::Newest, &rows), [3, 1, 2]);
    assert_eq!(sorted(Sort::Oldest, &rows), [1, 3, 2]);
}
