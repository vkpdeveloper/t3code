//! The page's top row: which environments and agents, which period, and what to show.

use rune::{Cx, El, col, el, row, text};
use t3_core::App;
use t3_prefs::{keys, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Menu, MenuItem, Segmented, Select, font, icon,
    menu,
};

use crate::look::muted;
use crate::merge::Mismatch;
use crate::prices;
use crate::state::{self, Fault, Metric, PERIODS, Progress, Status, Usage};
use crate::wire::{CONTRACT, CONTRACT_SINCE, Provider};

const METRICS: [Metric; 3] = [Metric::Cost, Metric::Tokens, Metric::Limits];
pub const METRIC_COMMANDS: [&str; 3] = ["usage.cost", "usage.tokens", "usage.limits"];
pub const PERIOD_COMMANDS: [&str; 4] =
    ["usage.period.day", "usage.period.week", "usage.period.month", "usage.period.quarter"];

pub fn view(app: &App, cx: &mut Cx<App>, width: f32) -> El {
    let c = &app.colors;
    let usage = app.get::<Usage>();
    let limits = usage.showing_limits();
    let slash = || text("/").font(font::BODY).color(c.text_faint);
    let title = text(t!(app, "Usage")).font(font::HEADING).color(c.text_strong).role("heading");
    let path = row()
        .items_center()
        .min_w(0.0)
        .shrink()
        .gap(4.0)
        .child(title.mr(4.0))
        .child(slash())
        .child(environments(app).min_w(0.0).shrink())
        .child(slash())
        .child(providers(app).min_w(0.0).shrink());
    let range = usage.shown.as_ref().filter(|_| !limits && width >= 1280.0);
    let range =
        range.map(|shown| muted(app, shown.window.range(&tr(app))).truncate().shrink().ml(8.0));
    let row = row()
        .w_full()
        .h(52.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(path)
        .children(range)
        .child(el().grow(1.0));
    let row = if width >= 980.0 {
        row.children((!limits).then(|| periods(app))).child(metrics(app))
    } else {
        row.children((!limits).then(|| period_menu(app))).child(metric_menu(app))
    };
    let readable = usage.selected().any(|status| status.connected && status.fault.is_none());
    let refresh = Button::icon(
        Icon::RefreshCw,
        if limits { t!(app, "Refresh limits") } else { t!(app, "Refresh usage") },
    )
    .key("usage-refresh")
    .kind(ButtonKind::GhostMuted)
    .size(ButtonSize::Sm)
    .disabled(usage.is_refreshing() || (!limits && !readable))
    .on_press(state::refresh)
    .build(app);
    let close = Button::icon(Icon::X, t!(app, "Close"))
        .key("usage-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(state::leave)
        .build(app);
    t3_sidebar_chrome::fit_bar(app, cx, "usage-bar", [20.0, 8.0], row.child(refresh).child(close))
}

fn metric_labels(app: &App) -> [String; 3] {
    [t!(app, "Cost"), t!(app, "Tokens"), t!(app, "Limits")]
}

fn period_labels(app: &App) -> [String; 4] {
    [t!(app, "Past 24h"), t!(app, "7 days"), t!(app, "30 days"), t!(app, "90 days")]
}

/// The name and its shortcut.
fn titled(app: &App, label: &str, command: &str) -> String {
    match keys::label(app, command) {
        Some(shortcut) => {
            t!(app, "{label} ({shortcut})", label = label.to_owned(), shortcut = shortcut)
        }
        None => label.to_owned(),
    }
}

fn chosen(app: &App) -> (usize, usize) {
    let choices = &app.get::<Usage>().choices;
    let period = PERIODS.iter().position(|days| *days == choices.window_days);
    let metric = METRICS.iter().position(|metric| *metric == choices.metric);
    (period.unwrap_or_default(), metric.unwrap_or_default())
}

fn segments(app: &App, key: &str, labels: &[String], commands: &[&str], on: usize) -> Segmented {
    let words: Vec<&str> = labels.iter().map(String::as_str).collect();
    let segments = Segmented::new(key, &words, on);
    labels.iter().zip(commands).enumerate().fold(segments, |segments, (index, (label, command))| {
        segments.tooltip(index, titled(app, label, command))
    })
}

fn periods(app: &App) -> El {
    segments(app, "usage-period", &period_labels(app), &PERIOD_COMMANDS, chosen(app).0)
        .on_change(|app, index, tx| state::choose_period(app, tx, PERIODS[index]))
        .build(app)
        .label(t!(app, "Usage period"))
}

fn metrics(app: &App) -> El {
    segments(app, "usage-metric", &metric_labels(app), &METRIC_COMMANDS, chosen(app).1)
        .on_change(|app, index, tx| state::choose_metric(app, tx, METRICS[index]))
        .build(app)
        .label(t!(app, "Usage metric"))
}

fn period_menu(app: &App) -> El {
    let select = Select::new("usage-period-menu", t!(app, "Usage period")).size(FieldSize::Compact);
    let labels = period_labels(app).into_iter().zip(PERIODS);
    labels
        .fold(select.inline(), |select, (label, days)| select.option(days.to_string(), label))
        .current(app.get::<Usage>().choices.window_days.to_string())
        .on_change(|app, days, tx| {
            if let Ok(days) = days.parse() {
                state::choose_period(app, tx, days);
            }
        })
        .build(app)
}

fn metric_menu(app: &App) -> El {
    let select = Select::new("usage-metric-menu", t!(app, "Usage metric")).size(FieldSize::Compact);
    let labels = metric_labels(app).into_iter().enumerate();
    labels
        .fold(select.inline(), |select, (index, label)| select.option(index.to_string(), label))
        .current(chosen(app).1.to_string())
        .on_change(|app, index, tx| {
            let metric = index.parse::<usize>().ok().and_then(|index| METRICS.get(index));
            if let Some(metric) = metric {
                state::choose_metric(app, tx, *metric);
            }
        })
        .build(app)
}

fn trigger(app: &App, key: &str, label: String, mark: El) -> El {
    let c = &app.colors;
    row()
        .key(key.to_owned())
        .h(28.0)
        .px(6.0)
        .gap(4.0)
        .radius(6.0)
        .min_w(40.0)
        .shrink()
        .items_center()
        .hover_fill(c.row_hover)
        .child(text(label).font(font::BODY).color(c.text).truncate().shrink())
        .child(mark)
}

fn chevron(app: &App) -> El {
    icon(Icon::ChevronDown, 14.0).color(app.colors.text_muted)
}

fn providers(app: &App) -> El {
    let hidden = &app.get::<Usage>().choices.hidden_providers;
    let visible: Vec<Provider> =
        Provider::ALL.into_iter().filter(|provider| !hidden.contains(provider)).collect();
    let label = match visible.as_slice() {
        [] => t!(app, "No providers"),
        [only] => only.label().to_owned(),
        some if some.len() < Provider::ALL.len() => t!(
            app,
            "{count, plural, one {{count} providers} other {{count} providers}}",
            count = some.len() as i64
        ),
        _ => t!(app, "All providers"),
    };
    let trigger = trigger(app, "usage-providers", label, chevron(app));
    menu(app, "usage-providers-menu", trigger, |menu| {
        let all = MenuItem::new(t!(app, "All providers"))
            .key("all")
            .checked(hidden.is_empty())
            .keep_open()
            .on_select(|app, tx| state::toggle_provider(app, tx, None));
        let each = Provider::ALL.into_iter().map(|provider| {
            MenuItem::new(provider.label())
                .key(provider.driver())
                .lead(provider.mark(app, 14.0))
                .checked(!hidden.contains(&provider))
                .keep_open()
                .on_select(move |app, tx| state::toggle_provider(app, tx, Some(provider)))
        });
        menu.item(all).separator().items(each)
    })
}

fn environments(app: &App) -> El {
    let c = &app.colors;
    let usage = app.get::<Usage>();
    let limits = usage.showing_limits();
    let selected: Vec<&Status> = usage.selected().collect();
    let label = match selected.as_slice() {
        _ if usage.selection.is_none() => t!(app, "All environments"),
        [only] => only.label.clone(),
        several => t!(
            app,
            "{count, plural, one {{count} environments} other {{count} environments}}",
            count = several.len() as i64
        ),
    };
    let merged = usage.shown.as_ref().map(|shown| &shown.merged);
    let mismatched = merged.is_some_and(|merged| !merged.mismatches.is_empty());
    let faulted = selected.iter().any(|status| status.fault.is_some());
    let mark = if !limits && (faulted || mismatched) {
        el().child(icon(Icon::CircleAlert, 14.0).color(c.attention))
            .label(t!(app, "Some environments could not report usage"))
    } else {
        chevron(app)
    };
    let trigger = trigger(app, "usage-environments", label, mark);
    menu(app, "usage-environments-menu", trigger, |menu| {
        let all = MenuItem::new(t!(app, "All environments"))
            .key("all")
            .checked(usage.selection.is_none())
            .keep_open()
            .on_select(|app, tx| state::toggle_environment(app, tx, None));
        let each = usage.statuses.iter().map(|status| {
            let environment = status.environment.clone();
            let mut item = MenuItem::new(status.label.clone())
                .key(status.environment.to_string())
                .checked(usage.is_selected(&status.environment))
                .keep_open()
                .on_select(move |app, tx| state::toggle_environment(app, tx, Some(&environment)));
            if !limits {
                item = item.detail(standing(app, status, !usage.refreshing.is_empty()));
            }
            item
        });
        let mut menu = menu.min_width(240.0).max_width(400.0).item(all).separator().items(each);
        if usage.statuses.is_empty() {
            menu = note(app, menu, vec![t!(app, "No environments connected.")]);
        }
        if !limits {
            let scanning = |status: &&Status| status.connected && status.pending;
            if selected.iter().any(|s| scanning(s) && s.fault.is_none()) {
                let partial = t!(app, "Totals are partial while selected environments scan.");
                menu = note(app, menu, vec![partial]);
            }
            menu = note(app, menu, coverage(app, &selected));
        }
        menu.separator().item(
            MenuItem::new(t!(app, "Model prices"))
                .key("prices")
                .icon(Icon::SlidersHorizontal)
                .on_select(|app, tx| prices::start(app, tx, None)),
        )
    })
}

fn note(app: &App, menu: Menu, lines: Vec<String>) -> Menu {
    if lines.is_empty() {
        return menu;
    }
    let lines = lines.into_iter().map(|line| muted(app, line).wrap());
    menu.custom(col().w_full().px(8.0).py(8.0).gap(4.0).children(lines))
}

pub fn fault(app: &App, fault: Fault) -> String {
    match fault {
        Fault::Offline => t!(app, "This environment is not connected."),
        Fault::Denied => {
            t!(app, "This connection does not have access to diagnostics and usage.")
        }
        Fault::Failed => t!(app, "This environment could not report usage."),
    }
}

/// Why the totals miss something.
fn coverage(app: &App, selected: &[&Status]) -> Vec<String> {
    let named = |status: &&Status| {
        let error = fault(app, status.fault?);
        Some(t!(app, "{environment}: {error}", environment = status.label.clone(), error = error))
    };
    let mut lines: Vec<String> = selected.iter().filter_map(named).collect();
    let Some(shown) = &app.get::<Usage>().shown else { return lines };
    let merged = &shown.merged;
    lines.extend(merged.mismatches.iter().map(|Mismatch { environment, server_behind }| {
        let known = selected.iter().find(|status| &*status.environment == environment.as_str());
        let label = known.map_or_else(String::new, |status| status.label.clone());
        match server_behind {
            true => t!(
                app,
                "{environment} runs an older server version and is excluded from totals.",
                environment = label
            ),
            false => t!(
                app,
                "This client is older than the server on {environment}; its usage is excluded from totals.",
                environment = label
            ),
        }
    }));
    if !merged.duplicates.is_empty() {
        lines.push(t!(
            app,
            "Counted once across environments sharing a transcript directory: {sources}",
            sources = merged.duplicates.join(", ")
        ));
    }
    lines
}

/// Where an environment's figures stand, in a word or two.
fn standing(app: &App, status: &Status, refreshing: bool) -> String {
    let outdated = |status: &Status| {
        let version = status.summary.as_ref().map(|summary| summary.contract_version);
        version.is_some_and(|version| !(CONTRACT_SINCE..=CONTRACT).contains(&version))
    };
    if status.fault.is_some() {
        return t!(app, "Unavailable");
    }
    if outdated(status) {
        return t!(app, "Update required");
    }
    if !status.connected {
        return t!(app, "Connecting…");
    }
    match status.progress(refreshing) {
        Progress::Loading | Progress::Inactive => t!(app, "Scanning…"),
        Progress::Stale => t!(app, "Refreshing…"),
        Progress::Partway(providers) => match providers.first() {
            Some(only) if providers.len() == 1 => {
                t!(app, "Updating {provider}…", provider = only.label())
            }
            _ => t!(app, "Updating {count} providers…", count = providers.len() as i64),
        },
        Progress::Ready => t_in(app, "environment usage status", "Ready", &[]),
    }
}
