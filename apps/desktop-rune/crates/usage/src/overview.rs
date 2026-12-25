//! What was spent: the total, each provider's part of it, the chart, and what it was made of.

use rune::{Cx, El, TextStyle, col, el, row, text};
use t3_core::App;
use t3_prefs::{Translator, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, Popover, font, hover_card, icon, open_link,
    settings_card,
};

use crate::chart::{self, Chart, measure, write};
use crate::look::{self, MEDIUM, figure, figures, heading, muted, tabular};
use crate::merge::{self, Merged, ProviderTotals, SavingsStatus};
use crate::notices::CHATGPT_USAGE;
use crate::state::{Metric, Shown, Usage, Waiting};
use crate::wire::Provider;
use crate::{breakdown, shares};

const TOTAL: TextStyle = TextStyle::new(36.0, 600.0).lh(40.0);

/// Providers with something to show, in the page's order.
pub fn active(merged: &Merged, waiting: &Waiting) -> Vec<Provider> {
    let has = |provider: &Provider| {
        merged.providers.iter().any(|totals| {
            totals.provider == *provider && (totals.amount.cost > 0.0 || totals.amount.tokens > 0.0)
        })
    };
    let shows = |provider: &Provider| has(provider) || waiting.providers.contains(provider);
    Provider::ALL.into_iter().filter(shows).collect()
}

pub fn view(app: &App, cx: &mut Cx<App>, shown: &Shown, width: f32) -> El {
    let usage = app.get::<Usage>();
    let (merged, metric) = (&shown.merged, usage.choices.metric);
    let waiting = usage.waiting();
    let active = active(merged, &waiting);
    let translator = tr(app);
    let sources = shown
        .environments
        .iter()
        .filter_map(|status| status.summary.as_deref())
        .flat_map(|summary| &summary.sources)
        .filter(|source| !usage.choices.hidden_providers.contains(&source.fingerprint.provider));
    let messages = merge::source_messages(sources, |count| malformed(&translator, count));
    let messages = messages.into_iter().map(|message| {
        let line = text(message.clone()).key(message).w_full().wrap();
        line.font(font::BODY).color(app.colors.text_muted)
    });

    let chart = Chart {
        key: "usage-chart",
        window: &shown.window,
        periods: &shown.periods,
        merged,
        metric,
        providers: &active,
        waiting: &waiting,
        // As tall as the list of providers beside it, about 61 points each.
        height: if width >= 900.0 {
            (active.len() as f32 * 61.0).clamp(chart::HEIGHT, 400.0)
        } else {
            chart::HEIGHT
        },
    };
    let title = match (shown.window.hourly(), metric) {
        (true, Metric::Tokens) => t!(app, "Hourly processed tokens"),
        (true, _) => t!(app, "Hourly cost"),
        (false, Metric::Tokens) => t!(app, "Daily processed tokens"),
        (false, _) => t!(app, "Daily cost"),
    };
    let chart = col()
        .key("usage-trend")
        .min_w(0.0)
        .gap(12.0)
        .child(heading(app, title))
        .child(chart.build(app, cx));
    let summary = summary(app, merged, metric, &active, &waiting);
    let top = if width >= 900.0 {
        row().w_full().gap(24.0).items_start().child(summary.w(288.0)).child(chart.grow(1.0))
    } else {
        col().w_full().gap(24.0).child(summary.w_full()).child(chart.w_full())
    };

    let shares = if metric == Metric::Tokens {
        vec![shares::tokens_by_type(app, &merged.tokens)]
    } else {
        vec![
            shares::cost_by_type(app, &merged.category_cost, merged.unsplit_cost()),
            shares::cost_by_speed(app, merged.standard_cost(), &merged.speed_cost),
        ]
    };
    let shares: Vec<El> = shares.into_iter().flatten().collect();
    let shares = (merged.total.tokens > 0.0 && !shares.is_empty()).then(|| {
        let shares = columns(if width >= 900.0 { 2 } else { 1 }, 32.0, 48.0).children(shares);
        figures(shares.key("usage-shares"), waiting.any())
    });

    col()
        .key("usage-overview")
        .w_full()
        .gap(24.0)
        .children(messages)
        .child(top.key("usage-top"))
        .child(totals(app, merged, &waiting, width))
        .children(shares)
        .child(breakdown::view(app, shown, metric, &active, &waiting, width))
}

pub fn columns(count: usize, down: f32, across: f32) -> El {
    el().w_full().equal_columns(count).gaps(down, across).items_start()
}

fn malformed(tr: &Translator, count: u64) -> String {
    tr.t(
        "{count, plural, one {{count} malformed or inconsistent usage record was skipped; usage may be incomplete.} other {{count} malformed or inconsistent usage records were skipped; usage may be incomplete.}}",
        &[("count", count.into())],
    )
}

fn sessions(app: &App, count: u64) -> String {
    let formatted = tr(app).count(count as i64);
    t!(
        app,
        "{count, plural, one {{formatted} session} other {{formatted} sessions}}",
        count = count,
        formatted = formatted
    )
}

fn summary(
    app: &App,
    merged: &Merged,
    metric: Metric,
    active: &[Provider],
    waiting: &Waiting,
) -> El {
    let c = &app.colors;
    let total = write(app, measure(&merged.total, metric), metric);
    let total = figure(app, "usage-total", total, TOTAL, c.text_strong);
    let mut about = row()
        .items_center()
        .gap(4.0)
        .child(figures(muted(app, sessions(app, merged.sessions)), waiting.any()));
    if metric == Metric::Cost {
        about = about.child(muted(app, format!("· {}", t!(app, "API estimate"))));
        if merged.unpriced_records > 0.0 && merged.records > 0.0 {
            let share = tr(app).percent(merged.unpriced_records / merged.records, 1);
            let details =
                icon(Icon::Info, 12.0).color(c.text_muted).label(t!(app, "Unpriced usage details"));
            let details = el().child(details);
            about = about.child(hover_card(app, "usage-unpriced", details, Placement::Top, || {
                let line =
                    t!(app, "API estimate excludes {share} unpriced records.", share = share);
                text(line).font(font::SMALL).color(c.text).max_w(260.0).wrap()
            }));
        }
    }
    let sharing = shares_chatgpt(app).then(|| {
        row()
            .key("usage-chatgpt")
            .w_full()
            .items_center()
            .justify_between()
            .gap(8.0)
            .child(muted(app, t!(app, "ChatGPT shared usage")))
            .child(manage(app, "usage-chatgpt-manage", CHATGPT_USAGE))
    });
    let mut ranked: Vec<(Provider, Option<&ProviderTotals>)> = active
        .iter()
        .map(|&provider| (provider, merged.providers.iter().find(|it| it.provider == provider)))
        .collect();
    let value =
        |totals: Option<&ProviderTotals>| totals.map_or(0.0, |t| measure(&t.amount, metric));
    ranked.sort_by(|a, b| value(b.1).total_cmp(&value(a.1)));
    let providers = ranked
        .into_iter()
        .map(|(it, totals)| provider(app, merged, metric, it, totals, waiting.on(it)));
    col()
        .key("usage-summary")
        .min_w(0.0)
        .gap(20.0)
        .child(col().gap(4.0).child(figures(total, waiting.any())).child(about))
        .children(sharing)
        .children(providers)
}

/// Opens the page where an account's usage is managed.
pub fn manage(app: &App, key: impl Into<String>, url: &str) -> El {
    let url = url.to_owned();
    Button::new(t!(app, "Manage usage"))
        .key(key)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .trail(Icon::ExternalLink)
        .on_press(move |app, tx| open_link(app, tx, &url))
        .build(app)
}

/// Whether a selected environment is signed in through ChatGPT, whose usage it cannot read.
fn shares_chatgpt(app: &App) -> bool {
    let usage = app.get::<Usage>();
    !usage.choices.hidden_providers.contains(&Provider::Codex)
        && usage
            .allowances
            .machines
            .iter()
            .flat_map(|machine| &machine.logins)
            .any(|login| login.authenticated && login.shares_subscription)
}

fn provider(
    app: &App,
    merged: &Merged,
    metric: Metric,
    provider: Provider,
    totals: Option<&ProviderTotals>,
    waiting: bool,
) -> El {
    let c = &app.colors;
    let amount = totals.map(|totals| totals.amount).unwrap_or_default();
    let awaiting = waiting && amount.cost == 0.0 && amount.tokens == 0.0;
    let share = amount.share_of(&merged.total);
    let translator = tr(app);
    let tokens = look::tokens(app, amount.tokens);
    let detail = if metric == Metric::Cost {
        t!(
            app,
            "{share} of cost · {tokens} {n, plural, one {token} other {tokens}}",
            share = translator.percent(share.cost, 1),
            tokens = tokens,
            n = amount.tokens.round() as i64
        )
    } else {
        t!(
            app,
            "{share} of tokens · {cost}",
            share = translator.percent(share.tokens, 1),
            cost = translator.usd(amount.cost)
        )
    };
    let hidden = |content: El| {
        content.opacity(if awaiting {
            0.0
        } else if waiting {
            0.4
        } else {
            1.0
        })
    };
    let count = text(sessions(app, totals.map_or(0, |totals| totals.sessions)))
        .font(tabular(font::TINY))
        .color(c.text_muted);
    let value = if awaiting {
        text("-").font(MEDIUM).color(c.text)
    } else {
        let value = write(app, measure(&amount, metric), metric);
        figure(app, format!("usage-{}-value", provider.driver()), value, MEDIUM, c.text)
    };
    let name = row()
        .items_center()
        .min_w(0.0)
        .shrink()
        .gap(8.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(provider.color(app)))
        .child(provider.mark(app, 16.0))
        .child(text(provider.label()).font(font::BODY).color(c.text).truncate().shrink())
        .child(hidden(count));
    col()
        .key(format!("usage-{}", provider.driver()))
        .w_full()
        .gap(4.0)
        .animate_layout()
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(16.0)
                .child(name)
                .child(figures(value, waiting)),
        )
        .child(hidden(muted(app, detail)))
}

fn totals(app: &App, merged: &Merged, waiting: &Waiting, width: f32) -> El {
    let count = |tokens: f64| look::tokens(app, tokens);
    let amount = tr(app).usd(merged.savings.amount);
    let savings = match merged.savings.status() {
        SavingsStatus::Unavailable => t!(app, "Unavailable"),
        SavingsStatus::Partial => t!(app, "{amount} (partial)", amount = amount),
        SavingsStatus::Complete => amount,
    };
    let values = [
        count(merged.total.tokens),
        count(merged.tokens.cached_input_tokens),
        count(merged.tokens.uncached_input_tokens),
        count(merged.tokens.output_tokens),
        savings,
    ];
    let value = TextStyle::new(16.0, 500.0).lh(24.0);
    let stats = labels(app).into_iter().zip(values).map(|(label, content)| {
        let value = text(content).font(tabular(value)).color(app.colors.text);
        let value = figures(value, waiting.any());
        col().min_w(0.0).gap(2.0).child(muted(app, label)).child(value)
    });
    stat_section(app).child(stat_grid(app, width, stats))
}

pub fn labels(app: &App) -> [String; 5] {
    [
        t!(app, "Processed tokens"),
        t!(app, "Cached input"),
        t!(app, "Uncached input"),
        t_in(app, "output tokens", "Output", &[]),
        t!(app, "Cache savings"),
    ]
}

fn stat_section(app: &App) -> El {
    col().key("usage-totals").w_full().gap(8.0).child(heading(app, t!(app, "Totals")))
}

fn stat_grid(app: &App, width: f32, stats: impl IntoIterator<Item = El>) -> El {
    let grid = columns(if width >= 700.0 { 5 } else { 2 }, 16.0, 24.0);
    settings_card(app).padding(16.0).child(grid.children(stats))
}

/// The page's shape while the first figures are read. It holds still.
pub fn skeleton(app: &App, width: f32) -> El {
    let block = |width: f32, height: f32| {
        el().size(width, height).radius(4.0).fill(app.colors.row_highlight)
    };
    let wide = |height: f32| el().w_full().h(height).radius(4.0).fill(app.colors.row_highlight);
    let provider = || {
        let line = row().w_full().h(20.0).items_center().justify_between();
        let name = row().items_center().gap(8.0).child(block(8.0, 8.0)).child(block(16.0, 16.0));
        let line = line.child(name.child(block(80.0, 14.0))).child(block(56.0, 14.0));
        col().w_full().gap(4.0).child(line).child(block(144.0, 16.0))
    };
    let summary = col()
        .gap(20.0)
        .child(col().gap(4.0).child(block(144.0, 40.0)).child(block(128.0, 16.0)))
        .children((0..Provider::ALL.len()).map(|_| provider()));
    let chart = col()
        .min_w(0.0)
        .gap(12.0)
        .child(block(96.0, 20.0))
        .child(col().w_full().pl(64.0).gap(4.0).child(wide(224.0)).child(wide(16.0)));
    let top = if width >= 900.0 {
        row().w_full().gap(24.0).items_start().child(summary.w(288.0)).child(chart.grow(1.0))
    } else {
        col().w_full().gap(24.0).child(summary.w_full()).child(chart.w_full())
    };
    let stats =
        labels(app).map(|label| col().gap(2.0).child(muted(app, label)).child(block(64.0, 24.0)));
    col()
        .key("usage-skeleton")
        .w_full()
        .gap(24.0)
        .child(top)
        .child(stat_section(app).child(stat_grid(app, width, stats)))
        .child(
            col().w_full().gap(12.0).child(heading(app, t!(app, "Breakdown"))).child(wide(176.0)),
        )
}

/// An information mark that opens `content` when pressed.
pub fn info(app: &App, key: &str, label: String, content: impl FnOnce() -> El) -> El {
    let trigger = Button::icon(Icon::Info, label.clone())
        .key(key.to_owned())
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Micro)
        .build(app);
    Popover::new(format!("{key}-popover")).label(label).width(288.0).build(app, trigger, content)
}
