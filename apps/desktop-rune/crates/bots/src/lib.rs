//! Bots: chat, details, dialogs, reactions, watches (not the desktop pets).

mod bubbles;
mod chat;
mod clock;
mod composer;
mod copy;
mod data;
mod details;
mod dialogs;
mod events;
mod files;
mod header;
mod list;
mod model;
pub mod notices;
mod ok_card;
mod page;
mod pet_jobs;
mod pets;
mod reactions;
mod reply;
mod rows;
mod rules;
mod started_by;
mod strip;

use std::collections::BTreeSet;

use rune::{El, Tx};
use t3_core::{App, EnvironmentId, Route, Slot, ThreadRef, intent};

pub use list::section as sidebar_section;
pub use started_by::{started_by_mark, started_by_tag};
pub use t3_pets::{portrait, sheet_png as sheet};

use data::BotRef;

pub fn register(app: &mut App) {
    data::register(app);
    app.insert(pets::Sheets::default());
    app.on::<intent::Navigate>(|app, tx, to| {
        data::navigated(app, tx, &to.0);
        if let Route::Thread(thread) = &to.0 {
            notices::opened(app, tx, thread);
        }
    });
    app.on::<t3_store::ShellChanged>(|app, tx, _| notices::review(app, tx));
    app.fill(Slot::Page("bots"), page::view);
    app.fill(Slot::Overlay("bots"), dialogs::draw);
}

/// Whether this thread is a bot's chat, which opens on the bots page.
pub fn is_bot_thread(app: &App, thread: &ThreadRef) -> bool {
    data::bot_of_thread(app, thread).is_some()
}

/// The bots' chats, which the bots section lists in place of the thread lists.
pub fn chat_threads(app: &App) -> BTreeSet<ThreadRef> {
    data::all(app).map(|(at, bot)| data::thread_of(&at, bot)).collect()
}

/// The bar above a bot's thread while it shows everything the bot did. `details` is the button for
/// the thread's details.
pub fn work_header(app: &App, thread: &ThreadRef, details: El) -> Option<El> {
    let at = data::bot_of_thread(app, thread)?;
    let bot = data::bot(app, &at)?;
    Some(header::bar(app, &at, bot, header::Shows::Work, details))
}

/// Shows a bot's chat on the bots page.
pub fn open(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, bot: &str) {
    list::go_to(app, tx, BotRef { environment: environment.clone(), bot: bot.into() });
}

/// Opens "New bot".
pub fn open_create(app: &mut App, tx: &mut Tx) {
    dialogs::create::open(app, tx);
}

/// Opens a bot's settings.
pub fn open_settings(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, bot: &str) {
    let at = BotRef { environment: environment.clone(), bot: bot.into() };
    dialogs::settings::open(app, tx, &at);
}

/// A bot's own chat is not watched. Scenes may run without bots.
pub fn watch_item(app: &App, thread: &ThreadRef) -> Option<t3_ui::MenuItem> {
    app.try_get::<data::Bots>()?;
    if is_bot_thread(app, thread) || data::all(app).next().is_none() {
        return None;
    }
    let thread = thread.clone();
    Some(
        t3_ui::MenuItem::new(t3_prefs::t(app, "Watch with a bot…", &[]))
            .icon(t3_ui::Icon::Eye)
            .on_select(move |app, tx| open_watch(app, tx, &thread)),
    )
}

/// Opens "Watch with a bot" for a thread.
pub fn open_watch(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    dialogs::watch::open(app, tx, thread, None);
}
