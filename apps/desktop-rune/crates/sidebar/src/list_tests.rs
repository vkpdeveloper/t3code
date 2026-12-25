use t3_store::ThreadGroup;

use super::*;
use crate::drag::place_at;

fn id(name: &str) -> ThreadRef {
    ThreadRef { environment: "home".into(), thread: name.into() }
}

fn entry(name: &str, created: i64, change: impl FnOnce(&mut Thread)) -> Entry {
    let mut shell = Thread { id: name.into(), project_id: "app".into(), ..Thread::default() };
    shell.created_at = Timestamp(created);
    change(&mut shell);
    let shell = Arc::new(shell);
    Entry { thread: id(name), shell, working: false, snoozed: false, returned: None }
}

fn settled(name: &str, at: i64) -> Entry {
    entry(name, 0, |thread| {
        thread.settled_override = Some("settled".into());
        thread.settled_at = Some(Timestamp(at));
    })
}

fn pinned(name: &str, key: Option<&str>) -> Entry {
    entry(name, 0, |thread| {
        thread.pinned_at = Some(Timestamp(1));
        thread.pin_order_key = key.map(Into::into);
    })
}

fn in_group(name: &str, created: i64, group: &str) -> Entry {
    entry(name, created, |thread| {
        thread.group = Some(ThreadGroup { id: group.into(), name: group.into(), icon: None });
    })
}

#[derive(Default)]
struct Setup {
    toggled: HashSet<String>,
    expanded: HashSet<String>,
    folders: Option<Vec<FolderInput>>,
    open: Option<ThreadRef>,
    drag: Option<(Lift, Option<Place>)>,
}

impl Setup {
    fn toggled(keys: &[String]) -> Self {
        Self { toggled: keys.iter().cloned().collect(), ..Self::default() }
    }

    fn list(self, entries: Vec<Entry>) -> List {
        arrange(Input {
            entries,
            working_shelf: true,
            folders: self.folders,
            toggled: &self.toggled,
            expanded: &self.expanded,
            settled_shown: SETTLED_FIRST,
            open_thread: self.open.as_ref(),
            drag: self.drag.as_ref().map(|(lift, place)| (lift, place.as_ref())),
        })
    }
}

fn keys(list: &List) -> Vec<&str> {
    list.rows.iter().map(|row| row.key.trim_start_matches("home:")).collect()
}

#[test]
fn sections_come_in_order_with_the_newest_active_thread_first() {
    let mut working = entry("busy", 5, |_| {});
    working.working = true;
    let entries = vec![
        settled("done", 9),
        entry("old", 1, |_| {}),
        working,
        entry("new", 2, |_| {}),
        pinned("unplaced", None),
        pinned("second", Some("n")),
        pinned("first", Some("g")),
    ];
    let expected = ["first", "second", "unplaced", "new", "old", "shelf:Working", "shelf:Settled"];
    assert_eq!(keys(&Setup::default().list(entries)), expected);
}

#[test]
fn a_closed_shelf_still_shows_the_open_thread() {
    let setup = Setup { open: Some(id("b")), ..Setup::default() };
    let list = setup.list(vec![settled("a", 2), settled("b", 1)]);
    assert_eq!(keys(&list), ["shelf:Settled", "settled:home:b"]);
    assert!(list.is_all_settled());
}

#[test]
fn an_open_settled_shelf_shows_a_page_and_the_open_thread_beyond_it() {
    let entries: Vec<Entry> = (0..30).map(|n| settled(&format!("t{n}"), 100 - n)).collect();
    let setup = Setup { open: Some(id("t20")), ..Setup::toggled(&[shelf_key(Section::Settled)]) };
    let list = setup.list(entries);
    assert_eq!(list.rows.len(), 1 + SETTLED_FIRST + 1 + 1);
    assert_eq!(
        keys(&list)[SETTLED_FIRST..],
        ["settled:home:t9", "settled:home:t20", "more:Settled"]
    );
    assert!(matches!(list.rows.last().unwrap().kind, Kind::MoreSettled(20)));
}

#[test]
fn groups_gather_above_lone_threads_and_join_a_pinned_member() {
    let entries = vec![entry("lone", 9, |_| {}), in_group("a", 1, "g"), in_group("b", 2, "g")];
    let list = Setup::default().list(entries.clone());
    assert_eq!(keys(&list), ["group:Active:g", "a", "b", "lone"]);
    let folded = Setup::toggled(&["g".into()]).list(entries);
    assert_eq!(keys(&folded), ["group:Active:g", "lone"]);
    assert_eq!(folded.section(Section::Active).len(), 3);

    let mut pin = in_group("a", 1, "g");
    Arc::make_mut(&mut pin.shell).pinned_at = Some(Timestamp(1));
    let list = Setup::default().list(vec![in_group("b", 2, "g"), pin]);
    assert_eq!(keys(&list), ["group:Pinned:g", "a", "b"]);
}

#[test]
fn a_folder_previews_its_latest_threads() {
    let folder = |key: &str, project: &str, keep_empty| FolderInput {
        key: key.into(),
        label: key.into(),
        pinned: false,
        projects: HashSet::from([("home".into(), project.into())]),
        keep_empty,
    };
    let folders = || Some(vec![folder("app", "app", false), folder("x", "x", false)]);
    let entries: Vec<Entry> = (0..8).map(|n| entry(&format!("t{n}"), n, |_| {})).collect();
    let list = Setup { folders: folders(), ..Setup::default() }.list(entries.clone());
    assert_eq!(keys(&list), ["folder:app", "t7", "t6", "t5", "t4", "t3", "t2", "more:app"]);
    let expanded = HashSet::from(["app".to_string()]);
    let list = Setup { folders: folders(), expanded, ..Setup::default() }.list(entries);
    assert_eq!(list.rows.len(), 10);
}

fn lift(name: &str, from: Section) -> Lift {
    Lift { threads: vec![id(name)], group: None, from }
}

#[test]
fn a_dragged_thread_shows_where_it_would_land() {
    let entries = || vec![pinned("p", Some("n")), entry("a", 3, |_| {}), entry("b", 2, |_| {})];
    let rest = Setup::default().list(entries());
    let lift = lift("b", Section::Active);
    let place = place_at(&rest, &lift, "home:p", false).unwrap();
    assert_eq!(place.beside, Some((id("p"), false)));
    let list = Setup { drag: Some((lift, Some(place))), ..Setup::default() }.list(entries());
    let expected = ["marker:Pinned", "b", "p", "marker:Active", "a", "marker:Settled"];
    assert_eq!(keys(&list), expected);
}

#[test]
fn drops_that_would_not_stay_are_refused() {
    let entries = vec![entry("a", 3, |_| {}), in_group("g1", 2, "g"), pinned("p", Some("n"))];
    let list = Setup::default().list(entries);
    let at_work = lift("w", Section::Working);
    assert_eq!(place_at(&list, &at_work, "home:a", true), None);
    assert!(place_at(&list, &at_work, "home:p", true).is_some());

    let group = Lift { threads: vec![id("g1")], group: Some("g".into()), from: Section::Active };
    assert_eq!(place_at(&list, &group, "home:p", true), None);
    assert!(place_at(&list, &group, "home:a", true).is_some());

    // The lower half of an open group's heading joins the group.
    let joined = place_at(&list, &lift("a", Section::Active), "group:Active:g", true).unwrap();
    assert_eq!(joined.group.as_deref(), Some("g"));
}
