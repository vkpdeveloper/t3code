//! "Sidebar thread rows": the dialog that arranges what each row of the sidebar shows, and the
//! layout an agent can set on a server.

mod editor;
pub mod model;

use rune::{El, Tx};
use t3_core::App;
use t3_prefs::client;
use t3_prefs::{server, t};
use t3_store::Timestamp;
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, SettingsRow, close, open};

use model::Layout;

const DIALOG: &str = "sidebar-row-layout-dialog";

pub(crate) fn register(app: &mut App) {
    app.insert(editor::Editor::default());
    app.on::<server::ServerConfigChanged>(|app, tx, _| adopt(app, tx));
    app.on::<server::ServerSettingsChanged>(|app, tx, _| adopt(app, tx));
}

/// Takes the newest layout an agent set on a connected server since this device's last changed. It
/// is applied once, so later edits here win.
fn adopt(app: &mut App, tx: &mut Tx) {
    let mut newest = client::settings(app).sidebar_row_layout_set_at.clone();
    let mut layout = None;
    for environment in app.environments.keys() {
        let settings = server::settings(app, environment);
        if settings.default_sidebar_row_layout_set_at > newest {
            newest.clone_from(&settings.default_sidebar_row_layout_set_at);
            layout = Some(settings.default_sidebar_row_layout.clone());
        }
    }
    if let Some(layout) = layout {
        client::update(app, tx, |settings| {
            settings.sidebar_row_layout = layout;
            settings.sidebar_row_layout_set_at = newest;
        });
    }
}

fn current(app: &App) -> Layout {
    Layout::resolve(&client::settings(app).sidebar_row_layout)
}

fn save(app: &mut App, tx: &mut Tx, layout: &Layout) {
    let stored = layout.stored();
    client::update(app, tx, |settings| {
        settings.sidebar_row_layout = stored;
        // Never older than the last change, so a server whose clock runs ahead cannot undo this.
        let now = Timestamp::now().to_iso();
        if now > settings.sidebar_row_layout_set_at {
            settings.sidebar_row_layout_set_at = now;
        }
    });
}

fn reset(app: &mut App, tx: &mut Tx) {
    tx.animated();
    save(app, tx, &Layout::resolve(&Default::default()));
}

pub(crate) fn setting(app: &App) -> El {
    dialog(app);
    let customize = Button::new(t(app, "Customize", &[]))
        .key("sidebar-row-layout-button")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| open(app, tx, DIALOG))
        .build(app)
        .w(crate::interface::SELECT_WIDTH);
    let row = SettingsRow::new("sidebar-row-layout", t(app, "Sidebar thread rows", &[]))
        .description(t(app, "Choose what sidebar thread cards show, and where.", &[]))
        .control(customize);
    let row = if current(app).is_default() { row } else { row.on_reset(reset) };
    row.build(app)
}

/// Opens the dialog from anywhere.
pub fn open_editor(app: &mut App, tx: &mut Tx) {
    open(app, tx, DIALOG);
}

fn dialog(app: &App) {
    let layout = current(app);
    let reset = Button::new(t(app, "Reset", &[]))
        .key("row-layout-reset")
        .ghost()
        .disabled(layout.is_default())
        .on_press(|app, tx| {
            reset(app, tx);
            // Reset turns itself off, which would drop focus out of the dialog.
            tx.focus("row-layout-done", false);
        });
    let done = Button::new(t(app, "Done", &[]))
        .key("row-layout-done")
        .primary()
        .on_press(|app, tx| close(app, tx, DIALOG));
    Dialog::new(DIALOG, t(app, "Sidebar thread rows", &[]))
        .description(t(app, "Choose what each thread row shows, and where.", &[]))
        .width(768.0)
        .action(reset)
        .action(done)
        .build(app, |dialog| dialog.child(editor::view(app, &layout)));
}
