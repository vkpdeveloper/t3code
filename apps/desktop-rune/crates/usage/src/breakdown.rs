//! The figures as a table, by model or by day.

use rune::{El, GridTrack, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::server::used_model_name;
use t3_prefs::{t, t_in, tr};
use t3_ui::{Segmented, font, open};

use crate::chart::measure;
use crate::look::{self, figures, heading, muted, tabular};
use crate::merge::{ModelTotals, Period};
use crate::model_dialog;
use crate::state::{Breakdown, Metric, Shown, Usage, Waiting};
use crate::wire::Provider;

pub fn view(
    app: &App,
    shown: &Shown,
    metric: Metric,
    active: &[Provider],
    waiting: &Waiting,
    width: f32,
) -> El {
    let usage = app.get::<Usage>();
    let time = if shown.window.hourly() { t!(app, "Hour") } else { t!(app, "Day") };
    let by_model = usage.breakdown == Breakdown::Model;
    let choice = Segmented::new(
        "usage-breakdown",
        &[t!(app, "Model"), time.clone()],
        if by_model { 0 } else { 1 },
    )
    .on_change(|app: &mut App, index, tx: &mut Tx| {
        app.get_mut::<Usage>().breakdown =
            if index == 0 { Breakdown::Model } else { Breakdown::Time };
        tx.animated();
    });
    let head = row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(12.0)
        .child(heading(app, t!(app, "Breakdown")))
        .child(choice.build(app).label(t!(app, "Usage breakdown")));
    let table = if by_model {
        models(app, shown, metric, waiting, width)
    } else {
        times(app, shown, active, waiting, time, width)
    };
    col().key("usage-table").w_full().gap(12.0).child(head).child(table)
}

fn nothing(app: &App) -> El {
    let text = text(t!(app, "No activity in this window.")).font(font::BODY);
    row().key("nothing").w_full().py(24.0).center().child(text.color(app.colors.text_muted))
}

/// A figure against the right edge of its column.
fn cell(content: El) -> El {
    row().justify_end().items_center().child(content)
}

fn models(app: &App, shown: &Shown, metric: Metric, waiting: &Waiting, width: f32) -> El {
    let c = &app.colors;
    let mut models: Vec<&ModelTotals> = shown.merged.models.iter().collect();
    if metric == Metric::Tokens {
        models.sort_by(|a, b| {
            let (a, b) = (a.amount, b.amount);
            b.tokens.total_cmp(&a.tokens).then(b.cost.total_cmp(&a.cost))
        });
    }
    let share = width >= 640.0;
    let mut tracks = vec![GridTrack::fixed(32.0), GridTrack::fr(1.0), GridTrack::fixed(104.0)];
    tracks.extend(share.then(|| GridTrack::fixed(88.0)));
    tracks.push(GridTrack::fixed(88.0));
    let line = || el().w_full().px(8.0).items_center().grid_columns(&tracks);
    let head = line()
        .py(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(muted(app, "#"))
        .child(muted(app, t!(app, "Model")))
        .child(cell(muted(app, t!(app, "Cost"))))
        .children(share.then(|| {
            let label = t_in(app, "column heading, percentage share", "Share", &[]);
            cell(muted(app, label))
        }))
        .child(cell(muted(app, t!(app, "Tokens"))));
    let peak = models.iter().map(|model| measure(&model.amount, metric)).fold(0.0, f64::max);
    // The bars grow in with the chart's lines.
    let settled = app.get::<Usage>().drawn.contains("usage-chart");
    let rows = models.iter().enumerate().map(|(index, model)| {
        let value = measure(&model.amount, metric);
        let dim = waiting.on(model.provider);
        let part = model.amount.share_of(&shown.merged.total);
        let part = match metric {
            Metric::Tokens => Some(part.tokens),
            _ => (!model.cost_unknown()).then_some(part.cost),
        };
        let part = part.map(|part| tr(app).percent(part, 1)).unwrap_or_default();
        let figure = |value: String, color| {
            cell(figures(text(value).font(tabular(font::BODY)).color(color), dim))
        };
        let cost = match model.cost_unknown() {
            true => figure(t!(app, "Unpriced"), c.text_muted),
            false => figure(tr(app).usd(model.amount.cost), c.text),
        };
        let bar = (value > 0.0 && peak > 0.0).then(|| {
            let filled = if settled { (value / peak) as f32 } else { 0.0 };
            let fill = el()
                .key("fill")
                .h(2.0)
                .min_w(8.0)
                .w_frac(filled)
                .radius(1.0)
                .fill(model.provider.color(app))
                .animate_layout();
            figures(row().w_full().max_w(192.0).h(2.0).a11y_hidden().child(fill), dim)
        });
        let called = used_model_name(app, model.provider.driver(), &model.model);
        let name = row()
            .items_center()
            .min_w(0.0)
            .gap(8.0)
            .child(model.provider.mark(app, 14.0))
            .child(text(called.clone()).font(font::BODY).color(c.text).truncate().shrink());
        let chosen = (model.provider, model.model.clone());
        line()
            .key(format!("{}:{}", model.provider.driver(), model.model))
            .min_h(44.0)
            .py(8.0)
            .radius(8.0)
            .hover_fill(c.hover())
            .role("button")
            .label(called)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                app.get_mut::<Usage>().model = Some(chosen.clone());
                open(app, tx, model_dialog::KEY);
            })
            .animate_layout()
            .child(text((index + 1).to_string()).font(tabular(font::SMALL)).color(c.text_muted))
            .child(col().min_w(0.0).gap(6.0).child(name).children(bar))
            .child(cost)
            .children(share.then(|| figure(part, c.text_muted)))
            .child(figure(look::tokens(app, model.amount.tokens), c.text_muted))
    });
    let empty = models.is_empty().then(|| nothing(app));
    col().key("models").w_full().child(head).children(rows).children(empty)
}

fn times(
    app: &App,
    shown: &Shown,
    active: &[Provider],
    waiting: &Waiting,
    title: String,
    width: f32,
) -> El {
    let c = &app.colors;
    let translator = tr(app);
    let totals = if shown.window.hourly() { &shown.merged.hourly } else { &shown.merged.daily };
    let line = || row().w_full().px(8.0).items_center();
    let wide = |content: El| cell(content).w(112.0).pl(12.0);
    let heads =
        active.iter().map(|provider| wide(muted(app, provider.label()).truncate().shrink()));
    let head = line()
        .py(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(muted(app, title).min_w(128.0).grow(1.0))
        .children(heads)
        .child(wide(muted(app, t!(app, "Total"))))
        .child(wide(muted(app, t!(app, "Tokens"))));
    let figure = |value: String, color, dim: bool| {
        wide(figures(text(value).font(tabular(font::BODY)).color(color), dim))
    };
    let row_of = |(period, totals): (&String, &Period)| {
        let label = shown.window.row_label(&translator, &shown.periods, period);
        let providers = active.iter().map(|provider| {
            let cost = totals.by_provider.get(provider).map_or(0.0, |amount| amount.cost);
            figure(translator.usd(cost), c.text_muted, waiting.on(*provider))
        });
        line()
            .key(period.clone())
            .py(8.0)
            .radius(8.0)
            .hover_fill(c.hover())
            .child(text(label).font(font::BODY).color(c.text).min_w(128.0).grow(1.0))
            .children(providers)
            .child(figure(translator.usd(totals.total.cost), c.text, waiting.any()))
            .child(figure(look::tokens(app, totals.total.tokens), c.text_muted, waiting.any()))
    };
    let rows: Vec<El> = totals.iter().rev().map(row_of).collect();
    let empty = rows.is_empty().then(|| nothing(app));
    let least = 144.0 + 112.0 * (active.len() + 2) as f32;
    let table = col().w(width.max(least)).child(head).children(rows).children(empty);
    row()
        .key("times")
        .w_full()
        .min_w(0.0)
        .label(t!(app, "Usage breakdown by time"))
        .scroll_x()
        .child(table)
}
