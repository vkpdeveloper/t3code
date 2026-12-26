//! Appearance: themes, editor, import, fonts, motion.

mod cards;
pub mod color;
mod details;
pub mod editor;
mod fonts;
mod import;
mod interface;
pub mod library;
mod names;
mod page;
pub mod paint;
mod preview;
mod removal;
pub mod roles;
pub mod row_layout;
pub mod theme;
mod typography;
pub mod vivid;
pub mod vscode;

pub use import::open_import;
pub use preview::circle as theme_circle;
use rune::Tx;
use t3_core::App;

pub fn register(app: &mut App) {
    library::register(app);
    editor::register(app);
    fonts::register(app);
    row_layout::register(app);
    import::register(app);
    page::register(app);
}

/// Runs `work` on another thread and hands what it returns to `then`.
pub(crate) fn in_background<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    std::thread::spawn(move || {
        let result = work();
        handle.update(move |app: &mut App, tx| then(app, tx, result));
    });
}
