//! The iOS and Android device panel.

pub mod codec;
mod decode;
mod keys;
mod list;
mod live;
mod model;
mod net;
mod notices;
mod protocol;
mod rail;
mod record;
mod setup;
mod state;
mod stream;
mod tools;
mod workspace;

use rune::{Cx, El, Tx, col, el};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Button, Empty, Icon};

pub fn register(app: &mut App) {
    state::register(app);
}

pub fn active_name<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a str> {
    app.try_get::<state::Devices>()?;
    Some(&state::active(app, thread)?.name)
}

pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let key = format!("devices-{}-{}", thread.environment, thread.thread);
    let (shown, hidden) = (thread.clone(), thread.clone());
    let root = col()
        .key(key.clone())
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| state::shown(app, tx, &shown))
        .on_unmount(move |app: &mut App, tx: &mut Tx| state::hidden(app, tx, &hidden));
    let width = cx.layout_with(&key, |rect| rect[2]).unwrap_or(480.0);
    let Some(environment) = state::environment(app, &thread.environment) else { return root };
    if environment.needs_setup() {
        setup::dialog(app, &thread.environment, environment);
        let set_up = Button::new(t(app, "Set up devices", &[]))
            .key("device-set-up")
            .on_press(|app, tx| t3_ui::open(app, tx, state::SETUP));
        let title = t(app, "Devices", &[]);
        return root
            .child(Empty::new(title).icon(Icon::Smartphone).compact().action(set_up).build(app));
    }
    if !app.environments.contains_key(&thread.environment) && !environment.loaded {
        let message = t(app, "This environment is not connected.", &[]);
        return root.child(Empty::new(message).icon(Icon::Smartphone).compact().build(app));
    }
    let active = state::active(app, thread);
    let loading = list::loading(app, thread, environment).filter(|_| active.is_none());
    let notices = notices::view(app, thread, environment, active.is_some());
    let is_loading = loading.is_some();
    let body = match (active, loading) {
        (Some(device), _) => workspace::view(app, cx, thread, device, width),
        (None, Some(loading)) => loading,
        (None, None) => list::view(app, thread, environment),
    };
    let body = el().w_full().grow(1.0).min_h(0.0).shrink().child(body.w_full().h_full());
    if is_loading {
        // Over the loading view, so a notice does not push it around.
        root.child(body).child(notices.absolute(0.0, 0.0))
    } else {
        root.child(notices).child(body)
    }
}
