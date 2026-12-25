use super::*;
use crate::model::{Actor, Label};

fn groups(filters: &Filters) -> Vec<Vec<&str>> {
    filters.labels.iter().map(|group| group.iter().map(String::as_str).collect()).collect()
}

fn text(query: &str) -> String {
    parse(query).text
}

#[test]
fn quoted_values_stay_whole() {
    let parsed = parse(r#"label:"needs design" -label:wip Fix the parser"#);
    assert_eq!(parsed.text, "Fix the parser");
    assert_eq!(groups(&parsed.filters), [["needs design"]]);
    assert_eq!(parsed.filters.excluded_labels, ["wip"]);
    assert_eq!(text(r#""fix bug""#), "fix bug");
    assert_eq!(text(r#""" docs"#), "docs");
    assert_eq!(text(r#"role="button""#), r#"role="button""#);
    assert_eq!(text(r#"label:ui "say \"hi\"" now"#), r#"say "hi" now"#);
    // An unclosed quote is skipped, not swallowed with the rest of the line.
    assert_eq!(text(r#"fix "the parser"#), "fix the parser");
}

#[test]
fn scalar_qualifiers_read_githubs_spelling() {
    let filters =
        parse("author:octocat DRAFT:false review:changes_requested status:failure").filters;
    assert_eq!(filters.author.as_deref(), Some("octocat"));
    assert_eq!(filters.draft, Some(Draft::Hide));
    assert_eq!(filters.review, Some(Review::ChangesRequested));
    assert_eq!(filters.checks, Some(Checks::Failing));
    assert_eq!(parse("-draft:true").filters.draft, Some(Draft::Hide));
    assert_eq!(parse("draft:false is:draft").filters.draft, Some(Draft::Only));
    let author = |query| parse(query).filters.author;
    assert_eq!(author("author:@octocat").as_deref(), Some("octocat"));
    assert_eq!(author("author:@me").as_deref(), Some("@me"));
    assert_eq!(author("author:@octocat author:OctoCat").as_deref(), Some("octocat"));
    assert!(parse("author:a author:b").filters.author_conflict);
}

#[test]
fn pasted_github_queries_keep_their_results() {
    let pasted = parse("is:pr state:open repo:org/repo sort:updated-desc -base:main type:pr fix");
    assert_eq!(pasted, Parsed { text: "fix".into(), filters: Filters::default() });
    let mixed = parse("assignee:@me area:web -area:mobile label:milestone:v1 size:S,M fix");
    assert_eq!(mixed.text, "fix");
    assert_eq!(
        groups(&mixed.filters),
        [vec!["area:web"], vec!["milestone:v1"], vec!["size:S", "size:M"]]
    );
    assert_eq!(mixed.filters.excluded_labels, ["area:mobile"]);
}

#[test]
fn links_and_paths_are_text() {
    for plain in ["https://example.com/acme/atlas/pull/1", r"C:\Users\test\report.md"] {
        assert_eq!(parse(plain), Parsed { text: plain.into(), filters: Filters::default() });
    }
}

#[test]
fn menu_changes_replace_the_typed_qualifier() {
    let by = |login: &str| Filters { author: Some(login.into()), ..Filters::default() };
    let none = Filters::default();
    assert_eq!(change("author:alice fix", &none, by("bob"), false), ("fix".into(), by("bob")));
    let passing = Filters { checks: Some(Checks::Passing), ..by("me") };
    let (query, filters) = change("author:@me fix", &none, passing, false);
    assert_eq!((query.as_str(), filters.author), ("author:@me fix", None));
    assert_eq!(filters.checks, Some(Checks::Passing));

    let both = "author:alice author:bob fix";
    assert_eq!(change(both, &by("me"), by("me"), false), ("fix".into(), by("me")));
    assert_eq!(change(both, &by("me"), none.clone(), false), (both.into(), by("me")));
    assert_eq!(change(both, &by("me"), none.clone(), true), ("fix".into(), none));
}

#[test]
fn typed_outranks_the_menu_and_labels_add_up() {
    let menu = Filters {
        labels: vec![vec!["docs".into()]],
        excluded_labels: vec!["wip".into()],
        author: Some("bob".into()),
        ..Filters::default()
    };
    let both = combine(&menu, &parse("label:bug -label:stale author:alice label:DOCS").filters);
    assert_eq!(groups(&both), [["docs"], ["bug"]]);
    assert_eq!(both.excluded_labels, ["wip", "stale"]);
    assert_eq!(both.author.as_deref(), Some("alice"));
    assert_eq!(combine(&menu, &parse("author:a author:b").filters).author, None);
    assert_eq!(shown(&parse("author:ME").filters, &menu).author.as_deref(), Some("me"));
}

fn entry() -> Entry {
    Entry {
        number: 42,
        title: "Résumé uploads stall on large files".into(),
        repository: "acme/atlas".into(),
        head_branch: "fix/upload-stall".into(),
        author: Some(Actor { login: "Octocat".into(), ..Actor::default() }),
        labels: vec![Label { name: "Area:Web".into(), color: None }],
        ..Entry::default()
    }
}

#[test]
fn rows_are_checked_against_every_filter() {
    let fits = |query: &str| fits(&entry(), &parse(query).filters, Some("octocat"));
    assert!(fits("author:@me label:area:web review:none draft:false"));
    // Checks the host did not send cannot rule a row out.
    assert!(fits("checks:failing"));
    for wrong in ["author:bob", "label:bug", "-label:area:web", "review:approved", "is:draft"] {
        assert!(!fits(wrong), "{wrong}");
    }
}

#[test]
fn text_matches_all_terms_and_ranks_by_where() {
    assert!(matches(&entry(), "resume atlas"));
    assert!(!matches(&entry(), "resume billing"));
    let score = |text| score(&entry(), text);
    assert_eq!(score("#42"), 100);
    assert_eq!(score("uploads stall"), 80);
    assert_eq!(score("stall resume"), 70);
    assert_eq!(score("fix/upload"), 60);
    assert_eq!(score("octocat"), 50);
    assert_eq!(score("acme"), 40);
    assert_eq!(score("stall billing"), 30);
    assert_eq!(score("billing"), 10);
}
