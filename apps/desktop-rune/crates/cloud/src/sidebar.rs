//! What the sidebar's footer shows of the account.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, Icon, MenuItem, Placement, avatar, font, menu};

use crate::account::{Status, account, is_configured, picture, retry, sign_out, status};
use crate::pages::{AccountPage, open_account};
use crate::sign_in::open_sign_in;

/// The signed-in person's picture with a menu. `None` when nobody is signed in.
pub fn sidebar_account(app: &App) -> Option<El> {
    let c = &app.colors;
    let account = account(app)?;
    let label = t!(app, "Account");
    let trigger = row()
        .key("account")
        .size(28.0, 28.0)
        .center()
        .radius(6.0)
        .hover_fill(c.row_highlight)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .child(avatar(app, &account.name, picture(app), 20.0));
    let email = account.email.as_ref().filter(|email| **email != account.name);
    let who = col()
        .px(12.0)
        .py(6.0)
        .gap(2.0)
        .child(text(account.name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .children(
            email.map(|it| text(it.clone()).font(font::SMALL).color(c.text_muted).truncate()),
        );
    Some(menu(app, "cloud-account-menu", trigger, |menu| {
        menu.placement(Placement::TopStart)
            .min_width(220.0)
            .max_width(320.0)
            .custom(who)
            .separator()
            .item(
                MenuItem::new(t!(app, "Manage account"))
                    .on_select(|app, tx| open_account(app, tx, AccountPage::Profile)),
            )
            .item(MenuItem::new(t!(app, "Sign out")).on_select(sign_out))
    }))
}

/// The row that offers to sign in, or to try again when T3 Connect could not be reached.
pub fn sidebar_sign_in(app: &App) -> Option<El> {
    if !is_configured(app) {
        return None;
    }
    let (label, mark, press): (_, _, fn(&mut App, &mut Tx)) = match status(app) {
        Status::SignedOut => (t!(app, "Sign in to T3 Connect"), Icon::LogIn, open_sign_in),
        Status::LoadFailed(_) => (t!(app, "Retry T3 Connect"), Icon::RotateCw, retry),
        Status::Loading | Status::SignedIn(_) => return None,
    };
    let button = Button::new(label).key("cloud-sign-in").kind(ButtonKind::Ghost).lead(mark);
    Some(button.on_press(press).build(app))
}
