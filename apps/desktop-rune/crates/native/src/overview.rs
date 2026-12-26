//! The threads at work and those waiting for the user, on every machine, for the Dock and the
//! menu bar.

use std::time::Duration;

use t3_core::{App, ThreadRef};
use t3_prefs::LanguageChanged;
use t3_store::{ShellChanged, Store, Timestamp};

use crate::{MAC, dock, spotlight, tray};

/// Working threads change many times a second.
const CALM: Duration = Duration::from_millis(500);
const LONGEST_TITLE: usize = 48;

#[derive(Default)]
struct Due(bool);

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub thread: ThreadRef,
    pub title: String,
    at: Timestamp,
}

/// Newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overview {
    pub waiting: Vec<Row>,
    pub working: Vec<Row>,
}

pub fn register(app: &mut App) {
    app.insert(Due::default());
    if MAC {
        app.on::<ShellChanged>(|app, _, _| soon(app));
        app.on::<LanguageChanged>(|app, _, _| soon(app));
    }
}

fn soon(app: &mut App) {
    let Some(handle) = app.handle.clone() else { return };
    if std::mem::replace(&mut app.get_mut::<Due>().0, true) {
        return;
    }
    let _ = rune::task::spawn_after("threads-overview", CALM, move || {
        handle.update_if(|app: &mut App, _| {
            app.get_mut::<Due>().0 = false;
            refresh(app);
            false
        });
    });
}

pub fn refresh(app: &mut App) {
    if !MAC || !app.get::<crate::Started>().0 {
        return;
    }
    let overview = read(app.get::<Store>());
    dock::show(app, &overview);
    tray::update(app, overview);
    spotlight::update(app);
}

pub fn read(store: &Store) -> Overview {
    let now = Timestamp::now();
    let mut overview = Overview::default();
    for (environment, shell) in store.shells() {
        for thread in shell.threads() {
            let shown = thread.is_listed() && !thread.is_archived();
            if !shown || shell.is_snoozed(thread, now) {
                continue;
            }
            let status = shell.status(thread);
            let list = match status {
                _ if status.needs_user() => &mut overview.waiting,
                _ if status.is_busy() => &mut overview.working,
                _ => continue,
            };
            list.push(Row {
                thread: ThreadRef { environment: environment.clone(), thread: thread.id.clone() },
                title: short(&thread.title),
                at: thread.active_at(),
            });
        }
    }
    for list in [&mut overview.waiting, &mut overview.working] {
        list.sort_by_key(|row| std::cmp::Reverse(row.at));
    }
    overview
}

/// A title for a menu, which would grow as wide as the longest one.
fn short(title: &str) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.char_indices().nth(LONGEST_TITLE) {
        Some((at, _)) => format!("{}…", title[..at].trim_end()),
        None => title,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_thread_that_needs_the_user_comes_first() {
        let mut app = App::default();
        t3_store::register(&mut app);
        let shown = t3_store::fixtures::fill(&mut app);
        let overview = read(app.get::<Store>());
        assert!(overview.waiting.iter().any(|row| row.thread == shown.asking));
        assert!(overview.working.iter().any(|row| row.thread == shown.long));
        for list in [&overview.waiting, &overview.working] {
            assert!(list.is_sorted_by(|a, b| a.at >= b.at), "{list:?}");
        }
    }

    #[test]
    fn a_long_title_does_not_stretch_the_menu() {
        assert_eq!(short("Fix\n the  build"), "Fix the build");
        assert_eq!(short(&"é".repeat(60)), format!("{}…", "é".repeat(LONGEST_TITLE)));
    }
}
