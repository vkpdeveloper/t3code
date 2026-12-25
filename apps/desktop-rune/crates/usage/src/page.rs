//! The Usage page.

use rune::{Cx, El, ScrollSpec, Tx, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Empty, Icon, font};

use crate::state::{self, Usage, access_prompts};
use crate::{access, header, limits_view, model_dialog, overview, prices_view};

const KEY: &str = "usage-page";
const WIDTH: f32 = 1232.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    // The panel beside the page can be any width, so the window's is only a first guess.
    let width = cx.layout_size(KEY).map_or_else(|| cx.window_width(), |size| size[0]);
    let gutter = if width < 640.0 { 16.0 } else { 24.0 };
    let room = (width - 2.0 * gutter).min(WIDTH);
    let header = header::view(app, width);
    let content = content(app, cx, room);
    if !app.get::<Usage>().showing_limits() {
        model_dialog::dialog(app, cx);
    }
    prices_view::dialog(app, cx);
    let body = col().w_full().max_w(WIDTH).child(content);
    let body = row().w_full().px(gutter).pt(12.0).pb(48.0).justify_center().child(body);
    col()
        .key(KEY)
        .w_full()
        .h_full()
        .min_w(0.0)
        .on_mount(|app: &mut App, tx: &mut Tx| state::opened(app, tx))
        .on_unmount(|app: &mut App, _: &mut Tx| state::closed(app))
        .child(header)
        .child(
            col()
                .key("usage-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(16.0)
                .child(body),
        )
}

fn content(app: &App, cx: &mut Cx<App>, width: f32) -> El {
    let usage = app.get::<Usage>();
    let limits = usage.showing_limits();
    let note = |line: String| text(line).font(font::BODY).color(app.colors.text_muted).wrap();
    let prompts = access_prompts(app);
    if !prompts.is_empty() {
        return access::question(app, &prompts, cx.window_height());
    }
    if usage.selected().next().is_none() {
        let nothing = Empty::new(match (usage.statuses.is_empty(), limits) {
            (true, true) => t!(app, "Connect an environment to see limits."),
            (true, false) => t!(app, "Connect an environment to see usage."),
            (false, true) => t!(app, "Select an environment to see limits."),
            (false, false) => t!(app, "Select an environment to see usage."),
        });
        return nothing.icon(Icon::Server).build(app).pt(80.0);
    }
    if limits {
        return limits_view::view(app, cx, width);
    }
    let Some(shown) = usage.shown.clone() else { return overview::skeleton(app, width) };
    if shown.environments.iter().any(|status| status.summary.is_some()) {
        return overview::view(app, cx, &shown, width);
    }
    let several = shown.environments.len() > 1;
    let faults = shown.environments.iter().filter_map(|status| {
        let error = header::fault(app, status.fault?);
        Some(note(match several {
            true => {
                t!(app, "{environment}: {error}", environment = status.label.clone(), error = error)
            }
            false => error,
        }))
    });
    col().w_full().py(48.0).gap(8.0).items_center().children(faults)
}
