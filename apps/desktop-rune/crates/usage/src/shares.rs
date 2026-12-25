//! One bar split into the parts of a total, with every figure in its legend.

use rune::{Color, El, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_ui::font;

use crate::chart::write;
use crate::look::{self, ink, muted, tabular};
use crate::merge::SpeedCost;
use crate::state::Metric;
use crate::wire::{CategoryCost, TokenTotals};

type Part = (String, f64, Color);

fn bar(
    app: &App,
    title: String,
    metric: Metric,
    parts: Vec<Part>,
    aside: Option<El>,
) -> Option<El> {
    let parts: Vec<Part> = parts.into_iter().filter(|(_, value, _)| *value > 0.0).collect();
    let total: f64 = parts.iter().map(|(_, value, _)| value).sum();
    if total <= 0.0 {
        return None;
    }
    let last = parts.len() - 1;
    let segments = parts.iter().enumerate().map(|(index, (label, value, color))| {
        let left = if index == 0 { 4.0 } else { 1.5 };
        let right = if index == last { 4.0 } else { 1.5 };
        let share = tr(app).percent(value / total, 1);
        el().key(label.clone())
            .h(8.0)
            .min_w(4.0)
            .flex_basis(0.0)
            .grow((value / total * 100.0) as f32)
            .corners([left, right, right, left])
            .fill(*color)
            .animate_layout()
            .help(format!("{label} · {} · {share}", write(app, *value, metric)))
    });
    let legend = parts.iter().map(|(label, value, color)| {
        row()
            .key(label.clone())
            .items_center()
            .gap(6.0)
            .child(el().size(8.0, 8.0).radius(2.0).fill(*color))
            .child(muted(app, label.clone()))
            .child(
                text(write(app, *value, metric)).font(tabular(font::SMALL)).color(app.colors.text),
            )
    });
    let heading = row()
        .w_full()
        .items_baseline()
        .justify_between()
        .gap(12.0)
        .child(look::heading(app, title.clone()))
        .children(aside);
    Some(
        col()
            .key(title)
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(heading)
            .child(row().w_full().h(8.0).gap(2.0).a11y_hidden().children(segments))
            .child(row().w_full().flex_wrap().gaps(4.0, 16.0).children(legend)),
    )
}

pub fn tokens_by_type(app: &App, tokens: &TokenTotals) -> Option<El> {
    let thinking = tokens.reasoning_tokens.clamp(0.0, tokens.output_tokens.max(0.0));
    let rest = if thinking > 0.0 { t!(app, "Other output") } else { t!(app, "Output") };
    let parts = vec![
        (input(app), tokens.uncached_input_tokens, ink(app, 0.6)),
        (t!(app, "Cache read"), tokens.cached_input_tokens, ink(app, 0.3)),
        (t!(app, "Cache write"), tokens.cache_creation_tokens, ink(app, 0.72)),
        (t!(app, "Thinking"), thinking, ink(app, 0.44)),
        (rest, tokens.output_tokens - thinking, ink(app, 1.0)),
    ];
    bar(app, t!(app, "Tokens by type"), Metric::Tokens, parts, None)
}

/// `unsplit` is what servers charged without saying for which kind of token.
pub fn cost_by_type(app: &App, cost: &CategoryCost, unsplit: f64) -> Option<El> {
    let parts = vec![
        (input(app), cost.input, ink(app, 0.6)),
        (t!(app, "Cache read"), cost.cache_read, ink(app, 0.3)),
        (t!(app, "Cache write"), cost.cache_write, ink(app, 0.72)),
        (t!(app, "Output"), cost.output, ink(app, 1.0)),
        (t!(app, "Other"), if unsplit >= 0.005 { unsplit } else { 0.0 }, ink(app, 0.44)),
    ];
    bar(app, t!(app, "Cost by type"), Metric::Cost, parts, None)
}

pub fn cost_by_speed(app: &App, standard: f64, speed: &SpeedCost) -> Option<El> {
    if speed.fast + speed.ultrafast <= 0.0 {
        return None;
    }
    let premium = t!(app, "Premium {amount}", amount = tr(app).usd(speed.premium));
    let parts = vec![
        (t!(app, "Standard"), standard, ink(app, 0.34)),
        (t!(app, "Fast"), speed.fast, ink(app, 0.66)),
        (t!(app, "Ultrafast"), speed.ultrafast, ink(app, 1.0)),
    ];
    bar(app, t!(app, "Cost by speed"), Metric::Cost, parts, Some(muted(app, premium)))
}

fn input(app: &App) -> String {
    t_in(app, "input tokens", "Input", &[])
}
