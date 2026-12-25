//! Points a saved environment at another address, for a server that moved.

use rune::{TextEdit, Tx, col};
use t3_backend::ConnectionInfo;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, Dialog};

use super::{Connections, field, problem, state};

const DIALOG: &str = "change-address";

#[derive(Default)]
pub struct Edit {
    id: String,
    address: TextEdit,
    busy: bool,
    problem: Option<String>,
}

pub fn open(app: &mut App, tx: &mut Tx, info: &ConnectionInfo) {
    state(app).address = Edit {
        id: info.id.to_string(),
        address: TextEdit::new(info.address.as_deref().unwrap_or_default()),
        ..Edit::default()
    };
    t3_ui::open(app, tx, DIALOG);
}

pub fn dialog(app: &App) {
    let edit = &app.get::<Connections>().address;
    let title = t(app, "Change address", &[]);
    Dialog::new(DIALOG, title).width(448.0).locked(edit.busy).build(app, |dialog| {
        let host = field(
            app,
            "address-host",
            "Host",
            "backend.example.com".to_owned(),
            &edit.address,
            edit.busy,
            |app| &mut state(app).address.address,
            save,
        );
        let save = Button::new(t(app, "Save", &[]))
            .key("address-save")
            .primary()
            .busy(edit.busy)
            .disabled(edit.address.text.trim().is_empty())
            .on_press(save);
        let body =
            col().w_full().gap(8.0).child(host).children(problem(app, edit.problem.as_ref()));
        dialog.child(body).cancel(t(app, "Cancel", &[])).action(save)
    });
}

fn save(app: &mut App, tx: &mut Tx) {
    let edit = &mut state(app).address;
    let (id, address) = (edit.id.clone(), edit.address.text.trim().to_owned());
    if edit.busy || address.is_empty() {
        return;
    }
    edit.busy = true;
    edit.problem = None;
    tx.animated();
    t3_backend::update_address(app, &id, &address, |app, tx, result| {
        let reason = result.err().map(|failure| failure.message.show(app));
        let edit = &mut state(app).address;
        edit.busy = false;
        edit.problem = reason;
        if edit.problem.is_none() {
            t3_ui::close(app, tx, DIALOG);
        }
        tx.animated();
    });
}
