//! One model's usage on its own.

use std::cell::RefCell;
use std::rc::Rc;

use rune::{Cx, TextStyle, col, row, text};
use t3_core::App;
use t3_prefs::server::used_model_name;
use t3_prefs::{t, tr};
use t3_ui::{Button, Dialog, close};

use crate::chart::{self, Chart};
use crate::look::{self, muted, tabular};
use crate::merge::ModelTotals;
use crate::overview::columns;
use crate::prices;
use crate::shares;
use crate::state::{Metric, Usage, Waiting, merged};

pub const KEY: &str = "usage-model";

/// The share of its input a model read from its cache. Cache writes are misses: that input was
/// processed in full.
pub fn cache_hits(model: &ModelTotals) -> Option<f64> {
    let input = model.tokens.input();
    (input > 0.0).then(|| model.tokens.cached_input_tokens / input)
}

/// Dollars per million tokens that have a price.
pub fn per_million(model: &ModelTotals) -> Option<f64> {
    let priced = model.amount.tokens - model.unpriced_tokens;
    (priced > 0.0 && !model.cost_unknown()).then(|| model.amount.cost / priced * 1e6)
}

pub fn dialog(app: &App, cx: &mut Cx<App>) {
    let usage = app.get::<Usage>();
    let (Some((provider, name)), Some(shown)) = (&usage.model, usage.shown.clone()) else { return };
    let of_model = |it: &&ModelTotals| it.provider == *provider && it.model == *name;
    let Some(model) = shown.merged.models.iter().find(of_model) else { return };
    let translator = tr(app);
    let unknown = model.cost_unknown();
    let share = translator.percent(model.amount.share_of(&shown.merged.total).cost, 1);
    let about = match unknown {
        true => provider.label().to_owned(),
        false => format!("{} · {}", provider.label(), t!(app, "{share} of cost", share = share)),
    };
    let width = (cx.window_width() - 48.0).min(768.0);
    let narrow = width < 600.0;
    let cx = RefCell::new(cx);
    let called = used_model_name(app, provider.driver(), name);
    Dialog::new(KEY, called).description(about).width(768.0).build(app, |dialog| {
        let usage = merged(&shown.environments, |of, model| of == *provider && model == name);
        let cost = if unknown { t!(app, "Unpriced") } else { translator.usd(model.amount.cost) };
        let stats = [
            Some((t!(app, "Cost"), cost)),
            Some((t!(app, "Tokens"), look::tokens(app, model.amount.tokens))),
            per_million(model).map(|cost| (t!(app, "Per 1M tokens"), translator.usd(cost))),
            cache_hits(model).map(|hits| (t!(app, "Cache hit"), translator.percent(hits, 1))),
        ];
        let stats = stats.into_iter().flatten().map(|(label, value)| {
            let style = tabular(TextStyle::new(24.0, 600.0).lh(32.0));
            let value = text(value).font(style).color(app.colors.text_strong);
            col().min_w(0.0).gap(2.0).child(muted(app, label)).child(value)
        });
        let chosen = app.get::<Usage>().metric;
        // An unknown cost is not zero, so its trend shows tokens instead.
        let metric = if unknown { Metric::Tokens } else { chosen };
        let periods = Rc::clone(&shown.periods);
        let chart = Chart {
            key: "usage-model-chart",
            window: &shown.window,
            periods: &periods,
            merged: &usage,
            metric,
            providers: &[*provider],
            waiting: &Waiting::default(),
            height: chart::HEIGHT,
        }
        .build(app, &mut cx.borrow_mut());
        let by_cost = (!unknown)
            .then(|| shares::cost_by_type(app, &usage.category_cost, usage.unsplit_cost()));
        let shares = [
            by_cost.flatten(),
            shares::tokens_by_type(app, &model.tokens),
            shares::cost_by_speed(app, usage.standard_cost(), &usage.speed_cost),
        ];
        let body = col()
            .w_full()
            .gap(32.0)
            .child(columns(if narrow { 2 } else { 4 }, 16.0, 24.0).children(stats))
            .child(chart)
            .child(
                columns(if narrow { 1 } else { 2 }, 32.0, 40.0)
                    .children(shares.into_iter().flatten()),
            );
        let dialog = dialog.child(body);
        if model.unpriced_tokens <= 0.0 {
            return dialog;
        }
        let missing = t!(
            app,
            "{n, plural, one {{tokens} token has no known price} other {{tokens} tokens have no known price}}",
            n = model.unpriced_tokens.round() as i64,
            tokens = look::tokens(app, model.unpriced_tokens)
        );
        let name = name.clone();
        dialog.footer_lead(row().child(muted(app, missing))).action(
            Button::new(t!(app, "Set price")).key("usage-set-price").primary().on_press(
                move |app, tx| {
                    close(app, tx, KEY);
                    prices::start(app, tx, Some(&name));
                },
            ),
        )
    });
}
