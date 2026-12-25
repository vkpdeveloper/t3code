//! The small limit meters shown outside the page: a card's worth of rows for one account, and
//! plain bars for a list of limits.

use rune::{Color, El, Tx, col, el, row, text};
use serde_json::Value;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId};
use t3_prefs::{now_ms, parse_time, t, t_in, tr, ui_state};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, agent_icon, disclosure_chevron, font,
    hover_card, icon, motion,
};

use crate::access;
use crate::limits_view::{displayed, worded};
use crate::look::{accent, chip, initials, muted, pace_icon, tabular};
use crate::meter::{self, Group, Reading, Tone};
use crate::notices::{ResetStyle, resets_in};
use crate::pools::{Pace, ordered, pace, remaining, time_left};
use crate::state::{self, AccessPrompt, Metric, PAGE, Usage};
use crate::wire::LimitWindow;

pub const FOLDED: &str = "usageMeterFolded";

/// Opens the Usage page on its limits.
pub fn open_limits(app: &mut App, tx: &mut Tx) {
    state::choose(app, |choices| choices.metric = Metric::Limits);
    app.emit(tx, Navigate(PAGE));
}

/// What is left of the account `instance` on `environment`, for a thread that uses `model`.
/// `None` when it reports nothing. Fills the width it is given.
pub fn limit_meter(
    app: &App,
    environment: &EnvironmentId,
    instance: &str,
    model: Option<&str>,
) -> Option<El> {
    let meter = meter::read(app, environment, instance, model)?;
    let scope = format!("limit-meter-{environment}-{instance}");
    let label = || t_in(app, "usage limits row label", "Limits", &[]);
    let mut card = col().key(scope.clone()).w_full().gap(4.0);
    if meter.needs_access {
        let prompt = AccessPrompt {
            environment: environment.clone(),
            label: String::new(),
            instance: instance.to_owned(),
            driver: meter.driver.clone(),
        };
        let set_up = t_in(app, "allow reading an agent's usage limits", "Set up", &[]);
        let set_up = Button::new(set_up)
            .key(format!("{scope}-set-up"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Micro)
            .on_press(move |app, tx| access::ask(app, tx, prompt.clone()))
            .build(app);
        card = card.child(plain(app, label(), set_up));
    } else if let Some(notice) = &meter.notice {
        let line = plain(app, label(), muted(app, t!(app, "Unavailable")));
        let line = opens(app, line.key("notice").radius(8.0), format!("{}. {notice}", label()));
        card =
            card.child(hover_card(app, &format!("{scope}-notice"), line, Placement::Left, || {
                details(app, notice.clone(), Vec::new())
            }));
    }
    card = card.children(meter.groups.iter().map(|group| section(app, &scope, group)));
    Some(card)
}

fn plain(app: &App, label: String, value: El) -> El {
    let label = muted(app, label);
    row().w_full().h(24.0).px(10.0).items_center().justify_between().child(label).child(value)
}

/// Makes `content` a button that opens the page.
fn opens(app: &App, content: El, label: String) -> El {
    let c = &app.colors;
    content
        .role("link")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .hover_fill(c.row_hover)
        .on_press(open_limits)
}

fn tint(app: &App, tone: Tone) -> Color {
    match tone {
        Tone::Plain => app.colors.text,
        Tone::Low => app.colors.attention,
        Tone::Out => app.colors.error,
    }
}

fn section(app: &App, scope: &str, group: &Group) -> El {
    let c = &app.colors;
    let key = format!("{scope}-{}", group.key);
    let weekly: Vec<&Reading> = group.weekly().collect();
    let stored = app.get::<Usage>().folded.get(&key).copied();
    let open = !stored.unwrap_or(!weekly.is_empty());
    let all: Vec<&Reading> = group.readings.iter().collect();
    let (summary, of) = match (&weekly[..], &all[..]) {
        ([first, ..], _) => (vec![*first], weekly.len()),
        ([], [first, second, _, _, ..]) => (vec![*first, *second], all.len()),
        ([], _) => (all.clone(), all.len()),
    };
    let overflow = of - summary.len();

    let beside = match (&group.account, weekly.first()) {
        (Some(account), _) => Some(account.clone()),
        (None, _) if open && group.accounts > 1 => Some(t!(
            app,
            "{count, plural, one {{count} account} other {{count} accounts}}",
            count = group.accounts as i64
        )),
        (None, Some(weekly)) if !open => Some(weekly.label.clone()),
        _ => None,
    };
    let title = text(group.title()).font(font::ROW_MEDIUM).color(c.text).truncate().shrink();
    let figures = (!open).then(|| {
        let figures = summary.iter().map(|reading| {
            let percent = format!("{}%", displayed(app, reading.left));
            text(percent).font(tabular(font::SMALL)).color(tint(app, reading.tone))
        });
        let more = (overflow > 0).then(|| muted(app, format!("+{overflow}")));
        row()
            .key("summary")
            .gap(if weekly.is_empty() { 12.0 } else { 6.0 })
            .transition(motion::swap())
            .children(figures)
            .children(more)
    });
    let toggled = key.clone();
    let header = row()
        .key(format!("{key}-header"))
        .w_full()
        .h(28.0)
        .px(10.0)
        .gap(8.0)
        .radius(8.0)
        .items_center()
        .hover_fill(c.row_hover)
        .role("button")
        .label(group.title())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let folded = &mut app.get_mut::<Usage>().folded;
            folded.insert(toggled.clone(), open);
            let folded = folded.clone();
            ui_state::set(app, FOLDED, &folded);
            tx.animated();
        })
        .child(agent_icon(app, &group.driver, 16.0))
        .child(title)
        .children(beside.map(|beside| muted(app, beside).truncate().shrink()))
        .child(el().grow(1.0))
        .children(figures)
        .child(disclosure_chevron(app, open, 14.0));

    let rows = group.readings.iter().flat_map(|reading| {
        if reading.members.is_empty() { std::slice::from_ref(reading) } else { &reading.members }
    });
    let rows = rows.map(|reading| limit(app, &key, group, reading));
    let rows = row().w_full().flex_wrap().gaps(4.0, 12.0).px(10.0).pt(4.0).children(rows);
    col().key(key.clone()).w_full().child(header).child(motion::expand(
        format!("{key}-rows"),
        open,
        rows,
    ))
}

fn limit(app: &App, scope: &str, group: &Group, reading: &Reading) -> El {
    let c = &app.colors;
    let shown = displayed(app, reading.left);
    let fill = match reading.tone {
        Tone::Plain => c.text.alpha(0.1),
        tone => tint(app, tone).alpha(0.15),
    };
    let fill = el()
        .key("fill")
        .pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w_frac(shown as f32 / 100.0)
        .fill(fill)
        .animate_layout();
    let even = reading.time_left.map(|left| {
        // Clear of the rounded ends.
        let at = (displayed(app, left) as f32 / 100.0).clamp(0.02, 0.97);
        el().left_frac(at)
            .py(5.0)
            .h_full()
            .w(1.0)
            .child(el().w(1.0).h_full().fill(c.text.alpha(0.5)))
    });
    let track = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .clip_rounded(6.0)
        .fill(c.text.alpha(0.055))
        .child(fill)
        .children(even);
    let who = reading.name.as_ref().map(|name| {
        if name.contains('@') {
            chip(name, 16.0)
        } else {
            muted(app, name.clone()).truncate().shrink()
        }
    });
    let label = text(reading.label.clone()).font(font::SMALL).color(c.text_prose).wrap().shrink();
    let ahead = reading.ahead.then(|| icon(Icon::TrendingUp, 12.0).color(tint(app, reading.tone)));
    let percent = text(format!("{shown}%")).font(tabular(font::SMALL_MEDIUM));
    let percent = percent.color(tint(app, reading.tone));
    let content = row()
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .py(4.0)
        .gap(4.0)
        .items_center()
        .justify_between()
        .child(row().min_w(0.0).shrink().items_center().gap(6.0).child(label).children(who))
        .child(row().items_center().gap(2.0).children(ahead).child(percent));
    let wide =
        reading.name.is_some() || reading.label.chars().count() > 9 || reading.label.contains('·');
    let (title, lines) = words(app, group, reading);
    let spoken = std::iter::once(&title).chain(&lines).cloned().collect::<Vec<_>>().join(". ");
    let line = el().w_full().radius(6.0).child(track).child(content);
    let line = opens(app, line, spoken);
    let card = hover_card(app, &format!("{scope}-{}", reading.key), line, Placement::Left, || {
        details(app, title, lines)
    });
    let basis = if wide { 1.0 } else { 0.45 };
    el().grow(1.0).min_w(112.0).flex_basis_frac(basis).child(card)
}

/// The heading and the lines of a limit's details.
fn words(app: &App, group: &Group, reading: &Reading) -> (String, Vec<String>) {
    let translator = tr(app);
    let label = reading.label.clone();
    let figure = worded(app, reading.left);
    let title = match reading.accounts {
        accounts if accounts > 1 && t3_prefs::client::settings(app).usage_limits_show_used => t!(
            app,
            "{label}: {used}% used across {accounts} accounts",
            label = label,
            used = 100 - reading.left,
            accounts = accounts as i64
        ),
        accounts if accounts > 1 => t!(
            app,
            "{label}: {left}% left across {accounts} accounts",
            label = label,
            left = reading.left,
            accounts = accounts as i64
        ),
        _ => format!("{label}: {figure}"),
    };
    let who = match &reading.name {
        Some(name) if name.contains('@') => {
            Some(t!(app, "Account {initials}", initials = initials(name)))
        }
        Some(name) => Some(name.clone()),
        None => group.account.clone(),
    };
    let timing = reading.pace.zip(reading.time_left).map(|(pace, left)| {
        let pace = match pace {
            Pace::Ahead => t!(app, "Ahead of pace"),
            Pace::On => t!(app, "On pace"),
            Pace::Under => t!(app, "Under pace"),
        };
        format!("{pace} · {}", t!(app, "{timeLeft}% of the window left", timeLeft = left))
    });
    let now = now_ms();
    let reset = reading.resets_at.filter(|at| *at > now).map(|at| {
        let (duration, time) = (translator.countdown(at - now), translator.upcoming(at, now));
        match reading.restores.filter(|_| reading.accounts > 1) {
            Some(percent) => t!(
                app,
                "+{percent}% in {duration} · {time}",
                percent = percent,
                duration = duration,
                time = time
            ),
            None => t!(app, "Resets in {duration} · {time}", duration = duration, time = time),
        }
    });
    let mut from = reading.hubs.clone();
    from.extend(reading.signed_in.then(|| t!(app, "Signed-in accounts")));
    let from = (!from.is_empty()).then(|| t!(app, "From {sources}", sources = from.join(", ")));
    (title, [who, timing, reset, from].into_iter().flatten().collect())
}

fn details(app: &App, title: String, lines: Vec<String>) -> El {
    let title = text(title).font(font::SMALL).color(app.colors.text).wrap();
    col()
        .max_w(288.0)
        .gap(2.0)
        .child(title)
        .children(lines.into_iter().map(|line| muted(app, line).wrap()))
        .child(muted(app, t!(app, "Open usage")))
}

/// The limits in `limits` (a provider's `usageLimits`) as one bar each. `accent` is the account's
/// own colour, if it has one. `None` when there is nothing to draw.
pub fn limit_bars(app: &App, driver: &str, own: Option<&str>, limits: &Value) -> Option<El> {
    let limits: crate::wire::Limits = serde_json::from_value(limits.clone()).ok()?;
    if !crate::limits::readable(&limits) {
        return None;
    }
    let color = accent(app, own, driver);
    let bars = ordered(driver, &limits.windows);
    let bars = bars.iter().map(|window| bar(app, driver, window, color));
    Some(col().w_full().gap(2.0).children(bars))
}

fn bar(app: &App, driver: &str, window: &LimitWindow, color: Color) -> El {
    let c = &app.colors;
    let now = now_ms();
    let left = remaining(window);
    let resets = resets_in(&tr(app), window, now, ResetStyle::Full);
    let even = time_left(window, now);
    let label = row()
        .w(144.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(muted(app, window.label.clone()).truncate().shrink())
        .child(text(worded(app, left)).font(tabular(font::SMALL_MEDIUM)).color(c.text));
    let across = || el().pin(Some(0.0), Some(6.0), Some(0.0), Some(6.0)).radius(6.0);
    let filled = el()
        .pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w_frac(displayed(app, left) as f32 / 100.0)
        .radius(6.0)
        .fill(color)
        .animate_layout();
    // The mark needs a gap to read against the bar.
    let mark = even.map(|even| {
        let at = (displayed(app, even) as f32 / 100.0).clamp(0.02, 0.98);
        let line = el().w(2.0).h(16.0).radius(1.0).fill(c.text);
        let gap = row().w(6.0).h(24.0).center().fill(c.surface).child(line);
        el().left_frac(at).offset(-3.0, 0.0).child(gap)
    });
    let track = el()
        .h(24.0)
        .w_full()
        .role("img")
        .label(format!("{}: {}", window.label, worded(app, left)))
        .child(across().fill(c.row_highlight).clip_rounded(6.0).child(filled))
        .children(mark);
    let key = format!("limit-bar-{driver}-{}", window.id);
    let track = hover_card(app, &key, track, Placement::Top, || {
        let title = match even {
            Some(even) => {
                let even = t!(app, "{timeLeft}% of the window left", timeLeft = even);
                format!("{} · {even}", worded(app, left))
            }
            None => worded(app, left),
        };
        let hint = even.map(|_| t!(app, "The line is where even spending would be."));
        let at = window.resets_at.as_deref().and_then(parse_time);
        let at = at.map(|at| {
            let at = tr(app).upcoming(at, now);
            match &resets {
                Some(resets) => {
                    t!(app, "Resets {at} · {resetsIn}", at = at, resetsIn = resets.clone())
                }
                None => t!(app, "Resets {at}", at = at),
            }
        });
        let title = text(title).font(font::SMALL).color(c.text);
        let lines = [hint, at].into_iter().flatten().map(|line| muted(app, line));
        col().gap(2.0).child(title).children(lines)
    });
    row()
        .key(window.id.clone())
        .w_full()
        .gap(12.0)
        .items_center()
        .child(label)
        .child(el().grow(1.0).min_w(48.0).child(track))
        .children(pace(window, now).map(|pace| pace_icon(app, pace, 14.0)))
        .children(resets.clone().map(|resets| muted(app, resets)))
}
