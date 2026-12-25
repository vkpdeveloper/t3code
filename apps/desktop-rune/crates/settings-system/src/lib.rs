//! Voice, diagnostics, storage, devices, browser, projects, worktrees, snapshots, maintenance.
//!
//! Other features use [`voice`] for dictation and [`read_aloud`] for reading replies.

mod http;
mod pages;
pub mod read_aloud;
pub mod voice;

use t3_core::App;

pub fn register(app: &mut App) {
    voice::register(app);
    read_aloud::register(app);
    pages::register(app);
}
