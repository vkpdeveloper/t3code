//! Opening the app when the user logs in. The system keeps the choice and is slow to ask, so what
//! it last said is held here.

use rune::{LoginItemStatus, Tx};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Toast, toast};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Login {
    /// Not asked yet, or not possible here.
    #[default]
    Unknown,
    Off,
    On,
    /// The user turned it off in the system's settings, where only they can turn it back on.
    Blocked,
}

impl From<LoginItemStatus> for Login {
    fn from(status: LoginItemStatus) -> Self {
        match status {
            LoginItemStatus::Enabled => Self::On,
            // A Mac says that nothing was found until the app has been registered once.
            LoginItemStatus::Disabled | LoginItemStatus::NotFound => Self::Off,
            LoginItemStatus::RequiresApproval => Self::Blocked,
            LoginItemStatus::Unsupported => Self::Unknown,
        }
    }
}

pub fn register(app: &mut App) {
    app.insert(Login::default());
}

pub fn login(app: &App) -> Login {
    app.try_get::<Login>().copied().unwrap_or_default()
}

/// Asks the system again. Settings show the answer once it is here.
pub fn look(app: &App) {
    if app.try_get::<Login>().is_none() {
        // A scene without this crate.
        return;
    }
    work(app, || Ok(rune::login_item_status()));
}

pub fn set(app: &mut App, tx: &mut Tx, on: bool) {
    *app.get_mut::<Login>() = if on { Login::On } else { Login::Off };
    tx.animated();
    work(app, move || rune::set_login_item(on).map_err(|error| error.to_string()));
}

fn work(app: &App, ask: impl FnOnce() -> Result<LoginItemStatus, String> + Send + 'static) {
    let Some(handle) = app.handle.clone() else { return };
    let _ = rune::task::spawn("login-item", move || {
        let answer = ask();
        let status = match &answer {
            Ok(status) => *status,
            Err(_) => rune::login_item_status(),
        };
        handle.update(move |app: &mut App, tx: &mut Tx| {
            *app.get_mut::<Login>() = status.into();
            if let Err(why) = answer {
                let title = t(app, "Setting not saved", &[]);
                toast(app, tx, Toast::error(title).description(why));
            }
        });
    });
}

/// The system's own list of what opens at login.
pub fn open_system_settings() {
    let _ = rune::task::spawn("login-item", || {
        let _ = rune::login_item::open_settings();
    });
}
