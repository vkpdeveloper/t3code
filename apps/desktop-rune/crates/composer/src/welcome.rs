//! The heading over the box on the home page.

use rune::{Align, El, TextStyle, row, text};
use t3_core::App;
use t3_prefs::{server, t};
use t3_store::Store;

/// How much of the page lies under the heading, against one part over it.
pub(crate) const SHARE: f32 = 1.7;
const HEADING: TextStyle = TextStyle::new(24.0, 600.0).lh(32.0);

pub(crate) fn heading(app: &App) -> El {
    let project = crate::home::current(app).and_then(|home| {
        let project = app.get::<Store>().project(&home.environment, &home.project)?;
        let is_scratch = server::is_scratch(app, &home.environment, &project.workspace_root);
        Some((!is_scratch).then(|| project.title.to_string()))
    });
    let words = match project {
        Some(None) => t(app, "What should we work on?", &[]),
        Some(Some(title)) => {
            t(app, "What should we build in {project}?", &[("project", title.as_str().into())])
        }
        None => t(app, "What should we build?", &[]),
    };
    let words = text(words).font(HEADING).color(app.colors.text_strong).wrap().max_lines(2);
    row()
        .key("welcome")
        .w_full()
        .justify_center()
        .pb(16.0)
        .role("heading")
        .child(words.align(Align::Center).shrink())
}
