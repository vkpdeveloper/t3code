//! T3 Connect: the account, the environments published to it, and reaching them from here.
//!
//! The parts other crates draw or call:
//!
//! ```ignore
//! let footer = sidebar_account(app).or_else(|| sidebar_sign_in(app)); // sidebar
//! if account(app).is_some() { connect_rows(app) }                      // settings, connections
//! load_link(app, env); set_link(app, tx, env, LinkWish { .. });        // publish this machine
//! receive_link(app, tx, url);                                          // links the system opens
//! for (name, value) in request_headers(app, env, "GET", url) { .. }    // HTTP to an environment
//! signer(app, env)?.sign(ureq::get(url)).call()                        // the same, on any thread
//! ```

mod access;
mod account;
mod clerk;
mod config;
mod connections;
mod dpop;
mod environments;
mod failure;
mod hosts;
mod http;
mod link;
mod pages;
mod relay;
mod rows;
mod setup;
mod sidebar;
mod sign_in;
mod vault;

pub use account::{
    AccountChanged, Status, account, is_configured, picture, retry, sign_out, status,
};
pub use clerk::Account;
pub use config::{Config, redirect_scheme};
pub use connections::{
    Phase, Signer, connect, connections, phase, reconnect, remove_connection, request_headers,
    signer,
};
pub use environments::{
    LinksChanged, TunnelUsage, Upgrade, check_environments, deregister, linked_environments,
    refresh, tunnel_limit_notice, tunnel_meter, tunnel_usage, tunnel_usage_lines,
};
pub use failure::Failure;
pub use link::{
    LinkLoaded, LinkSettled, LinkState, LinkWish, can_link, has_active_tunnel, is_link_busy,
    is_out_of_tunnels, link_error, link_state, load_link, needs_permission, set_link,
};
pub use pages::{AccountPage, open_account};
pub use relay::{Endpoint, LinkedEnvironment, ProviderKind};
pub use rows::{connect_items, connect_problem, connect_rows};
use rune::credentials::Credentials;
use rune::{Cx, El, el};
pub use sidebar::{sidebar_account, sidebar_sign_in};
pub use sign_in::{has_no_sign_in, load_methods, open_sign_in, receive_link, sign_in_buttons};
use t3_core::{App, Slot};

pub fn register(app: &mut App) {
    register_with(app, Config::from_env(), Credentials::system());
}

/// [`register`] with other endpoints and another keyring, for examples.
pub fn register_with(app: &mut App, config: Option<Config>, store: Credentials) {
    app.sign = Some(request_headers);
    environments::register(app);
    connections::register(app);
    link::register(app);
    hosts::register(app);
    sign_in::register(app);
    pages::register(app);
    setup::register(app);
    account::register(app, config, store);
    app.fill(Slot::Overlay("cloud"), overlay);
}

/// Later ones draw above earlier ones.
fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    pages::dialog(app, cx.window_width());
    setup::dialog(app);
    sign_in::dialog(app);
    link::dialog(app);
    hosts::dialog(app);
    el()
}
