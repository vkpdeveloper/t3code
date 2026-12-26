//! Threads in windows of their own. A pop-out draws the same app as the main window, on one thread
//! and without the sidebar; what the two keep apart is in [`t3_core::App::insert_per_window`].

use std::collections::HashMap;

use rune::{El, SharedWindowSpec, Tx, WindowHandle, col, el, row};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef, View, WindowKey};
use t3_prefs::{client, keys, t};
use t3_store::{ShellChanged, Store, Timestamp, quiet, visit};
use t3_ui::{Button, ButtonKind, ButtonSize, Empty, Icon, MenuItem, Toast, toast};

const COMMAND: &str = "thread.popout";
const SIZE: (f32, f32) = (1080.0, 800.0);
const MIN_SIZE: (f32, f32) = (840.0, 620.0);
/// As tall as the header the thread has when it is here.
const TOP: f32 = 52.0;

struct Popouts {
    view: View,
    open: HashMap<WindowKey, WindowHandle>,
    /// A window that is closing keeps its name for a moment, so each gets a new one.
    opened: u64,
}

/// The finished run each window last marked its thread visited for.
#[derive(Default)]
struct Visited(Option<Timestamp>);

/// `view` draws a whole window, for the page the app says it is on.
pub fn register(app: &mut App, view: View) {
    app.insert(Popouts { view, open: HashMap::new(), opened: 0 });
    app.insert_per_window::<Visited>();
    app.command(COMMAND, |app, tx| {
        let Route::Thread(thread) = app.route.clone() else { return };
        if app.window().is_some() {
            close(app, &thread);
            // From here, going to a thread without a window of its own is a trip to the main one.
            app.emit(tx, Navigate(Route::Thread(thread)));
        } else if can_pop_out(app, &thread) {
            open(app, tx, &thread);
        }
    });
    keys::only_when(app, COMMAND, |app, tx| {
        let Route::Thread(thread) = &app.route else { return false };
        !tx.key_repeat() && can_pop_out(app, thread)
    });
    app.on_per_window::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        follow(app, tx, environment);
    });
}

/// Gives each window its own turn with the state they share.
pub fn configure(app: rune::App<App>) -> rune::App<App> {
    app.turn_scope_with_key(App::enter_window, App::leave_window)
}

pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    app.window_of(&Route::Thread(thread.clone())).is_some()
}

/// The setting is off by default. Turning it off leaves a way back for windows already open.
pub fn can_pop_out(app: &App, thread: &ThreadRef) -> bool {
    client::settings(app).thread_popout_windows_enabled || is_open(app, thread)
}

/// Moves the thread to its own window, or back.
pub fn menu_item(app: &App, thread: &ThreadRef) -> Option<MenuItem> {
    if !can_pop_out(app, thread) {
        return None;
    }
    let target = thread.clone();
    let item = if is_open(app, thread) {
        MenuItem::new(t(app, "Return to main window", &[]))
            .icon(Icon::SquareArrowDownLeft)
            .on_select(move |app, _| close(app, &target))
    } else {
        MenuItem::new(t(app, "Pop out into window", &[]))
            .icon(Icon::SquareArrowOutUpRight)
            .on_select(move |app, tx| open(app, tx, &target))
    };
    // The shortcut acts on the thread this window shows, so only that one's menu names it.
    let shown = matches!(&app.route, Route::Thread(shown) if shown == thread);
    Some(match keys::label(app, COMMAND).filter(|_| shown) {
        Some(keys) => item.shortcut(keys),
        None => item,
    })
}

/// Opens the thread's window, or brings the one it has to the front.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let route = Route::Thread(thread.clone());
    if let Some(window) = app.window_of(&route) {
        return tx.focus_window(&**window);
    }
    let popouts = app.get_mut::<Popouts>();
    popouts.opened += 1;
    let (view, key) = (popouts.view, format!("thread-{}", popouts.opened));
    let title = title(app, thread);
    let spec = SharedWindowSpec::new(key.clone(), title, SIZE, view)
        .min_size(MIN_SIZE)
        .on_ime(t3_terminal::on_ime)
        .poll(|app: &mut App, _, tx: &mut Tx| app.catch_up(tx))
        .on_close(|app: &mut App, tx: &mut Tx| {
            if let Some(key) = tx.window_key().map(str::to_owned) {
                closed(app, tx, &key);
            }
        })
        .on_open_failed(|app: &mut App, error: &str, tx: &mut Tx| {
            let failed = app.get::<Popouts>().open.iter().filter(|(_, it)| it.is_closed());
            for key in failed.map(|(key, _)| key.clone()).collect::<Vec<_>>() {
                closed(app, tx, &key);
            }
            app.within(None, |app| {
                let title = t(app, "Could not open the thread window", &[]);
                toast(app, tx, Toast::error(title).description(error));
            });
        });
    let key = WindowKey::from(key);
    app.add_window(tx, key.clone(), route);
    let completed = app.get::<Store>().thread(thread).and_then(|it| it.latest_run_completed_at);
    app.within(Some(&key), |app| app.get_mut::<Visited>().0 = completed);
    let window = tx.open_shared_window(t3_desktop::configure_window(spec));
    app.get_mut::<Popouts>().open.insert(key, window);
}

/// Closes the thread's window, which gives the thread back to the main one.
pub fn close(app: &App, thread: &ThreadRef) {
    let key = app.window_of(&Route::Thread(thread.clone()));
    if let Some(window) = key.and_then(|key| app.get::<Popouts>().open.get(key)) {
        window.close();
    }
}

fn closed(app: &mut App, tx: &mut Tx, key: &str) {
    app.get_mut::<Popouts>().open.remove(key);
    app.remove_window(tx, key);
}

fn title(app: &App, thread: &ThreadRef) -> String {
    let title = app.get::<Store>().thread(thread).map(|it| it.title.trim());
    title.filter(|title| !title.is_empty()).unwrap_or("T3 Code").to_owned()
}

/// Keeps a pop-out's name and its thread's visits up to date, and closes it when its thread is
/// deleted or archived.
fn follow(app: &mut App, tx: &mut Tx, environment: &str) {
    let (Some(key), Route::Thread(thread)) = (app.window().cloned(), app.route.clone()) else {
        return;
    };
    let store = app.get::<Store>();
    if &*thread.environment != environment
        || !store.shell(environment).is_some_and(|shell| shell.is_loaded())
    {
        return;
    }
    let Some(shell) = store.thread(&thread) else { return close(app, &thread) };
    let (completed, unread) = (shell.latest_run_completed_at, shell.is_unread());
    let visited = std::mem::replace(&mut app.get_mut::<Visited>().0, completed);
    // Marking it unread by hand finishes no run, so that stays.
    if unread && visited != completed {
        visit(app, tx, &thread, false, None, quiet);
    }
    // News can also arrive in a turn of the main window, which has a name of its own.
    if tx.window_key() == Some(&*key) {
        tx.set_title(title(app, &thread));
    }
}

/// What the main window shows in place of a thread that has its own window.
pub fn elsewhere(app: &App) -> Option<El> {
    let Route::Thread(thread) = &app.route else { return None };
    if !app.is_elsewhere() {
        return None;
    }
    Some(placeholder(app, thread))
}

pub fn placeholder(app: &App, thread: &ThreadRef) -> El {
    let (back, show) = (thread.clone(), thread.clone());
    let state = Empty::new(t(app, "This thread is in its own window", &[]))
        .action(
            Button::new(t(app, "Bring back here", &[]))
                .key("popout-back")
                .kind(ButtonKind::Primary)
                .size(ButtonSize::Sm)
                .on_press(move |app, _| close(app, &back)),
        )
        .action(
            Button::new(t(app, "Show window", &[]))
                .key("popout-show")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| open(app, tx, &show)),
        );
    col()
        .key("popout-elsewhere")
        .w_full()
        .h_full()
        .child(row().w_full().h(TOP).window_drag())
        .child(el().w_full().grow(1.0).min_h(0.0).pb(TOP).child(state.build(app)))
}
