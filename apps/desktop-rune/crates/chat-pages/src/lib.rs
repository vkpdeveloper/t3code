//! Pages an agent or a tool puts in the chat, live, where the computer has a web view. Without
//! one ([`t3_web_view::supported`]) the chat shows what it did before.

mod full;
mod host;
mod html;
mod html_page;
mod links;
mod pages;
mod theme;
mod tool_app;

use t3_core::intent::Navigate;
use t3_core::{App, Slot};

pub use html::{estimate as html_estimate, html};
pub use html_page::{HtmlPage, html_page};
pub use tool_app::{
    ToolApp, estimate as tool_app_estimate, is_tool_app, tool_app, view as tool_app_view,
};

pub fn register(app: &mut App) {
    app.insert_per_window::<full::Full>();
    pages::register(app);
    app.on(tool_app::thread_changed);
    app.on::<Navigate>(|app, tx, _| full::close_all(app, tx));
    app.fill(Slot::Overlay("chat-pages"), full::overlay);
}

/// The pages that run, for scenes.
#[doc(hidden)]
pub fn views(app: &App) -> impl Iterator<Item = (&str, &t3_web_view::WebView)> {
    app.get::<pages::Pages>().views()
}
