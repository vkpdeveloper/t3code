//! The sidebar: the list of threads with its shelves, groups and project folders, moving along it,
//! selecting and dragging in it, and the pane it sits in. Also what opening a page means for the
//! store: `intent::Navigate` opens the thread it goes to, marks it visited and closes the last one.

mod actions;
mod drafts;
mod drag;
mod drop_files;
mod frame;
mod headings;
mod list;
mod menus;
mod navigate;
mod order;
mod select;
mod state;
mod view;

use rune::Tx;
use t3_core::intent::Navigate;
use t3_core::{App, Slot, ThreadRef};
use t3_prefs::client::ClientSettingsChanged;
use t3_sidebar_row::{Leaving, SelectThread, SelectionMenu};
use t3_store::ShellChanged;
use t3_thread_find::search::ThreadMenu;

use state::Sidebar;

pub fn register(app: &mut App) {
    let sidebar = Sidebar::load(app);
    app.insert(sidebar);
    app.insert(t3_sidebar_row::WatchWithBot(t3_bots::watch_item));
    app.fill(Slot::Sidebar, view::sidebar);
    app.on::<Navigate>(|app, tx, Navigate(route)| navigate::on_navigate(app, tx, route));
    app.on::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        state::on_shell_changed(app, tx, environment);
    });
    app.on::<ClientSettingsChanged>(|app, tx, _| {
        app.get_mut::<Sidebar>().touch();
        tx.animated();
    });
    app.on::<SelectThread>(|app, tx, it| {
        if it.range {
            select::extend(app, tx, &it.thread);
        } else {
            select::toggle(app, tx, &it.thread);
        }
    });
    app.on::<Leaving>(|app, tx, it| actions::on_leaving(app, tx, &it.0));
    app.on::<t3_sidebar_row::ThreadChange>(actions::offer_undo);
    app.on::<SelectionMenu>(|app, tx, it| menus::open_selection(app, tx, it.point));
    t3_sidebar_chrome::provide_results(app, |app| {
        view::found(app).threads.iter().map(|found| found.thread.clone()).collect()
    });
    app.on::<ThreadMenu>(|app, tx, it| t3_sidebar_row::open_menu(app, tx, &it.thread, it.point));
    app.command("thread.previous", |app, tx| navigate::move_by(app, tx, false));
    app.command("thread.next", |app, tx| navigate::move_by(app, tx, true));
    app.command("thread.jump.1", |app, tx| navigate::jump(app, tx, 0));
    app.command("thread.jump.2", |app, tx| navigate::jump(app, tx, 1));
    app.command("thread.jump.3", |app, tx| navigate::jump(app, tx, 2));
    app.command("thread.jump.4", |app, tx| navigate::jump(app, tx, 3));
    app.command("thread.jump.5", |app, tx| navigate::jump(app, tx, 4));
    app.command("thread.jump.6", |app, tx| navigate::jump(app, tx, 5));
    app.command("thread.jump.7", |app, tx| navigate::jump(app, tx, 6));
    app.command("thread.jump.8", |app, tx| navigate::jump(app, tx, 7));
    app.command("thread.jump.9", |app, tx| navigate::jump(app, tx, 8));
}

/// The threads with a visible row, top to bottom.
pub fn listed_threads(app: &App) -> Vec<ThreadRef> {
    state::list(app).threads().cloned().collect()
}

/// The threads picked for a bulk action, in list order. Empty unless some are.
pub fn selected_threads(app: &App) -> Vec<ThreadRef> {
    select::selected(app)
}

/// Settles threads. When the open one is among them, the next one in the list opens.
pub fn settle(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    actions::settle(app, tx, threads);
}
