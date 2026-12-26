//! Streaming chat markdown: code blocks, tables, file links, media, math and mermaid.

mod chips;
mod code;
mod document;
mod formats;
mod html;
mod inline;
mod links;
mod media;
mod open;
mod paths;
mod picture;
mod plain;
mod state;
mod style;
mod table;
mod view;

pub use media::written_out;
pub use plain::plain_text;
use rune::{Cx, El, Tx};
use state::State;
pub use style::code_fill;
use t3_core::intent::Navigate;
use t3_core::{App, Route, Slot, ThreadRef};
use t3_thread_find::Marks;
use view::Source;

pub fn register(app: &mut App) {
    let state = State::new(app);
    app.insert(state);
    app.fill(Slot::Overlay("markdown"), open::overlay);
}

/// Draws a message. `key` must be stable for the message, and `streaming` true while it grows.
/// File links open against `thread`.
///
/// A caller that caches the row in `rune::memo` must put [`revision`] in its version, or toggles
/// inside the message and pictures that arrive late will not show.
pub fn markdown(
    app: &App,
    cx: &mut Cx<App>,
    key: &str,
    text: &str,
    streaming: bool,
    thread: Option<&ThreadRef>,
) -> El {
    view::draw(app, cx, key, text, streaming, (thread, Source::Message), None)
}

/// Markdown in a temporary panel. Keep the parsed document, but release the view with the panel.
pub fn preview(
    app: &App,
    cx: &mut Cx<App>,
    key: &str,
    text: &str,
    thread: Option<&ThreadRef>,
) -> El {
    view::draw(app, cx, key, text, false, (thread, Source::Preview), None)
}

/// A Markdown file in full. Its links and images start at `folder`, where the file is.
pub fn document(
    app: &App,
    cx: &mut Cx<App>,
    key: &str,
    text: &str,
    thread: Option<&ThreadRef>,
    folder: &str,
) -> El {
    let text = without_front_matter(text);
    view::draw(app, cx, key, text, false, (thread, Source::File(folder)), None)
}

/// The text after a leading block of YAML between `---` lines.
fn without_front_matter(text: &str) -> &str {
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = body.split_inclusive('\n');
    if lines.next().is_none_or(|first| first.trim_end() != "---") {
        return text;
    }
    let mut end = body.find('\n').map_or(body.len(), |at| at + 1);
    for line in lines {
        end += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return &body[end..];
        }
    }
    text
}

/// [`markdown`] with what find looks for marked, and nothing folded that may hold a match.
pub fn searched(
    app: &App,
    cx: &mut Cx<App>,
    key: &str,
    text: &str,
    streaming: bool,
    thread: Option<&ThreadRef>,
    marks: Option<&Marks>,
) -> El {
    view::draw(app, cx, key, text, streaming, (thread, Source::Message), marks)
}

/// Changes when message `key` must be drawn again although its text is the same.
pub fn revision(app: &App, key: &str) -> u64 {
    let state = app.get::<State>();
    let choices = state.find(key).map_or(0, |message| message.choices.borrow().revision);
    // The three only ever count up, so their sum changes whenever one of them does.
    choices + state.media.arrived.get() + state.formulas
}

/// Opens an address something in a thread asked for, where a link in one of its messages would.
pub fn open_address(app: &mut App, tx: &mut Tx, thread: &ThreadRef, url: &str) {
    match links::thread_link(url) {
        Some(link) => {
            let environment =
                link.environment.map_or_else(|| thread.environment.clone(), Into::into);
            let thread = ThreadRef { environment, thread: link.thread.into() };
            app.emit(tx, Navigate(Route::Thread(thread)));
        }
        None => open::web(app, tx, Some(thread), url),
    }
}

#[cfg(test)]
mod tests {
    use super::without_front_matter;

    #[test]
    fn only_a_closed_leading_block_is_front_matter() {
        assert_eq!(without_front_matter("---\ntitle: A\n---\n# A"), "# A");
        assert_eq!(without_front_matter("---\n\ntext"), "---\n\ntext");
        assert_eq!(without_front_matter("# A\n---\nb\n---\n"), "# A\n---\nb\n---\n");
    }
}
