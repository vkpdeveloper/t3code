//! Client settings, server settings, saved UI state, keybindings and translated strings.
//!
//! - [`client`]: this device's settings. `client::settings(app)`, `client::update(app, tx, |s| ..)`.
//! - [`server`]: each server's settings, providers and config, kept live. `server::settings(app, env)`.
//! - [`ui_state`]: small values a feature wants back after a restart, by string key.
//! - [`keys`]: shortcuts. `keys::on_key` goes in `app.on_key`; `keys::label(app, command)` for menus.
//! - [`t`] and [`tr`]: strings, numbers and times in the selected language.
//!
//! Every read works before the feature is registered or a server is connected: it gives defaults.

#[macro_use]
mod macros;

pub mod client;
mod client_settings;
mod decode;
mod file;
mod format;
mod i18n;
pub mod keys;
pub mod server;
pub mod types;
pub mod ui_state;

use std::path::{Path, PathBuf};

pub use format::{next_ago_change, now_ms, parse_time};
pub use i18n::{Arg, LANGUAGES, Language, LanguageChanged, Translator, t, t_in, tr};
use t3_core::App;

/// Settings that did not reach the disk or a server. What the user sees has already gone back to
/// the server's value for a server setting; a file is tried again on its next change.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveFailed {
    pub message: String,
}

pub fn register(app: &mut App) {
    register_in(app, &state_dir());
}

/// [`register`] with the settings folder named, for tests and examples.
pub fn register_in(app: &mut App, dir: &Path) {
    client::register(app, dir);
    ui_state::register(app, dir);
    server::register(app);
    keys::register(app);
    i18n::register(app);
}

/// Waits (two seconds at most) for settings and UI state to reach the disk. Call before quitting.
pub fn flush(app: &App) {
    client::flush(app);
    ui_state::flush(app);
}

/// Where this device's settings live. A release build shares `client-settings.json` with the
/// Electron app, in `$T3CODE_HOME/userdata` or `~/.t3/userdata`. A debug build never goes there:
/// it uses a temp folder per program. `T3CODE_RUNE_STATE_DIR` names a folder for either.
pub fn state_dir() -> PathBuf {
    let from_env = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(dir) = from_env("T3CODE_RUNE_STATE_DIR") {
        return dir.into();
    }
    if cfg!(debug_assertions) {
        let program = std::env::current_exe().ok();
        let program = program.as_deref().and_then(Path::file_stem).unwrap_or("app".as_ref());
        return std::env::temp_dir().join("t3code-rune-dev").join(program);
    }
    let home = from_env("T3CODE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(".t3"));
    home.join("userdata")
}
