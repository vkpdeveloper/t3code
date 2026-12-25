//! Every kind of row over the fixtures. `SCENE=folders` or `SCENE=folder-lines` shows the project
//! folder looks, `SCENE=layout` a custom row layout.

use std::collections::BTreeMap;
use std::rc::Rc;

use rune::{Cx, El, ScrollSpec, Tx, col, el, row};
use t3_core::{App, Route, ThreadRef, demo, intent};
use t3_prefs::client;
use t3_sidebar_row::*;
use t3_store::Store;

fn main() {
    demo::run("Sidebar rows", (900.0, 1100.0), setup, view);
}

struct Closed(bool);

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("sidebar-row-scene-{}", std::process::id()));
    t3_ui::register(app);
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_sidebar_row::register(app);
    t3_store::fixtures::fill(app);
    let scene = scene();
    client::update(app, &mut Tx::default(), |settings| {
        settings.boring_sidebar_enabled = scene.starts_with("folder");
        settings.boring_sidebar_multiline_rows = scene == "folder-lines";
        if scene == "layout" {
            settings.sidebar_row_layout = layout();
        }
    });
    app.insert(Closed(false));
    app.on_key = Some(t3_prefs::keys::on_key);
    app.route = Route::Thread(thread("asking"));
    app.on::<intent::Navigate>(|app, _, to| app.route = to.0.clone());
}

fn thread(id: &str) -> ThreadRef {
    ThreadRef { environment: "fixtures".into(), thread: id.into() }
}

fn scene() -> String {
    std::env::var("SCENE").unwrap_or_default()
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let folder = scene().starts_with("folder");
    let place = if folder { Place::Folder { foreign: false } } else { Place::List };
    let shown = |id: &str, place| {
        let thread = thread(id);
        let selected = app.route == Route::Thread(thread.clone());
        lazy_row(app, &thread, RowLook { selected, marked: id == "failed", place })
    };
    let ids = [
        "long",
        "asking",
        "question",
        "unread",
        "failed",
        "limited",
        "background",
        "agent",
        "fork",
        "preparing",
        "waiting",
        "woke",
        "plan",
        "issue",
        "new",
        "snoozed",
        "settled",
    ];
    let mut rows = col().w_full().px(8.0).py(8.0);
    if !folder {
        let open = !app.get::<Closed>().0;
        let threads = vec![thread("merged"), thread("grouped")];
        let member = app.get::<Store>().thread(&threads[0]).expect("a fixture");
        let heading = GroupHeading {
            group: member.group.clone().expect("a group"),
            section: Section::Active,
            threads,
            partial: false,
            open,
            active: false,
            on_toggle: Rc::new(|app, tx| {
                app.get_mut::<Closed>().0 ^= true;
                tx.animated();
            }),
            new_thread: None,
        };
        rows = rows.child(group_row(app, &heading));
        if open {
            rows = rows
                .child(shown("merged", Place::Group { last: false, active: false }))
                .child(shown("grouped", Place::Group { last: true, active: false }));
        }
    }
    let rows = rows.children(ids.map(|id| shown(id, place)));
    let list = col().w(280.0).h_full().min_h(0.0).scroll(ScrollSpec::default()).child(rows);
    let edge = el().w(1.0).h_full().fill(app.colors.hairline);
    row().w_full().h_full().child(list).child(edge)
}

fn layout() -> BTreeMap<String, Vec<String>> {
    let line = |name: &str, items: &[&str]| {
        (name.to_owned(), items.iter().map(ToString::to_string).collect())
    };
    BTreeMap::from([
        line("top", &["projectIcon", "title:wrap", "time"]),
        line("middle", &["branch", "spacer", "pullRequest", "agents"]),
        line("bottom", &["projectName", "spacer", "issues", "subagents"]),
    ])
}
