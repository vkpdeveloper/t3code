//! Who is signed in to T3 Connect, and the worker threads that act for them.

use std::sync::Arc;

use rune::credentials::Credentials;
use rune::{ImageLimits, Pixels, Tx};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Toast, toast};

use crate::clerk::Account;
use crate::config::Config;
use crate::failure::Failure;
use crate::http::origin;
use crate::relay::Client;
use crate::vault::Vault;

/// Twice the largest size the picture is drawn at.
const PICTURE_PX: u32 = 128;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Reading the sign-in of an earlier run.
    Loading,
    /// There is a saved sign-in, but T3 Connect could not be reached to check it.
    LoadFailed(Failure),
    SignedOut,
    SignedIn(Account),
}

/// Somebody signed in or out. Read [`account`] for who it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountChanged {
    /// The person just signed in, rather than an earlier sign-in being read back.
    pub fresh: bool,
}

struct Cloud {
    client: Option<Arc<Client>>,
    status: Status,
    picture: Option<Pixels>,
    /// Goes up when the account changes, so answers for the previous one are dropped.
    epoch: u64,
}

pub fn register(app: &mut App, config: Option<Config>, store: Credentials) {
    let client = config.map(|config| {
        let host = config.clerk.split("://").last().unwrap_or_default().to_owned();
        Arc::new(Client::new(config, Vault::new(store, &host)))
    });
    let status = if client.is_some() { Status::Loading } else { Status::SignedOut };
    app.insert(Cloud { client, status, picture: None, epoch: 0 });
    restore(app);
}

/// Whether this build knows a T3 Connect to sign in to.
pub fn is_configured(app: &App) -> bool {
    app.try_get::<Cloud>().is_some_and(|cloud| cloud.client.is_some())
}

pub fn status(app: &App) -> &Status {
    app.try_get::<Cloud>().map_or(&Status::SignedOut, |cloud| &cloud.status)
}

pub fn account(app: &App) -> Option<&Account> {
    match status(app) {
        Status::SignedIn(account) => Some(account),
        _ => None,
    }
}

pub fn picture(app: &App) -> Option<&Pixels> {
    app.try_get::<Cloud>()?.picture.as_ref()
}

pub(crate) fn client(app: &App) -> Option<Arc<Client>> {
    app.get::<Cloud>().client.clone()
}

/// Runs `run` on its own thread and `done` back on the UI thread, unless the account changed in
/// between.
pub(crate) fn work<T: Send + 'static>(
    app: &App,
    run: impl FnOnce(&Arc<Client>) -> T + Send + 'static,
    done: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let cloud = app.get::<Cloud>();
    let (Some(client), Some(handle)) = (cloud.client.clone(), app.handle.clone()) else {
        return;
    };
    let epoch = cloud.epoch;
    // The only failure is a machine that cannot start one more thread.
    let _ = std::thread::Builder::new().name("t3-cloud".into()).spawn(move || {
        let result = run(&client);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if app.get::<Cloud>().epoch == epoch {
                done(app, tx, result);
            }
        });
    });
}

fn restore(app: &App) {
    work(
        app,
        |client| client.clerk.restore(),
        |app, tx, result| match result {
            Ok(Some(account)) => enter(app, tx, account, false),
            Ok(None) => set(app, tx, Status::SignedOut, false),
            Err(failure) if failure.kind == crate::failure::Kind::SignedOut => {
                set(app, tx, Status::SignedOut, false);
            }
            Err(failure) => app.get_mut::<Cloud>().status = Status::LoadFailed(failure),
        },
    );
}

/// Tries the saved sign-in again after [`Status::LoadFailed`].
pub fn retry(app: &mut App, _: &mut Tx) {
    if matches!(status(app), Status::LoadFailed(_)) {
        app.get_mut::<Cloud>().status = Status::Loading;
        restore(app);
    }
}

pub(crate) fn enter(app: &mut App, tx: &mut Tx, account: Account, fresh: bool) {
    let picture = account.picture_url.clone().filter(|url| origin(url).is_some());
    if let Some(client) = client(app) {
        client.use_session(Some(account.session.clone()));
        if fresh && !client.clerk.is_saved() {
            let warning = Toast::warning(t!(app, "Sign-in not saved")).description(t!(
                app,
                "The system keyring is not available, so you will need to sign in again next time."
            ));
            toast(app, tx, warning);
        }
    }
    set(app, tx, Status::SignedIn(account), fresh);
    let Some(url) = picture else { return };
    work(
        app,
        move |client| {
            let bytes = client.clerk.picture(&url)?;
            rune::image::raster_rgba_cover(&bytes, PICTURE_PX, ImageLimits::new()).ok()
        },
        |app, _, pixels| {
            app.get_mut::<Cloud>().picture =
                pixels.map(|rgba| Pixels::from_rgba(PICTURE_PX, PICTURE_PX, rgba));
        },
    );
}

fn set(app: &mut App, tx: &mut Tx, status: Status, fresh: bool) {
    let cloud = app.get_mut::<Cloud>();
    cloud.epoch += 1;
    cloud.picture = None;
    cloud.status = status;
    app.emit(tx, AccountChanged { fresh });
}

/// Signs out here at once, and tells Clerk in the background.
pub fn sign_out(app: &mut App, tx: &mut Tx) {
    crate::connections::forget_all(app);
    leave(app, tx);
}

fn leave(app: &mut App, tx: &mut Tx) {
    let Some(client) = client(app) else { return };
    client.use_session(None);
    set(app, tx, Status::SignedOut, false);
    let _ = std::thread::Builder::new().name("t3-cloud".into()).spawn(move || {
        // Without a connection the session ends when it expires; its token is gone from here.
        let _ = client.clerk.sign_out();
    });
}

/// Signs out when `failure` says the session is over. Returns whether it did.
pub(crate) fn ended(app: &mut App, tx: &mut Tx, failure: &Failure) -> bool {
    let over = failure.kind == crate::failure::Kind::SignedOut && account(app).is_some();
    if over {
        leave(app, tx);
        let text = failure.text(app);
        toast(app, tx, Toast::warning(t!(app, "Signed out of T3 Connect")).description(text));
    }
    over
}

/// Something fetched for the account. The last good answer stays while a new one is on its way.
pub(crate) struct Query<T> {
    pub data: Option<T>,
    pub error: Option<Failure>,
    pub pending: bool,
}

impl<T> Default for Query<T> {
    fn default() -> Self {
        Self { data: None, error: None, pending: false }
    }
}

impl<T> Query<T> {
    /// Returns false when a request is already out.
    pub fn start(&mut self) -> bool {
        !std::mem::replace(&mut self.pending, true)
    }

    pub fn finish(&mut self, result: Result<T, Failure>) {
        self.pending = false;
        match result {
            Ok(data) => (self.data, self.error) = (Some(data), None),
            Err(failure) => self.error = Some(failure),
        }
    }
}
