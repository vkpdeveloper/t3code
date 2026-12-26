//! Threads in the Mac's own search, for users who asked for that.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{SpotlightItem, Tx};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::ui_state;
use t3_store::{Shell, ShellChanged, Store, Thread};

use crate::{MAC, SPOTLIGHT};

/// Everything of ours. Each machine's threads are in a part of it.
const DOMAIN: &str = "threads";

/// What Spotlight has of each machine.
#[derive(Default)]
struct Indexed(HashMap<EnvironmentId, u64>);

pub fn register(app: &mut App) {
    app.insert(Indexed::default());
    if MAC {
        app.on::<ShellChanged>(|app, _, ShellChanged(id)| {
            if app.get::<Store>().shell(id).is_none() {
                app.get_mut::<Indexed>().0.remove(id);
                // Queue deletion behind any pending writes, even for a previous launch's domain.
                report(rune::spotlight_replace_domain(domain(id), &[]));
            }
        });
    }
}

pub fn set(app: &mut App, on: bool) {
    ui_state::set(app, SPOTLIGHT, &on);
    app.get_mut::<Indexed>().0.clear();
    if on {
        update(app);
    } else if MAC {
        report(rune::spotlight_replace_domain(DOMAIN, &[]));
    }
}

/// Hands over the threads of machines where a title changed.
pub fn update(app: &mut App) {
    if !MAC || !crate::spotlight(app) {
        return;
    }
    let (store, indexed) = (app.get::<Store>(), &app.get::<Indexed>().0);
    let mut now = HashMap::new();
    for (environment, shell) in store.shells() {
        let before = indexed.get(environment).copied();
        if !shell.is_loaded() || shell.is_stale() {
            now.extend(before.map(|before| (environment.clone(), before)));
            continue;
        }
        let print = print(shell);
        if before != Some(print) {
            report(rune::spotlight_replace_domain(domain(environment), &items(environment, shell)));
        }
        now.insert(environment.clone(), print);
    }
    for gone in indexed.keys().filter(|known| !now.contains_key(*known)) {
        report(rune::spotlight_replace_domain(domain(gone), &[]));
    }
    app.get_mut::<Indexed>().0 = now;
}

fn report(result: Result<(), rune::SpotlightError>) {
    if let Err(error) = result {
        eprintln!("Spotlight: {error}");
    }
}

fn domain(environment: &str) -> String {
    format!("{DOMAIN}.{environment}")
}

fn found(shell: &Shell) -> impl Iterator<Item = (&Thread, &str)> {
    let threads = shell.threads().filter(|thread| {
        thread.is_listed() && !thread.is_archived() && !thread.title.trim().is_empty()
    });
    threads.map(|thread| {
        let project = shell.project(&thread.project_id);
        (&**thread, project.map_or("", |project| &*project.title))
    })
}

fn print(shell: &Shell) -> u64 {
    let mut print = DefaultHasher::new();
    for (thread, project) in found(shell) {
        (&*thread.id, &*thread.title, project).hash(&mut print);
    }
    print.finish()
}

fn items(environment: &str, shell: &Shell) -> Vec<SpotlightItem> {
    let item = |(thread, project): (&Thread, &str)| {
        SpotlightItem::new(format!("{environment}/{}", thread.id), &*thread.title)
            .description(project)
    };
    found(shell).map(item).collect()
}

pub fn open(app: &mut App, tx: &mut Tx, id: &str) {
    if let Some((environment, thread)) = id.split_once('/') {
        let thread = ThreadRef { environment: environment.into(), thread: thread.into() };
        t3_desktop::show_thread(app, tx, thread);
    }
}
