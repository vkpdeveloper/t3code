//! The bots page: the open chat and, where there is room, its bot's details.

use rune::{Cx, El, Transition, Tx, col, el, row};
use t3_core::App;
use t3_prefs::{server, t};
use t3_ui::{Button, Empty, busy, motion};

use crate::data::{self, bot, bots, state};
use crate::{chat, details, dialogs, header, pets, reactions};

/// Where the details fit beside the chat rather than over it.
const ROOM_FOR_DETAILS: f32 = 784.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let fits = |width: f32| width >= ROOM_FOR_DETAILS;
    let measured = cx.layout_with("bots-page", move |[_, _, width, _]: [f32; 4]| fits(width));
    let inline = measured.unwrap_or_else(|| fits(cx.window_width()));
    reactions::bar(app);
    let open = bots(app).chat.as_ref();
    let main = match open.and_then(|chat| Some((chat, bot(app, &chat.at)?))) {
        Some((open, bot)) => {
            let shown = details::is_open(app, inline);
            let chat = col()
                .key("chat")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(header::view(app, cx, &open.at, bot, shown))
                .child(chat::view(app, cx, open).key(format!("chat-{}", open.thread.thread)));
            let panel = shown.then(|| details::panel(app, &open.at, bot, inline));
            let area = row().key("open").grow(1.0).min_w(0.0).h_full().child(chat);
            area.children(panel)
        }
        None => nothing(app),
    };
    row()
        .key("bots-page")
        .w_full()
        .h_full()
        .clip_x()
        .on_mount(|app: &mut App, tx: &mut Tx| {
            state(app).on_page = true;
            data::sync_chat(app, tx);
        })
        .child(main)
}

/// Before there is a chat: the servers have not answered, or there are no bots.
fn nothing(app: &App) -> El {
    let middle = el().key("nothing").grow(1.0).min_w(0.0).h_full().center().items_center();
    let bots = bots(app);
    let waiting = bots.machines.is_empty()
        && !app
            .environments
            .keys()
            .any(|it| server::is_loaded(app, it) && !server::settings(app, it).bots_enabled);
    if waiting || data::all(app).next().is_some() {
        return middle;
    }
    if let Some(why) = bots.machines.values().find_map(|machine| machine.error.as_ref()) {
        let title = t(app, "Could not load bots", &[]);
        return middle.child(Empty::new(title).description(why.clone()).build(app));
    }
    if bots.machines.values().any(|machine| machine.bots.is_none()) {
        // Fading out, it would lie over the chat that arrived.
        return middle.child(busy(app, t(app, "Loading", &[]))).transition(Transition::none());
    }
    let make = Button::new(t(app, "New bot", &[]))
        .key("make")
        .primary()
        .on_press(|app: &mut App, tx: &mut Tx| dialogs::create::open(app, tx));
    let empty = Empty::new(t(app, "Make your first bot", &[])).action(make).build(app).grow(0.0);
    let environment = bots.machines.keys().next().map_or("", |it| &**it);
    let pet = pets::avatar(app, environment, "dog", "idle", 64.0);
    middle.child(col().items_center().child(pet).child(empty).transition(motion::rise()))
}
